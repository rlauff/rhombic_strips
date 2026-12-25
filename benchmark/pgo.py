#!/usr/bin/env python3
"""Bounded native PGO profiling & flamegraph runner (optimized binary only)."""
import argparse
from datetime import datetime, timezone
import json
import math
import os
from pathlib import Path
import platform
import re
import shutil
import statistics
import subprocess
import tempfile
import time

ROOT = Path(__file__).resolve().parent.parent
OUT = ROOT / "target" / "pgo"

# Top-level modules in your crate (used to distinguish your functions from std/alloc/rayon)
OWN_MODULES = ("rhombic_strips::", "rhombic::", "lattice::", "web::", "strip_stream::", "pgo_workload::")


def command(args, **kwargs):
    return subprocess.run(list(map(str, args)), cwd=ROOT, check=True, **kwargs)


def capture(args):
    return command(args, capture_output=True, text=True).stdout.strip()


def build(stage, target, flags, report):
    env = os.environ.copy()
    # Encoded flags preserve the spaces in this repository's absolute path.
    env.pop("RUSTFLAGS", None)
    env["CARGO_ENCODED_RUSTFLAGS"] = "\x1f".join(flags)
    env["CARGO_INCREMENTAL"] = "0"
    args = ["cargo", "build", "--locked", "--release", "--no-default-features",
            "--example", "pgo_workload", "--bin", "strip_stream", "--target", target,
            "--target-dir", OUT / stage]
    start = time.perf_counter()
    log = OUT / f"{stage}-build.log"
    print(f"Building {stage} (log: {log.relative_to(ROOT)})", flush=True)
    with log.open("w") as stream:
        command(args, env=env, stdout=stream, stderr=subprocess.STDOUT)
    report["builds"][stage] = {"seconds": time.perf_counter() - start, "flags": flags}
    return OUT / stage / target / "release" / "examples" / "pgo_workload"


def run(binary, case, threads, iterations, timeout, profile_dir=None):
    env = os.environ.copy()
    env["RAYON_NUM_THREADS"] = str(threads)
    if profile_dir:
        env["LLVM_PROFILE_FILE"] = str(profile_dir / "%m-%p.profraw")
    else:
        env.pop("LLVM_PROFILE_FILE", None)
    args = [binary, ROOT / "lattices" / case["lattice"], case["mode"],
            case["shape"], iterations]
    output = command(args, env=env, capture_output=True, text=True, timeout=timeout)
    return json.loads(output.stdout)


def label(case, threads):
    return f'{case["lattice"]}/{case["mode"]}/{case["shape"]}/{threads}t'


def check(value, expected):
    if value["result"] != expected:
        raise RuntimeError(f"search results differ: {value['result']} != {expected}")


def worker_job(lattice, mode, shape, cap=0):
    labels, edges, ranks = [], [], []
    for i, line in enumerate((ROOT / "lattices" / lattice).read_text().splitlines()):
        rank, name, sets = line.split(": ", 2)
        labels.append(name)
        ranks.append(int(rank))
        upper = sets.split("}", 1)[0].lstrip("{")
        edges.extend([i, int(x.strip())] for x in upper.split(",") if x.strip())
    return {"graph": {"labels": labels, "edges": edges, "ranks": ranks},
            "mode": mode, "cyclic": shape == "cyclic", "cap": cap}


def run_worker(workload_binary, job, threads, timeout, profile_dir=None):
    worker = workload_binary.parent.parent / "strip_stream"
    env = os.environ.copy()
    env["RAYON_NUM_THREADS"] = str(threads)
    if profile_dir:
        env["LLVM_PROFILE_FILE"] = str(profile_dir / "%m-%p.profraw")
    else:
        env.pop("LLVM_PROFILE_FILE", None)
    output = command([worker], env=env, input=json.dumps(job) + "\n",
                     capture_output=True, text=True, timeout=timeout)
    messages = [json.loads(line) for line in output.stdout.splitlines()]
    done = [message for message in messages if message["type"] == "done"]
    if len(done) != 1 or any(message["type"] == "error" for message in messages):
        raise RuntimeError(f"invalid worker response: {messages}")
    return done[0]


def save(report):
    dest = ROOT / "benchmark" / "results"
    dest.mkdir(exist_ok=True)
    (dest / "latest.json").write_text(json.dumps(report, indent=2) + "\n")
    rows = ["# Native PGO Profile & Runtime (Optimized Build)", "", f"Run: {report['date']}", "",
            f"CPU: {report['cpu']}. Toolchain: {report['rustc'].splitlines()[0]}.", "",
            "Search time excludes parsing, rayon startup, process startup, and worker progress-timer waits.", "",
            "| Workload | Profile input? | Iterations | PGO ms |",
            "|---|---|---:|---:|"]
    for r in report["results"]:
        rows.append(f"| {r['name']} | {'yes' if r['case']['train'] else 'held out'} | "
                    f"{r['iterations']} | {1000*r['optimized_median']:.2f} |")
    checks = report.get("worker_checks", [])
    if checks:
        passed = sum(bool(c.get("optimized_matches")) for c in checks)
        rows += ["", f"Production worker validation: **{passed}/{len(checks)}** optimized responses match."]
    rows += ["", "The optimized worker is target/pgo/optimized/<host>/release/strip_stream.", ""]
    (dest / "latest.md").write_text("\n".join(rows))


def sanitize_symbol(name):
    """Strip CGU prefixes and verbose std/alloc/core iterator boilerplate for readability."""
    name = re.sub(r"^[A-Za-z0-9_]+\.[0-9a-f]+-cgu\.\d+;", "", name)
    for prefix in ("core::iter::adapters::", "core::iter::traits::iterator::",
                   "core::ops::function::", "core::ops::control_flow::",
                   "core::ops::drop::", "core::slice::iter::",
                   "alloc::vec::spec_from_iter::", "alloc::vec::spec_from_iter_nested::",
                   "alloc::vec::spec_from_elem::", "alloc::vec::", "alloc::raw_vec::",
                   "alloc::alloc::", "rhombic_strips::"):
        name = name.replace(prefix, "")
    if len(name) > 95:
        out, depth, buf = [], 0, []
        for ch in name:
            if ch == "<":
                if depth == 0:
                    buf = []
                depth += 1
            elif ch == ">":
                depth = max(0, depth - 1)
                if depth == 0:
                    inner = "".join(buf)
                    out.append(f"<{inner}>" if len(inner) <= 24 else "<…>")
                    continue
            if depth == 0:
                out.append(ch)
            else:
                buf.append(ch)
        name = "".join(out)
    if len(name) > 105:
        name = name[:102] + "..."
    return name


def summarize_hot_functions(profdata, merged, top_n=20):
    raw_dump = capture([profdata, "show", "--all-functions", "--counts", merged])
    entries = []
    cur_name, cur_counts = None, []
    for line in raw_dump.splitlines():
        if line.startswith("  ") and not line.startswith("    "):
            if cur_name and any(cur_counts):
                entries.append((max(cur_counts), sum(cur_counts), cur_name))
            cur_name = line.strip().rstrip(":")
            cur_counts = []
        elif line.strip().startswith("Block counts:"):
            cur_counts = [int(x) for x in re.findall(r"\d+", line)]
    if cur_name and any(cur_counts):
        entries.append((max(cur_counts), sum(cur_counts), cur_name))

    entries.sort(reverse=True)
    candidates = entries[:250]
    raw_names = "\n".join(name for _, _, name in candidates)
    if shutil.which("rustfilt"):
        demangled_names = subprocess.check_output(["rustfilt"], input=raw_names, text=True).splitlines()
    else:
        demangled_names = raw_names.splitlines()

    relevant_keywords = ("rhombic_strips", "RawVec", "Vec<", "drop_glue", "try_allocate")
    filtered = []
    for (max_c, sum_c, _), demangled in zip(candidates, demangled_names):
        if any(kw in demangled for kw in relevant_keywords):
            filtered.append((max_c, sum_c, sanitize_symbol(demangled)))
        if len(filtered) >= top_n:
            break

    lines = [
        "",
        f"Top {len(filtered)} hottest functions (PGO instrumentation block counts):",
        f"{'Max Block Count':>18} | {'Total Block Count':>18} | Function",
        f"{'-'*18}-+-{'-'*18}-+-{'-'*60}",
    ]
    for max_c, sum_c, clean_name in filtered:
        lines.append(f"{max_c:>18,} | {sum_c:>18,} | {clean_name}")
    table_text = "\n".join(lines)
    print(table_text, flush=True)
    (ROOT / "benchmark" / "results" / "pgo_hot_functions.txt").write_text(table_text.lstrip() + "\n")


def export_line_counts(llvm_cov, profdata, target, calibrated, timeout, dest_file):
    cov_dir = Path(tempfile.mkdtemp(prefix="cov-", dir=OUT))
    cov_report = {"builds": {}}
    cov_bin = build(
        "coverage",
        target,
        ["-Cinstrument-coverage"],
        cov_report,
    )
    for entry in calibrated:
        if entry["case"]["train"]:
            run(cov_bin, entry["case"], entry["threads"], entry["train_iterations"], timeout, cov_dir)

    raw = list(cov_dir.glob("*.profraw"))
    if not raw:
        raise RuntimeError("Coverage run produced no .profraw files")
    cov_prof = cov_dir / "coverage.profdata"
    command([profdata, "merge", "-o", cov_prof, *raw])

    cmd = [
        llvm_cov, "show", cov_bin,
        f"--instr-profile={cov_prof}",
        "--show-line-counts-or-regions",
    ]
    if shutil.which("rustfilt"):
        cmd.append("--Xdemangler=rustfilt")
    cmd.append("src")

    res = subprocess.run(list(map(str, cmd)), cwd=ROOT, capture_output=True, text=True)
    if res.returncode != 0:
        raise RuntimeError(f"llvm-cov show failed (exit {res.returncode}):\n{res.stderr}")

    dest_file.parent.mkdir(parents=True, exist_ok=True)
    dest_file.write_text(res.stdout.strip() + "\n")
    print(f"Saved PGO line-count source view to {dest_file.relative_to(ROOT)}", flush=True)


def _clean_collapsed_line(line: str) -> str:
    """Shorten verbose generic <...> type signatures in collapsed `a;b;c 12` lines."""
    line = line.rstrip("\n")
    if not line or " " not in line:
        return ""
    stack, count = line.rsplit(" ", 1)
    out, depth = [], 0
    for ch in stack:
        if ch == "<":
            if depth == 0:
                out.append("<...>")
            depth += 1
        elif ch == ">":
            depth = max(0, depth - 1)
        elif depth == 0:
            out.append(ch)
    cleaned_stack = "".join(out)
    return f"{cleaned_stack} {count}\n"


def _is_own_function(frame: str) -> bool:
    """Return True if the stack frame belongs to your crate's source code."""
    if any(frame.startswith(bad) for bad in ("alloc::", "core::", "std::", "rayon", "crossbeam", "__", "start_thread", "clone3")):
        return False
    return any(mod in frame for mod in OWN_MODULES)


def _normalize_own_function(frame: str) -> str:
    """Strip `rhombic_strips::` and roll up `fn::{closure#N}` into its enclosing `fn`."""
    frame = frame.replace("rhombic_strips::", "")
    frame = re.sub(r"(::\{\{?closure#\d+\}?\})+$", "", frame)
    return frame


def record_flamegraph(binary, calibrated, timeout, dest_svg, freq=299):
    for tool in ("perf", "inferno-collapse-perf", "inferno-flamegraph"):
        if not shutil.which(tool):
            raise RuntimeError(f"Missing required tool for flamegraph: {tool} (install inferno via `cargo install inferno`)")

    perf_dir = Path(tempfile.mkdtemp(prefix="perf-", dir=OUT))
    folded_chunks = []
    print("Recording perf samples across calibrated workloads for aggregated flamegraph...", flush=True)

    inferno_env = os.environ.copy()
    inferno_env["RUST_LOG"] = "error"

    for idx, entry in enumerate(calibrated):
        case, threads, iterations = entry["case"], entry["threads"], entry["iterations"]
        perf_data = perf_dir / f"run_{idx}.data"
        env = os.environ.copy()
        env["RAYON_NUM_THREADS"] = str(threads)

        # DWARF unwinding reconstructs PGO-inlined Rust frames; 32M buffer avoids sample drops
        perf_cmd = [
            "perf", "record",
            "-F", str(freq),
            "-m", "32M",
            "--call-graph", "dwarf,16384",
            "-o", perf_data,
            "--",
            binary, ROOT / "lattices" / case["lattice"], case["mode"], case["shape"], iterations,
        ]
        res = subprocess.run(
            list(map(str, perf_cmd)),
            cwd=ROOT,
            env=env,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.PIPE,
            text=True,
            timeout=timeout * 3,
        )
        if res.returncode != 0:
            raise RuntimeError(
                f"perf record failed (exit {res.returncode}):\n{res.stderr.strip()}\n"
                "Tip: check `kernel.perf_event_paranoid` (<= 1) and `kernel.perf_event_mlock_kb` (>= 65536)."
            )

        script_proc = subprocess.Popen(
            ["perf", "script", "-i", str(perf_data)],
            stdout=subprocess.PIPE,
            stderr=subprocess.DEVNULL,
            text=True,
        )
        raw_collapsed = subprocess.check_output(
            ["inferno-collapse-perf"],
            stdin=script_proc.stdout,
            env=inferno_env,
            stderr=subprocess.DEVNULL,
            text=True,
        )
        script_proc.wait()

        cleaned_collapsed = "".join(
            _clean_collapsed_line(line) for line in raw_collapsed.splitlines(keepends=True)
        )
        folded_chunks.append(cleaned_collapsed)

    folded_data = "".join(folded_chunks).strip()
    if not folded_data:
        raise RuntimeError(
            "inferno-collapse-perf produced 0 folded stacks from perf.data.\n"
            "Check `cat /proc/sys/kernel/perf_event_paranoid` (must be <= 1)."
        )

    dest_svg.parent.mkdir(parents=True, exist_ok=True)
    with dest_svg.open("w") as svg_out:
        res = subprocess.run(
            ["inferno-flamegraph", "--title", "Aggregated Optimized PGO Flamegraph"],
            input=folded_data + "\n",
            env=inferno_env,
            text=True,
            stdout=svg_out,
            stderr=subprocess.PIPE,
        )
        if res.returncode != 0:
            raise RuntimeError(f"inferno-flamegraph failed (exit {res.returncode}):\n{res.stderr.strip()}")
    print(f"Saved aggregated flamegraph to {dest_svg.relative_to(ROOT)}", flush=True)
    return folded_data


def summarize_flamegraph_hotspots(folded_data: str, top_n: int = 20):
    """Rank ONLY your crate's functions by Total (inclusive) CPU time, rolling up closures."""
    self_counts = {}
    total_counts = {}
    grand_total = 0

    for line in folded_data.splitlines():
        if not line or " " not in line:
            continue
        stack, count_str = line.rsplit(" ", 1)
        count = int(count_str)
        grand_total += count

        frames = [f for f in stack.split(";") if f]
        if not frames:
            continue

        # Leaf frame = on-CPU self time
        leaf = frames[-1]
        if _is_own_function(leaf):
            norm_leaf = _normalize_own_function(leaf)
            self_counts[norm_leaf] = self_counts.get(norm_leaf, 0) + count

        # Total (inclusive) time: roll up closures into their enclosing function before deduplicating
        own_in_stack = {_normalize_own_function(f) for f in frames if _is_own_function(f)}
        for norm_frame in own_in_stack:
            total_counts[norm_frame] = total_counts.get(norm_frame, 0) + count

    if grand_total == 0:
        return

    ranked = sorted(total_counts.items(), key=lambda kv: kv[1], reverse=True)[:top_n]
    lines = [
        "",
        f"Top {len(ranked)} hottest crate functions by Total CPU time (closures rolled up; {grand_total:,} samples):",
        f"{'Total %':>8} | {'Self %':>8} | {'Total Samples':>13} | Function",
        f"{'-'*8}-+-{'-'*8}-+-{'-'*13}-+-{'-'*60}",
    ]
    for func, t_count in ranked:
        s_count = self_counts.get(func, 0)
        t_pct = 100.0 * t_count / grand_total
        s_pct = 100.0 * s_count / grand_total
        clean = func if len(func) <= 95 else func[:92] + "..."
        lines.append(f"{t_pct:>7.2f}% | {s_pct:>7.2f}% | {t_count:>13,} | {clean}")

    table_text = "\n".join(lines)
    print(table_text, flush=True)
    (ROOT / "benchmark" / "results" / "perf_hot_functions.txt").write_text(table_text.lstrip() + "\n")


def open_outputs(line_count_file, flamegraph_svg):
    if shutil.which("ghostty") and shutil.which("nvim"):
        subprocess.Popen(
            ["ghostty", "-e", "nvim", "+set nowrap", str(line_count_file)],
            cwd=ROOT,
            start_new_session=True,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
    else:
        print(f"Skipping Ghostty/nvim launch (not found on PATH); view {line_count_file}", flush=True)

    if flamegraph_svg and flamegraph_svg.exists() and shutil.which("firefox"):
        subprocess.Popen(
            ["firefox", str(flamegraph_svg)],
            cwd=ROOT,
            start_new_session=True,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
    elif flamegraph_svg and flamegraph_svg.exists():
        print(f"Skipping Firefox launch (not found on PATH); view {flamegraph_svg}", flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--threads", type=int, nargs="+", default=[1, 8])
    parser.add_argument("--samples", type=int, default=5)
    parser.add_argument("--sample-seconds", type=float, default=0.35)
    parser.add_argument("--timeout", type=float, default=5.0,
                        help="Hard wall-time limit per search subprocess, including training")
    parser.add_argument("--no-flamegraph", action="store_true",
                        help="Skip recording the aggregated perf flamegraph")
    parser.add_argument("--no-open", action="store_true",
                        help="Do not automatically launch Ghostty/nvim and Firefox")
    args = parser.parse_args()
    if (min(args.threads) < 1 or args.samples < 1 or not 0 < args.sample_seconds < args.timeout / 4):
        parser.error("need positive threads, >=1 samples, and sample-seconds < timeout/4")
    OUT.mkdir(parents=True, exist_ok=True)
    rustc = capture(["rustc", "-Vv"])
    target = next(line.split(": ", 1)[1] for line in rustc.splitlines() if line.startswith("host:"))
    sysroot = Path(capture(["rustc", "--print", "sysroot"]))
    llvm_bin = sysroot / "lib" / "rustlib" / target / "bin"
    profdata = llvm_bin / "llvm-profdata"
    llvm_cov = llvm_bin / "llvm-cov"
    if not profdata.exists() or not llvm_cov.exists():
        parser.error("Install the matching tools first: rustup component add llvm-tools-preview")
    cpu = platform.processor()
    cpuinfo = Path("/proc/cpuinfo")
    if cpuinfo.exists():
        cpu = next((s.split(":", 1)[1].strip() for s in cpuinfo.read_text().splitlines()
                    if s.startswith("model name")), cpu)
    report = {"date": datetime.now(timezone.utc).isoformat(), "rustc": rustc,
              "llvm_profdata": capture([profdata, "--version"]), "cpu": cpu,
              "git_commit": capture(["git", "rev-parse", "HEAD"]),
              "git_status": capture(["git", "status", "--short"]),
              "threads": args.threads, "samples": args.samples,
              "sample_seconds": args.sample_seconds, "timeout": args.timeout,
              "builds": {}, "calibration": [], "results": []}

    profile_dir = Path(tempfile.mkdtemp(prefix="profiles-", dir=OUT))
    report["profile_directory"] = str(profile_dir.relative_to(ROOT))
    instrumented = build("instrumented", target, [f"-Cprofile-generate={profile_dir}"], report)

    cases = json.loads((ROOT / "benchmark" / "workloads.json").read_text())
    calibrated = []
    for case in cases:
        for threads in args.threads:
            if case["mode"] == "sequential" and threads != args.threads[0]:
                continue
            name = label(case, threads)
            try:
                pdir = profile_dir if case["train"] else None
                first = run(instrumented, case, threads, 1, args.timeout, pdir)
                if first["seconds"] > args.timeout / 4:
                    raise ValueError("single iteration exceeds the timing budget")
                train_iters = max(1, min(50000, math.ceil(args.sample_seconds / max(first["seconds"], 1e-9))))
                batch = run(instrumented, case, threads, train_iters, args.timeout, pdir)
                check(batch, first["result"])
                train_iters = max(1, min(50000, math.ceil(train_iters * args.sample_seconds / max(batch["seconds"], 1e-9))))
                verified = run(instrumented, case, threads, train_iters, args.timeout, pdir)
                check(verified, first["result"])
                entry = {"name": name, "case": case, "threads": threads,
                         "train_iterations": train_iters, "iterations": train_iters,
                         "result": first["result"],
                         "single_seconds": first["seconds"], "batch_seconds": verified["seconds"]}
                calibrated.append(entry)
                report["calibration"].append(entry)
                tag = "Profiled & calibrated" if case["train"] else "Calibrated"
                print(f"{tag} {name}: {train_iters} iterations, {verified['seconds']:.3f}s, result={first['result']}", flush=True)
            except (subprocess.TimeoutExpired, ValueError) as error:
                report["calibration"].append({"name": name, "rejected": str(error)})
                print(f"Rejected {name}: {error}", flush=True)

    if not calibrated or not any(c["case"]["train"] for c in calibrated):
        save(report)
        raise RuntimeError("No usable training workloads; inspect calibration")

    worker_cases = [("boolean_5", "count", "linear", 0),
                    ("boolean_5", "count", "cyclic", 0),
                    ("cube3d", "exists", "linear", 0),
                    ("cube3d", "enumerate", "linear", 32)]
    report["worker_checks"] = []
    for lattice, mode, shape, cap in worker_cases:
        job = worker_job(lattice, mode, shape, cap)
        for threads in args.threads:
            expected = run_worker(instrumented, job, threads, args.timeout, profile_dir)
            report["worker_checks"].append({"lattice": lattice, "mode": mode,
                                           "shape": shape, "cap": cap,
                                           "threads": threads, "expected": expected})
            print(f"Profiled worker {lattice}/{mode}/{shape}/{threads}t", flush=True)

    raw = list(profile_dir.glob("*.profraw"))
    if not raw:
        raise RuntimeError("Instrumented workloads produced no profiles")
    merged = profile_dir / "merged.profdata"
    command([profdata, "merge", "-o", merged, *raw])
    report["profile_summary"] = capture([profdata, "show", merged])
    print(report["profile_summary"], flush=True)

    optimized = build(
        "optimized",
        target,
        [
            f"-Cprofile-use={merged}",
            "-Cllvm-args=-pgo-warn-missing-function",
            "-Cdebuginfo=2",
            "-Cstrip=none",
        ],
        report,
    )

    for entry in report["worker_checks"]:
        job = worker_job(entry["lattice"], entry["mode"], entry["shape"], entry["cap"])
        if run_worker(optimized, job, entry["threads"], args.timeout) != entry["expected"]:
            raise RuntimeError("optimized worker result differs from baseline")
        entry["optimized_matches"] = True

    for entry in calibrated:
        case, threads = entry["case"], entry["threads"]
        first = run(optimized, case, threads, 1, args.timeout)
        check(first, entry["result"])
        opt_iters = max(1, min(50000, math.ceil(args.sample_seconds / max(first["seconds"], 1e-9))))
        entry["iterations"] = opt_iters

        times = []
        for _ in range(args.samples):
            measured = run(optimized, case, threads, opt_iters, args.timeout)
            check(measured, entry["result"])
            times.append(measured["seconds"])
        pm = statistics.median(times)
        result = {**entry, "optimized_seconds": times, "optimized_median": pm}
        report["results"].append(result)
        save(report)
        print(f"{entry['name']}: PGO {pm:.3f}s ({opt_iters} iters)", flush=True)

    print("Saved benchmark/results/latest.md and latest.json", flush=True)

    # Post-run optimized profiling views
    summarize_hot_functions(profdata, merged, top_n=20)

    line_count_file = ROOT / "benchmark" / "results" / "pgo_line_counts.rs"
    export_line_counts(llvm_cov, profdata, target, calibrated, args.timeout, line_count_file)

    flamegraph_svg = None
    if not args.no_flamegraph:
        flamegraph_svg = ROOT / "benchmark" / "results" / "flamegraph.svg"
        folded_data = record_flamegraph(optimized, calibrated, args.timeout, flamegraph_svg)
        summarize_flamegraph_hotspots(folded_data, top_n=20)

    if not args.no_open:
        open_outputs(line_count_file, flamegraph_svg)


if __name__ == "__main__":
    main()
