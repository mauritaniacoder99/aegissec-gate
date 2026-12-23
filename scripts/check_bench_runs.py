"""Reconcile the three saved non-diagnostic runs of the v0.1.0 read benchmark."""
import argparse
import json
from pathlib import Path
from statistics import median

from qualify_local import read, reconcile, timing_check


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("directory", type=Path, help="Contains result-N.json and run-N/ for N=1,2,3")
    args = parser.parse_args()
    if not __debug__:
        parser.error("Timing checks require Python assertions enabled")
    rows = []
    seen = set()
    for number in (1, 2, 3):
        try:
            summary = read(args.directory / f"result-{number}.json")
            run = summary["run"]
            if not isinstance(run, str) or not run or run in seen:
                raise ValueError("Invalid or repeated run identifier")
            seen.add(run)
            folder = args.directory / f"run-{number}"
            raw = read(folder / "samples.json")
            verdict = timing_check(summary, raw, diagnostic=False)
            rows.append({"run_number": number, **reconcile(folder), **verdict,
                         "p95_ns": summary["durable_admission"]["p95_ns"]})
        except (AssertionError, ValueError, OSError, KeyError, TypeError, IndexError, AttributeError) as exc:
            print(json.dumps({"records": "FAIL", "run_number": number, "durable_target": "UNVERIFIED",
                              "error": type(exc).__name__, "detail": str(exc) or "Timing check failed"}))
            return 2
    passed = all(row["under_20_ms"] for row in rows)
    print(json.dumps({"records": "CONSISTENT", "authenticated": False, "runs": rows,
                      "median_p95_ms": median(row["p95_ns"] for row in rows) / 1e6,
                      "durable_target": "PASS" if passed else "FAIL"}, indent=2))
    return 0 if passed else 1


if __name__ == "__main__":
    raise SystemExit(main())
