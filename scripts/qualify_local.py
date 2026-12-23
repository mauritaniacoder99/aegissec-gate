"""Run offline qualification in a fresh .local directory and retain partial records."""
import argparse
from collections import Counter
import hashlib
import importlib.util
import json
from pathlib import Path
import re
import shutil
import statistics
import subprocess
import sys
import tempfile

from operator_socket_check import lifecycle_complete

TOOLCHAIN = "+1.99.1"
BIN = "target/release/aegissec-gate"
FIXTURE = "target/release/examples/sdk_fixture_host"
PROFILE = "single_client_synced_local"


def read(path):
    return json.loads(Path(path).read_text())


def sha(path):
    return hashlib.sha256(Path(path).read_bytes()).hexdigest()


def timing_check(summary, raw, *, diagnostic):
    assert summary["run"] == raw["run"] and raw["schema"] == 1 and raw["unit"] == "ns"
    assert summary["diagnostic"] is diagnostic and raw["diagnostic"] is diagnostic
    assert summary["concurrency"] == 1 and summary["durability"] == "synced snapshot+directory and synced receiver ledger"
    assert summary["completed_operations"] == 120 and summary["failed_operations"] == 0
    samples = raw["operations"]
    assert [row["sample"] for row in samples] == list(range(1,121))
    assert [row["warmup"] for row in samples] == [True]*20 + [False]*100
    assert all(type(row[k]) is int and row[k] > 0 for row in samples
               for k in ("admission_ns", "end_to_end_ns", "freeze_ns"))
    assert all(row["admission_ns"] <= row["end_to_end_ns"] for row in samples)
    for path, field in (("durable_admission","admission_ns"),("end_to_end","end_to_end_ns"),("freeze_acknowledgement","freeze_ns")):
        values = sorted(row[field] for row in samples if not row["warmup"])
        assert summary[path]["samples"] == len(values) == 100
        assert [summary[path][f"p{n}_ns"] for n in (50,95,99)] == [values[n-1] for n in (50,95,99)]
    if diagnostic:
        timed = [row for row in samples if not row["warmup"]]
        keys = ("snapshot_serialize","snapshot_write","snapshot_file_sync","snapshot_replace","snapshot_directory_sync")
        assert all(len(row["stages_ns"][key])==2 for row in timed for key in keys)
        assert all(len(row["stages_ns"][key])==1 for row in timed for key in
                   ("policy_evaluate","receiver_persist","receiver_sync","admission_commit","receipt_commit"))
        # Sum related intervals per operation before taking a median.
        sync_share = [sum(row["stages_ns"][key][0] for key in ("snapshot_file_sync","snapshot_directory_sync"))
                      / row["admission_ns"] for row in timed]
        return {"median_admission_sync_share": statistics.median(sync_share),
                "empty_probe_p50_ns": statistics.median(raw["instrumentation_empty_probe_ns"]),
                "stage_medians_ns":{key:[statistics.median(row["stages_ns"][key][i] for row in timed)
                   for i in range(len(timed[0]["stages_ns"][key]))] for key in timed[0]["stages_ns"]}}
    assert all(row["stages_ns"] is None for row in samples)
    return {"under_20_ms": summary["durable_admission"]["p95_ns"] < 20_000_000}


def reconcile(folder):
    """Check all 120 reads, including warm-ups, after the timed workload."""
    state = read(folder / "gate/state.json")
    receipts = [json.loads(line) for line in (folder / "receiver.jsonl").read_text().splitlines()]
    events, changes = state["events"], state["changes"]
    if len(events) != 120 or len(receipts) != 120 or len(changes) != 240:
        raise ValueError("Expected 120 events, 120 receipts and 240 control records")
    for index, (event, receipt) in enumerate(zip(events, receipts, strict=True)):
        sequence = index + 1
        op = f"read{index}"
        expected = {"scope": "A", "sequence": sequence, "operation": op}
        if receipt != {**expected, "action": "read"}:
            raise ValueError(f"Incorrect receipt at sequence {sequence}")
        expected.update(root="A1", generation=index*2, capability="read", verdict="ADMIT",
                        reason="AUTHORIZED", phase="RECEIVED", receiver_evidence="ARRIVAL_ACKNOWLEDGED")
        if any(event.get(k) != v for k, v in expected.items()):
            raise ValueError(f"Incorrect or unconfirmed gate event at sequence {sequence}")
        for offset, action in enumerate(("freeze", "release")):
            pos = index*2 + offset
            change = changes[pos]
            if (change["scope"], change["after_sequence"], change["generation"],
                    change["operation"]) != ("A", sequence, pos+1, action):
                raise ValueError(f"Incorrect control at generation {pos+1}")
    if state["generation"] != 240 or state["global"] or state["zones"]["A"]["frozen"]:
        raise ValueError("Unexpected final containment state")
    return {"verified_receipts": len(receipts), "verified_controls": len(changes)}


def discrepancy_tests():
    fixture = {"run":"one"}
    for summary,raw in [(fixture,{"run":"other"}),(fixture,{})]:
        try:
            timing_check(summary,raw,diagnostic=False)
        except (AssertionError,KeyError):
            pass
        else:
            raise AssertionError("Invalid timing identity accepted")
    with tempfile.TemporaryDirectory(prefix="missing-timing-",dir=".local") as location:
        try:
            read(Path(location)/"missing.json")
        except FileNotFoundError:
            pass
        else:
            raise AssertionError("Missing timing was accepted")
    assert not lifecycle_complete([], "clean")
    assert not lifecycle_complete([{"stage":"P2_ready"}], "interrupted")


class Qualification:
    def __init__(self, out):
        self.out = out
        self.summary = {"schema":1,"work_order":"v0.3","package_version":"0.1.0","run_id":out.name,
                        "profile":"synthetic_local_qualification","build":None,"checks":{},"status":"NOT RUN"}
        self.flush()

    def flush(self):
        (self.out / "summary.json").write_text(json.dumps(self.summary,indent=2,sort_keys=True)+"\n")

    def record(self,name,status,**fields):
        self.summary["checks"][name] = {"status":status,**fields}
        self.flush()

    def run(self,name,args,seconds=120,optional=False):
        try:
            process = subprocess.run(args,capture_output=True,text=True,timeout=seconds,
                                     env={**__import__("os").environ,"TMPDIR":str(self.out.resolve())})
        except (FileNotFoundError,subprocess.TimeoutExpired) as error:
            self.record(name,"NOT RUN" if optional and isinstance(error,FileNotFoundError) else "FAIL",
                        diagnostic=type(error).__name__)
            return None
        (self.out/f"{name}.stdout").write_text(process.stdout)
        (self.out/f"{name}.stderr").write_text(process.stderr)
        data = {}
        try:
            parsed = json.loads(process.stdout)
            if isinstance(parsed,dict):
                data = parsed
        except json.JSONDecodeError:
            pass
        blocked = process.returncode==3 and name in {"operator","fresh_process","browser"}
        status = "PASS" if process.returncode==0 else "BLOCKED" if blocked else "FAIL"
        self.record(name,status,exit_code=process.returncode,evidence=f"{name}.stdout",**(
            {"observation":data} if data else {}))
        return process

    def finish(self):
        checks = self.summary["checks"]
        statuses = {result["status"] for result in checks.values()}
        self.summary["status"] = ("FAIL" if "FAIL" in statuses else "BLOCKED"
                                  if statuses & {"BLOCKED","NOT RUN"} else "PASS")
        self.flush()
        try:
            from jsonschema import Draft202012Validator
            Draft202012Validator(read("schemas/qualification-v03.schema.json")).validate(self.summary)
        except ImportError:
            self.record("summary_schema","NOT RUN",diagnostic="Python jsonschema unavailable")
            if self.summary["status"]=="PASS":
                self.summary["status"]="BLOCKED"
        except Exception:
            self.record("summary_schema","FAIL",diagnostic="Summary did not validate")
            self.summary["status"]="FAIL"
        else:
            self.record("summary_schema","PASS")
        self.flush()
        print(f"{self.summary['status']} {self.out / 'summary.json'}",flush=True)
        return {"PASS":0,"FAIL":1,"BLOCKED":3}[self.summary["status"]]


def check_export(q):
    out = q.out
    report = out/"drill/report.html"
    q.run("independent", [sys.executable,"scripts/verify_drill_export.py",str(out/"drill")])
    actual = read(out/"independent.stdout")
    # These fixed counts belong to qualification, not the renderer or reader.
    assert actual["counts"]=={"ADMIT":13,"DENY":7,"HOLD":4,"arrivals":13,"decisions":24,
        "duplicates":1,"logical_steps":39,"operator_results":14}
    gold = read("fixtures/corpus.json")
    for case in gold:
        name=case["case"]
        observed=actual["cases"][name]
        assert (observed["receiver_operations"],observed["spent"]) == (case["received"],case["spent"])
        q.run("verify-"+name,[BIN,"evidence","verify",str(out/"drill"/name)])
    operations=Counter()
    for case in gold:
        for line in (out/"drill"/case["case"]/"timeline.jsonl").read_text().splitlines():
            row=json.loads(line)
            if row["record"]=="observed" and row["outcome"]["source"]=="operator_result":
                operations[row["outcome"]["method"]]+=1
    assert operations=={"approve":4,"freeze_barrier":3,"release_barrier":3,"store_reopen":2,"logical_reconnect":2}
    assert actual["cases"]["freeze_survives_restart"]["cross_scope_arrival_steps"]==[4]
    counts=dict(re.findall(r'id="count-(\w+)">(\d+)</dd>',report.read_text()))
    assert counts=={"steps":"39","decisions":"24","controls":"14","duplicates":"1","arrivals":"13","effects":"0"}
    q.record("gold_case_regression","PASS",counts=actual["counts"],control_mechanisms=dict(operations))


def main():
    parser=argparse.ArgumentParser()
    parser.add_argument("--operator-only",action="store_true")
    parser.add_argument("--output")
    parser.add_argument("--system-toolchain", action="store_true",
                        help="Use cargo and rustc on PATH for a separate host run")
    args=parser.parse_args()
    if not __debug__:
        parser.error("Qualification requires Python assertions enabled")
    if args.operator_only and args.system_toolchain:
        parser.error("--operator-only uses the existing executable without rebuilding")
    Path(".local").mkdir(mode=0o700, exist_ok=True)
    out = Path(args.output) if args.output else Path(tempfile.mkdtemp(prefix="q03-",dir=".local"))
    if args.output:
        if not out.resolve().is_relative_to(Path(".local").resolve()):
            parser.error("output must be under .local")
        out.mkdir(mode=0o700)
    q=Qualification(out)
    print(f"Qualification output {out}",flush=True)
    if args.operator_only:
        q.run("operator",[sys.executable,"scripts/operator_socket_check.py",BIN,"--output",str(out/"operator")],90)
        return q.finish()
    toolchain = [] if args.system_toolchain else [TOOLCHAIN]
    q.record("toolchain_selection", "PASS", selection="system" if args.system_toolchain else TOOLCHAIN)
    q.run("release_tests",["cargo",*toolchain,"test","--release","--offline","--locked"],240)
    q.run("release_build",["cargo",*toolchain,"build","--release","--offline","--locked",
                           "--bin","aegissec-gate","--example","sdk_fixture_host"],240)
    q.run("formatter",["cargo",*toolchain,"fmt","--check"])
    q.run("clippy",["cargo",*toolchain,"clippy","--offline","--locked","--all-targets","--","-D","warnings"])
    if q.summary["checks"]["release_build"]["status"]!="PASS":
        return q.finish()
    files=[Path("Cargo.toml"),Path("Cargo.lock"),*Path("src").glob("*.rs"),
           *Path("fixtures").glob("*.json"),Path("examples/sdk_fixture_host.rs")]
    manifest="".join(f"{sha(path)}  {path.as_posix()}\n" for path in sorted(files))
    (out/"build-inputs.sha256").write_text(manifest)
    q.summary["build"]={"profile":"release","executable_sha256":sha(BIN),
        "build_inputs_sha256":sha(out/"build-inputs.sha256"),"fixture_sha256":sha(FIXTURE),
        "rustc":subprocess.check_output(["rustc",*toolchain,"--version"],text=True,timeout=5).strip()}
    count=sum(map(int,re.findall(r"test result: ok\. (\d+) passed",
                                (out/"release_tests.stdout").read_text())))
    q.summary["test_count"]=count
    suite = (out/"release_tests.stdout").read_text()
    for name,test in {
        "mixed_scope":"mcp_child_and_host_parent_share_classification_quota_and_freeze",
        "uncertain_delivery":"restart_between_receiver_and_receipt_commit",
        "started_before_freeze":"freeze_and_reserved_local_start_share_one_barrier",
    }.items():
        passed = f"test {test} ... ok" in suite
        q.record(name,"PASS" if passed else "FAIL",evidence="release_tests.stdout",test=test)

    q.flush()
    build_host = subprocess.check_output(["uname","-sm"],text=True,timeout=5).strip()
    filesystem = subprocess.check_output(["stat","-f","-c","%T",str(out)],text=True,timeout=5).strip()
    cpu = next((line.partition(":")[2].strip() for line in Path("/proc/cpuinfo").read_text().splitlines()
                if line.startswith("model name")),"Unreported")
    q.record("measurement_environment","PASS",host=build_host,filesystem=filesystem,cpu=cpu,
             percentile="nearest rank",unit="ns")
    q.run("help",[BIN,"--help"])
    q.run("drill",[BIN,"drill",str(out/"drill"),"--json"])
    try:
        check_export(q)
        discrepancy_tests()
        q.record("discrepancy_checks","PASS")
    except (AssertionError,ValueError,OSError,KeyError) as error:
        q.record("independent_cross_check","FAIL",diagnostic=type(error).__name__)
    available=subprocess.check_output(["locale","-a"],text=True).splitlines()
    locales=["C"] + (["en_US.utf8"] if "en_US.utf8" in available else [])
    q.run("english",[sys.executable,"scripts/check_english.py",BIN,str(out/"drill/report.html"),*locales])
    q.run("operator",[sys.executable,"scripts/operator_socket_check.py",BIN,"--output",str(out/"operator")],90)
    q.run("fresh_process",[sys.executable,"scripts/operator_socket_check.py",BIN,"--fixture",FIXTURE,
                            "--output",str(out/"fixture-recovery")],90)
    if importlib.util.find_spec("mcp"):
        q.run("sdk_corpus",[sys.executable,"scripts/sdk_corpus.py",FIXTURE])
        q.run("sdk_demo",[sys.executable,"scripts/sdk_roundtrip.py",BIN])
    else:
        q.record("sdk","NOT RUN",diagnostic="Local MCP SDK unavailable")
    chrome=shutil.which("chromium") or next(iter(sorted(Path.home().glob(
        ".cache/ms-playwright/chromium_headless_shell-*/chrome-headless-shell-linux64/chrome-headless-shell"))),None)
    if chrome and shutil.which("node"):
        chrome_version = subprocess.run([str(chrome),"--version"],timeout=5,capture_output=True,text=True)
        q.run("browser",["node","scripts/check_report_layout.mjs",str(chrome),str(out/"drill/report.html"),
                         str(out/"chromium")],20)
        q.summary["checks"]["browser"]["version"]=chrome_version.stdout.strip()
    else:
        q.record("browser","NOT RUN",diagnostic="No local Chromium and Node layout runner")
    firefox = shutil.which("firefox")
    if firefox:
        direct = Path("/usr/lib/firefox/firefox")
        firefox = str(direct) if direct.is_file() else firefox
        ff_dir = out/"firefox"
        ff_dir.mkdir()
        (ff_dir/"user.js").write_text(
            'user_pref("network.proxy.type", 1);\n'
            'user_pref("network.proxy.http", "127.0.0.1");\n'
            'user_pref("network.proxy.http_port", 1);\n'
            'user_pref("network.proxy.ssl", "127.0.0.1");\n'
            'user_pref("network.proxy.ssl_port", 1);\n'
            'user_pref("network.captive-portal-service.enabled", false);\n'
            'user_pref("network.connectivity-service.enabled", false);\n'
            'user_pref("datareporting.policy.dataSubmissionEnabled", false);\n'
            'user_pref("app.update.enabled", false);\n')
        version=subprocess.run([firefox,"--version"],timeout=5,capture_output=True,text=True).stdout.strip()
        for width in (1280,375):
            name=f"firefox_{width}"
            p=q.run(name,[firefox,"--headless","--no-remote","--profile",str(ff_dir.resolve()),
                "--screenshot",str((ff_dir/f"{width}.png").resolve()),"--window-size",f"{width},900",
                (out/"drill/report.html").resolve().as_uri()],15)
            if p is not None and p.returncode<0:
                q.record(name,"BLOCKED",browser=version,viewport=[width,900],signal=-p.returncode,
                         evidence=f"{name}.stderr")
            elif p is not None and p.returncode==0:
                q.record(name,"PASS",browser=version,viewport=[width,900],claim="Screenshot only")
    else:
        q.record("firefox","NOT RUN",diagnostic="Local Firefox unavailable")
    times=[]
    for run in ["retained-1","retained-2","retained-3","diagnostic"]:
        diagnostic=run=="diagnostic"
        p=q.run(run,[BIN,"bench",str(out/run),*(["--diagnostic"] if diagnostic else [])],180)
        if p is None or p.returncode:
            continue
        try:
            value=json.loads(p.stdout)
            verification=timing_check(value,read(out/run/"samples.json"),diagnostic=diagnostic)
            verification.update(reconcile(out / run))
            q.summary["checks"][run]["verification"]=verification
            if not diagnostic:
                times.append(value["durable_admission"]["p95_ns"])
        except (AssertionError,ValueError,OSError,KeyError,TypeError,IndexError,AttributeError,ZeroDivisionError):
            q.record(run,"FAIL",diagnostic="Missing or inconsistent benchmark samples or receiver evidence")
    q.record("durable_target","PASS" if len(times)==3 and all(n<20_000_000 for n in times)
             else "FAIL" if any(n>=20_000_000 for n in times) else "NOT RUN",
             threshold_ns=20_000_000,valid_runs=len(times),p95_ns=times,
             median_p95_ns=statistics.median(times) if times else None,
             p95_range_ns=[min(times),max(times)] if times else [],
             comparison="inapplicable_no_storage_optimization")
    return q.finish()


if __name__=="__main__":
    raise SystemExit(main())
