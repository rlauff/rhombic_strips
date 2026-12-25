#!/usr/bin/env python3
"""Compare worker protocol responses from saved and current PGO binaries."""
import argparse
import json
import os
from pathlib import Path
import subprocess

from pgo import ROOT, worker_job


def execute(binary, payload, threads):
    env = os.environ.copy()
    env["RAYON_NUM_THREADS"] = str(threads)
    result = subprocess.run([str(binary)], cwd=ROOT, input=payload, env=env,
                            capture_output=True, text=True, timeout=5)
    return result.returncode, result.stdout, result.stderr


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--before", type=Path, required=True)
    parser.add_argument("--after", type=Path, required=True)
    args = parser.parse_args()
    cases = []
    for threads in [1, 8]:
        for shape in ["linear", "cyclic"]:
            for mode in ["count", "enumerate"]:
                job = worker_job("cube2d", mode, shape, 5 if mode == "enumerate" else 0)
                cases.append((f"cube2d/{mode}/{shape}/{threads}t", json.dumps(job) + "\n", threads))
        # A sole worker gives deterministic first-strip selection. The
        # multi-threaded exists API has always allowed any matching strip.
        if threads == 1:
            for shape in ["linear", "cyclic"]:
                cases.append((f"cube2d/exists/{shape}/1t", json.dumps(worker_job("cube2d", "exists", shape)) + "\n", 1))
    for name, payload in [
        ("empty-stdin", ""),
        ("malformed-json", "not json\n"),
        ("missing-fields", "{}\n"),
        ("unknown-mode", json.dumps(worker_job("cube2d", "unknown", "linear")) + "\n"),
        ("cyclic-input-poset", json.dumps({"graph": {"labels": ["a", "b"], "edges": [[0, 1], [1, 0]]}, "mode": "count"}) + "\n"),
    ]:
        cases.append((name, payload, 1))
    report = {"before": str(args.before), "after": str(args.after), "checks": []}
    for name, payload, threads in cases:
        old = execute(args.before.resolve(), payload, threads)
        new = execute(args.after.resolve(), payload, threads)
        if new != old:
            raise AssertionError(f"{name}: worker output differs\nbefore={old}\nafter={new}")
        report["checks"].append({"name": name, "matches": True, "exit_code": new[0]})
        print(f"Exact stdout, stderr, exit status match: {name}", flush=True)
    dest = ROOT / "benchmark" / "results" / "worker-equivalence.json"
    dest.write_text(json.dumps(report, indent=2) + "\n")
    print(f"Saved {len(cases)} successful protocol comparisons to {dest.relative_to(ROOT)}", flush=True)


if __name__ == "__main__":
    main()
