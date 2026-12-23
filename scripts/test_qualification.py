"""Unit tests for the qualification harness. No Rust process or live socket."""
from contextlib import chdir, redirect_stdout
import io
import json
import os
from pathlib import Path
import sys
import tempfile
import unittest
from unittest.mock import patch

import operator_socket_check as driver
from qualify_local import reconcile


class DriverPaths(unittest.TestCase):
    def check_paths(self, output_option):
        observed = []

        def capture(binary, root, fixture, interrupted, trace):
            endpoint = root / "operator.sock"
            observed.append((endpoint, endpoint.resolve()))
            if interrupted:
                raise AssertionError("test stop")
            return {"status": "TEST_ONLY"}

        with tempfile.TemporaryDirectory() as tmp:
            deep = Path(tmp).resolve() / ("deep project " + "x"*105 + "\u00e9")
            deep.mkdir()
            explicit = deep / ".local" / "q03-abcd" / "operator"
            explicit.parent.mkdir(parents=True)
            args = ["check", sys.executable]
            if output_option:
                args.extend(["--output", str(explicit if output_option == "absolute"
                                               else explicit.relative_to(deep))])
            output = io.StringIO()
            with chdir(deep), patch.object(sys, "argv", args), redirect_stdout(output), \
                    patch.object(driver, "exercise", side_effect=capture), \
                    patch.object(driver.socket, "socket") as socket:
                probe = socket.return_value.__enter__.return_value
                probe.bind.side_effect = lambda path: Path(path).touch(exist_ok=False)
                self.assertEqual(driver.main(), 1)
                self.assertEqual(Path.cwd(), deep)
                probe.bind.assert_called_once_with("probe.sock")
            report = json.loads(output.getvalue())
            self.assertEqual(report["case"], "interrupted")
            self.assertEqual(report["error_class"], "AssertionError")
            self.assertEqual(len(observed), 2)
            actual_out = observed[0][1].parents[2]
            if output_option:
                self.assertEqual(actual_out, explicit)
            for (relative, resolved), name in zip(observed, ("clean", "interrupted"), strict=True):
                self.assertEqual(resolved, actual_out / name / "state/operator.sock")
                self.assertGreater(len(os.fsencode(resolved)), 107)
                self.assertEqual(relative, Path("state/operator.sock"))
                self.assertLessEqual(len(os.fsencode(relative)), 107)

    def test_auto_path(self):
        self.check_paths(None)

    def test_absolute_path(self):
        self.check_paths("absolute")

    def test_relative_path(self):
        self.check_paths("relative")


class BenchRecords(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.folder = Path(tmp.name)
        (self.folder / "gate").mkdir()
        self.state = {"events": [], "changes": [], "generation": 240, "global": False,
                      "zones": {"A": {"frozen": False}}}
        self.receipts = []
        for i in range(120):
            common = dict(sequence=i+1, operation=f"read{i}", scope="A")
            self.receipts.append(dict(common, action="read"))
            self.state["events"].append(dict(common, root="A1", capability="read",
                generation=2*i, verdict="ADMIT", phase="RECEIVED", reason="AUTHORIZED",
                receiver_evidence="ARRIVAL_ACKNOWLEDGED"))
            for j, action in enumerate(("freeze", "release")):
                self.state["changes"].append(dict(operation=action, after_sequence=i+1,
                                                   generation=2*i+j+1, scope="A"))

    def check(self):
        (self.folder / "gate/state.json").write_text(json.dumps(self.state))
        (self.folder / "receiver.jsonl").write_text("".join(json.dumps(row)+"\n" for row in self.receipts))
        return reconcile(self.folder)

    def test_matched(self):
        self.assertEqual(self.check(), {"verified_receipts": 120, "verified_controls": 240})

    def test_duplicate(self):
        self.receipts[-1] = self.receipts[-2]
        with self.assertRaises(ValueError):
            self.check()

    def test_unknown_receipt(self):
        self.state["events"][64]["phase"] = "UNKNOWN"
        with self.assertRaises(ValueError):
            self.check()

    def test_missing_warmup(self):
        self.receipts.pop(0)
        with self.assertRaises(ValueError):
            self.check()

    def test_wrong_generation(self):
        self.state["changes"][37]["generation"] += 1
        with self.assertRaises(ValueError):
            self.check()


if __name__ == "__main__":
    unittest.main()
