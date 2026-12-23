"""Qualify clean and interrupted recovery using owned synthetic processes."""
import argparse
from contextlib import chdir, contextmanager
import errno
import json
from pathlib import Path
import select
import socket
import subprocess
import tempfile
import time


def lifecycle_complete(trace, mode):
    milestones = ["initialized", "P1_launch", "P1_ready", "before_arrival", "freeze_ack",
                  "initial_frozen_probe", "P1_reaped", "P2_launch", "P2_ready",
                  "freeze_recovered", "frozen_probe", "release_ack", "after_arrival", "P2_reaped"]
    positions = {item["stage"]: index for index, item in enumerate(trace)}
    stage_counts = {item: sum(row["stage"]==item for row in trace) for item in milestones}
    return (all(count==1 for count in stage_counts.values())
            and [positions[item] for item in milestones] == sorted(positions[item] for item in milestones)
            and trace[positions["P1_reaped"]]["stop"] == mode
            and trace[positions["P1_launch"]]["launch"] != trace[positions["P2_launch"]]["launch"]
            and trace[positions["freeze_ack"]]["generation"]
            == trace[positions["freeze_recovered"]]["generation"])


class Peer:
    def __init__(self, child):
        self.child = child
        self.index = 0
        self.pending = bytearray()

    def rpc(self, method, params=None, notify=False):
        self.index += 1
        request = {"jsonrpc": "2.0", "method": method}
        if params is not None:
            request["params"] = params
        if not notify:
            request["id"] = self.index
        self.child.stdin.write((json.dumps(request) + "\n").encode())
        self.child.stdin.flush()
        if notify:
            return None
        import os
        deadline = time.monotonic() + 5
        while b"\n" not in self.pending:
            timeout = max(0, deadline-time.monotonic())
            assert select.select([self.child.stdout], [], [], timeout)[0], "stdio response timed out"
            chunk = os.read(self.child.stdout.fileno(), 4096)
            assert chunk, "stdio closed before acknowledgement"
            self.pending.extend(chunk)
            assert len(self.pending) <= 65536, "stdio response limit exceeded"
        response, tail = self.pending.split(b"\n", 1)
        self.pending = tail
        decoded = json.loads(response)
        assert decoded["id"] == self.index
        return decoded["result"]

    def ready(self):
        result = self.rpc("initialize", {"protocolVersion": "2025-11-25", "capabilities": {},
                                         "clientInfo": {"name": "fixture", "version": "1"}})
        assert result["protocolVersion"] == "2025-11-25"
        self.rpc("notifications/initialized", notify=True)
        assert self.rpc("tools/list")["tools"]

    def read(self, operation):
        return self.rpc("tools/call", {"name": "read", "arguments": {
            "operation_id": operation}})["structuredContent"]


@contextmanager
def owned(args, log):
    with log.open("wb") as errors:
        child = subprocess.Popen(args, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=errors)
        try:
            yield Peer(child)
        finally:
            if child.poll() is None:
                child.kill()
            child.wait(timeout=5)
            child.stdin.close()
            child.stdout.close()


def exercise(binary, root, fixture, interrupted, trace):
    def mark(stage, **values):
        trace.append({"stage": stage, **values})
        (root.parent / "lifecycle.json").write_text(json.dumps(trace, indent=2))

    def cli(*args):
        return subprocess.check_output([binary, *map(str, args)], timeout=5, text=True)

    if fixture:
        root.mkdir(mode=0o700)
        (root / "operator-step.json").write_text('{"now":0}')
    else:
        cli("init", root)
    mark("initialized")

    def admin(peer, command):
        mark("operator_request", command=command)
        if fixture:
            if command != "status":
                (root / "operator-step.json").write_text(json.dumps(
                    {"now": 1, "control": command, "scope": "A"}))
            peer.rpc("ping")
            return json.loads((root / "status.json").read_text())
        params = ("--json",) if command == "status" else ("A",)
        output = json.loads(cli(command, root, *params))
        if command != "status":
            assert output["status"] == "OK"
        return output

    mode = "interrupted" if interrupted else "clean"
    for number in (1, 2):
        launch = f"P{number}"
        args = [fixture, str(root), *(["--reopen"] if number == 2 else [])] if fixture else [
            binary, "serve", "--stdio", str(root)]
        log = root.parent / f"{launch}.stderr"
        with owned(args, log) as peer:
            mark(f"{launch}_launch", launch=launch, pid=peer.child.pid)
            if not fixture:
                deadline = time.monotonic() + 5
                while not (root / "operator.sock").is_socket():
                    code = peer.child.poll()
                    if code is not None:
                        raise ChildProcessError(f"Listener exited before readiness (exit {code})")
                    if time.monotonic() >= deadline:
                        raise TimeoutError("Listener did not appear in five seconds")
                    time.sleep(0.02)
            peer.ready()
            if not fixture:
                # Interrupted P1 may have left a stale socket. P2 only starts MCP
                # after binding its own listener, so wait for the handshake.
                assert (root / "operator.sock").is_socket(), "Listener not present after handshake"
                mark(f"{launch}_bind")
            mark(f"{launch}_ready")
            if number == 1:
                assert peer.read("before")["verdict"] == "ADMIT"
                mark("before_arrival")
                generation = admin(peer, "freeze")["generation"]
                assert generation == 1
                mark("freeze_ack", generation=generation)
                assert peer.read("during")["reason"] == "FREEZE_ACTIVE"
                mark("initial_frozen_probe")
            else:
                recovered = admin(peer, "status")
                assert recovered["zones"]["A"]["frozen"] and recovered["generation"] == generation
                mark("freeze_recovered", generation=recovered["generation"])
                assert peer.read("reopened")["reason"] == "FREEZE_ACTIVE"
                mark("frozen_probe")
                assert admin(peer, "release")["generation"] == generation + 1
                mark("release_ack")
                assert not admin(peer, "status")["zones"]["A"]["frozen"]
                assert peer.read("after")["verdict"] == "ADMIT"
                mark("after_arrival")
            stop = mode if number == 1 else "clean"
            if stop == "interrupted":
                peer.child.kill()
                assert peer.child.wait(timeout=5) < 0
            else:
                peer.child.stdin.close()
                assert peer.child.wait(timeout=5) == 0
            mark(f"{launch}_reaped", stop=stop, code=peer.child.returncode)

    state = json.loads((root / "gate/state.json").read_text())
    changes = [(row["operation"], row["generation"], row["after_sequence"]) for row in state["changes"]]
    assert changes == [("freeze", generation, 1), ("release", generation + 1, 3)]
    assert [(row["operation"], row["phase"], row["generation"]) for row in state["events"]] == [
        ("before", "RECEIVED", 0), ("during", "WITHHELD", generation),
        ("reopened", "WITHHELD", generation), ("after", "RECEIVED", generation+1)]
    assert all(row["scope"] == "A" for row in state["events"])
    rows = [json.loads(line) for line in (root / "receiver.jsonl").read_text().splitlines()]
    assert [(row["scope"], row["operation"], row["sequence"]) for row in rows] == [
        ("A", "before", 1), ("A", "after", 4)]
    assert lifecycle_complete(trace, mode)
    return {"status": "PASS", "stop": mode, "freeze_generation": generation,
            "new_frozen_scope_handoffs": 0, "receiver_operations": ["before", "after"]}


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("binary")
    parser.add_argument("--fixture")
    parser.add_argument("--output")
    args = parser.parse_args()
    if not __debug__:
        parser.error("Qualification requires Python assertions enabled")
    Path(".local").mkdir(mode=0o700, exist_ok=True)
    binary = str(Path(args.binary).resolve(strict=True))
    fixture = str(Path(args.fixture).resolve(strict=True)) if args.fixture else None
    output = Path(args.output) if args.output else Path(tempfile.mkdtemp(prefix="p03-", dir=".local"))
    if args.output:
        if not output.resolve().is_relative_to(Path(".local").resolve()):
            parser.error("output must be under .local")
        output.mkdir(mode=0o700)
    result = {"profile": "fixture_host_subprocess" if fixture else "linux_operator_socket",
              "status": "NOT RUN", "runs": []}
    try:
        if not fixture:
            probe_stage = "unix_socket_create"
            try:
                with chdir(output), socket.socket(socket.AF_UNIX) as probe:
                    probe_stage = "unix_socket_bind_probe"
                    probe.bind("probe.sock")
                    Path("probe.sock").unlink()
            except OSError as error:
                result["preflight"] = {"stage":probe_stage,"errno":error.errno,"message":error.strerror}
            else:
                result["preflight"] = {"stage":probe_stage,"status":"PASS"}
        for interrupted in (False, True):
            home = output / ("interrupted" if interrupted else "clean")
            home.mkdir(mode=0o700)
            trace = []
            try:
                # Single-threaded driver. The executables are absolute. Both the
                # listener and every control client use state/operator.sock from
                # the same private case directory, even under a deep checkout.
                with chdir(home):
                    result["runs"].append(exercise(binary, Path("state"), fixture, interrupted, trace))
            except Exception:
                result["case"] = home.name
                result["stage"] = trace[-1]["stage"] if trace else "initialize"
                if not fixture:
                    for log in home.glob("P*.stderr"):
                        import re
                        if match := re.search(rb"Operator listener setup failed \(OS error (\d+)\)", log.read_bytes()):
                            number = int(match[1])
                            result.update(stage="listener_setup", errno=number,
                                          message=__import__("os").strerror(number))
                raise
        result["status"] = "PASS"
    except Exception as error:
        blocked = result.get("errno") in (errno.EPERM, errno.EACCES)
        result["status"] = "BLOCKED" if blocked else "FAIL"
        result["error_class"] = type(error).__name__
        # Keep paths, arguments and payloads out of exported diagnostics.
        tb = error.__traceback__
        while tb is not None:
            if tb.tb_frame.f_code.co_filename == __file__:
                result["driver_line"] = tb.tb_lineno
            tb = tb.tb_next
        if type(error) in (ChildProcessError, TimeoutError, AssertionError) and error.args:
            result["detail"] = str(error)[:140]
    print(json.dumps(result))
    (output / "result.json").write_text(json.dumps(result, indent=2))
    return {"PASS": 0, "FAIL": 1, "BLOCKED": 3}[result["status"]]


if __name__ == "__main__":
    raise SystemExit(main())
