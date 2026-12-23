"""Recheck an existing synthetic HTML report and probe local storage separately.

No Rust build, network access, or changes to past evidence. These observations
are never merged into qualification or substituted for admission measurements.
"""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
from time import perf_counter_ns

BLOCK = 4096
WARMUP = 20
MEASURED = 100
PROFILES = ("snapshot", "append_fdatasync", "fixed_slot_fdatasync")
PROJECT = Path(__file__).resolve().parents[1]


def browser(report, out):
    cached = sorted(Path.home().glob(
        ".cache/ms-playwright/chromium_headless_shell-*/chrome-headless-shell-linux64/chrome-headless-shell"))
    chrome = shutil.which("chromium") or next((str(p) for p in cached if os.access(p, os.X_OK)), None)
    node = shutil.which("node")
    if not chrome or not node:
        return {"status": "NOT RUN", "diagnostic": "Chromium or Node unavailable"}
    version = subprocess.run([chrome, "--version"], capture_output=True, text=True, timeout=5)
    result = subprocess.run([node, str(PROJECT / "scripts/check_report_layout.mjs"), chrome,
                             str(report), str(out / "chromium")],
                            cwd=PROJECT, capture_output=True, text=True, timeout=25,
                            env={**os.environ, "TMPDIR": str(out)})
    (out / "browser.stdout").write_text(result.stdout)
    (out / "browser.stderr").write_text(result.stderr)
    try:
        record = json.loads(result.stdout)
        if not isinstance(record, dict):
            raise ValueError
    except ValueError:
        return {"status": "FAIL", "diagnostic": "Invalid browser output", "exit_code": result.returncode}
    record.update(exit_code=result.returncode, version=version.stdout.strip())
    if record.get("status") == "PASS":
        rows = record.get("viewports", [])
        if (result.returncode != 0 or [r["width"] for r in rows] != [1280, 375]
                or not all(r.get("status") == "PASS" and r.get("keyboard_expand") is True
                           and r.get("tab_reachable") is True and r.get("horizontal_overflow") is False
                           for r in rows)):
            record.update(status="FAIL", diagnostic="Incomplete browser checks")
    return record


def write_once(fd, payload, position=None):
    n = os.write(fd, payload) if position is None else os.pwrite(fd, payload, position)
    if n != len(payload):
        raise OSError("Short local probe write")


def measure(profile, folder, blocks):
    # The caller gives us a new private directory on the project volume.
    if profile not in PROFILES:
        raise ValueError("Invalid mode")
    path = folder / "data.bin"
    scratch = folder / "next.bin"
    directory = os.open(folder, os.O_RDONLY | os.O_DIRECTORY)
    fd = None
    durations = []
    try:
        flags = os.O_WRONLY | os.O_CREAT | os.O_EXCL
        fd = os.open(path, flags | (os.O_APPEND if profile == "append_fdatasync" else 0), 0o600)
        if profile == "fixed_slot_fdatasync":
            # Initialize all slots before timing. Allocation details are filesystem-specific.
            for _ in blocks:
                write_once(fd, os.urandom(BLOCK))
        os.fsync(fd)
        os.fsync(directory)
        if profile == "snapshot":
            os.close(fd)
            fd = None
        for i, block in enumerate(blocks):
            start = perf_counter_ns()
            if profile == "snapshot":
                tmp = os.open(scratch, flags, 0o600)
                try:
                    write_once(tmp, block)
                    os.fsync(tmp)
                    os.replace(scratch, path)
                    os.fsync(directory)
                finally:
                    os.close(tmp)
            else:
                pos = i * BLOCK if profile == "fixed_slot_fdatasync" else None
                write_once(fd, block, pos)
                os.fdatasync(fd)
            durations.append(perf_counter_ns() - start)
    finally:
        if fd is not None:
            os.close(fd)
        os.close(directory)
    expected = blocks[-1] if profile == "snapshot" else b"".join(blocks)
    if path.read_bytes() != expected:
        raise ValueError("Readback disagreed with probe writes")
    return durations


def storage(out):
    if not all(hasattr(os, name) for name in ("O_DIRECTORY", "fdatasync", "pwrite")):
        return {"status": "NOT RUN", "diagnostic": "Local Linux filesystem APIs required"}
    values = {p: [] for p in PROFILES}
    for index in range(len(PROFILES)):
        # Compare identical payloads within a round. Rotate the order each round.
        blocks = [os.urandom(BLOCK) for _ in range(WARMUP + MEASURED)]
        order = PROFILES[index:] + PROFILES[:index]
        for profile in order:
            with tempfile.TemporaryDirectory(prefix="io-", dir=out) as tmp:
                ns = measure(profile, Path(tmp), blocks)
            if len(ns) != WARMUP + MEASURED or any(v <= 0 for v in ns):
                raise ValueError("Incomplete timing results")
            samples = sorted(ns[WARMUP:])
            (out / f"{profile}-{index+1}.json").write_text(json.dumps({
                "profile": profile, "order": order, "round": index+1,
                "bytes": BLOCK, "warmup": WARMUP, "durations_ns": ns,
                "final_readback": "matched", "qualification": False,
            }) + "\n")
            values[profile].append(samples[94])
    return {"status": "MEASURED", "qualification": False, "bytes_per_write": BLOCK,
            "samples_per_round": MEASURED, "warmup": WARMUP,
            "p95_ms": {k: [v / 1_000_000 for v in row] for k, row in values.items()}}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("previous", type=Path, help="Existing qualification directory under .local")
    group = parser.add_mutually_exclusive_group()
    group.add_argument("--browser-only", action="store_true")
    group.add_argument("--storage-only", action="store_true")
    args = parser.parse_args()
    base = (PROJECT / ".local").resolve()
    old = args.previous.resolve()
    report = old / "drill/report.html"
    if not (old.is_relative_to(base) and old != base and old.is_dir()):
        parser.error("Supply a qualification directory under the project's .local folder")
    if not args.storage_only and (not report.is_file() or not report.resolve().is_relative_to(old)):
        parser.error("Expected a local drill/report.html under the selected directory")
    out = Path(tempfile.mkdtemp(prefix="recheck-", dir=base)).resolve()
    summary = {"source_run": old.name, "qualification": False}
    print(f"Private recheck directory {out}", flush=True)
    failed = False
    for step, skip, run in (("browser", args.storage_only, lambda: browser(report, out)),
                            ("storage", args.browser_only, lambda: storage(out))):
        if skip:
            continue
        print(f"Running {step}", flush=True)
        try:
            section = run()
        except (OSError, ValueError, TypeError, KeyError, subprocess.TimeoutExpired) as error:
            section = {"status": "FAIL", "diagnostic": type(error).__name__}
            if isinstance(error, OSError):
                section["errno"] = error.errno
        summary[step] = section
        failed |= section.get("status") != ("PASS" if step == "browser" else "MEASURED")
        (out / "recheck.json").write_text(json.dumps(summary, indent=2) + "\n")
        print(json.dumps(section, indent=2), flush=True)
    return 1 if failed else 0


if __name__ == "__main__":
    raise SystemExit(main())
