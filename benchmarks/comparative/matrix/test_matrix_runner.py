"""Isolated verification of the runner: synthetic receipts test only, no perf claims."""
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

HERE = Path(__file__).resolve().parent


class RunnerTests(unittest.TestCase):
    def run_stub(self, scenario, engine="atom"):
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            executable = root / "raw-bench"
            executable.write_text("""#!/usr/bin/env bash
set -eu
echo "$3" >>"$MATRIX_TEST_TRACE"
if [[ "$3" == packed && "$MATRIX_TEST_SCENARIO" == failure ]]; then exit 42; fi
count="$1"
if [[ "$3" == packed && "$MATRIX_TEST_SCENARIO" == wrong-count ]]; then count=0; fi
if [[ "$3" == packed && "$MATRIX_TEST_SCENARIO" == missing ]]; then exit 0; fi
echo "mode=$3 records=$1 bytes=50 insert_s=0.1 exact_verified=$count"
""")
            executable.chmod(0o700)
            env = dict(os.environ, ATOMDB_MATRIX_ROOT=str(root), ATOMDB_MATRIX_TEMP=str(root / "tmp"),
                       ATOMDB_MATRIX_TOOLS=str(root), ATOMDB_RAW_BENCH=str(executable),
                       MATRIX_TEST_SCENARIO=scenario, MATRIX_TEST_TRACE=str(root / "trace"))
            result = subprocess.run(["bash", str(HERE / "run_matrix.sh"), "10", engine],
                                    env=env, text=True, capture_output=True)
            calls = (root / "trace").read_text().splitlines()
            return result, calls

    def test_valid_pair(self):
        run, calls = self.run_stub("ok")
        self.assertEqual(run.returncode, 0, run.stderr)
        self.assertEqual(calls, ["packed", "raw"])
        self.assertIn("PASS atom", run.stderr)

    def test_failing_packed_cannot_be_masked_by_raw(self):
        run, calls = self.run_stub("failure")
        self.assertNotEqual(run.returncode, 0)
        self.assertEqual(calls, ["packed"])
        self.assertNotIn("PASS atom", run.stderr)
        self.assertIn("FAIL atom (exit 42)", run.stderr)

    def test_wrong_or_missing_count(self):
        for scenario in ("wrong-count", "missing"):
            with self.subTest(scenario=scenario):
                run, calls = self.run_stub(scenario)
                self.assertEqual(calls, ["packed", "raw"])
                self.assertNotEqual(run.returncode, 0)
                self.assertNotIn("PASS atom", run.stderr)

    def test_all_returns_nonzero_if_any_engine_failed(self):
        run, calls = self.run_stub("failure", "all")
        self.assertNotEqual(run.returncode, 0)
        self.assertEqual(calls, ["packed"])
        self.assertIn("FAIL atom", run.stderr)
        self.assertIn("FAIL duck", run.stderr)


if __name__ == "__main__":
    unittest.main()
