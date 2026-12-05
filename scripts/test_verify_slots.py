"""Tests for the machine-wide verify.py slot limit."""

import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

import verify_slots
from verify_slots import SlotError


def dead_pid():
    """The PID of a process that has already exited."""
    child = subprocess.Popen([sys.executable, "-c", "pass"])
    child.wait()
    return child.pid


class SlotFolderTest(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.directory = Path(self.temporary.name) / "slots"
        self.messages = []

    def tearDown(self):
        self.temporary.cleanup()

    def output(self, message):
        self.messages.append(message)

    def write_holder(self, number, pid, process_start=None, cwd="/elsewhere"):
        self.directory.mkdir(mode=0o700, exist_ok=True)
        record = {"pid": pid, "process_start": process_start, "started": "",
                  "cwd": cwd, "command": "verify.py"}
        verify_slots.slot_path(self.directory, number).write_text(json.dumps(record))

    def wait(self, count, sleep=None):
        def no_sleep(_seconds):
            self.fail("waited although a slot was free")
        return verify_slots.wait_for_slot(
            self.directory, count, "verify.py", self.output, sleep=sleep or no_sleep,
            poll_seconds=0)


class AcquireAndReleaseTest(SlotFolderTest):
    def test_claims_the_lowest_free_slot_and_records_the_holder(self):
        self.assertEqual(self.wait(2), 1)
        record = json.loads(verify_slots.slot_path(self.directory, 1).read_text())
        self.assertEqual(record["pid"], os.getpid())
        self.assertEqual(record["cwd"], os.getcwd())
        self.assertEqual(record["command"], "verify.py")
        self.assertEqual(self.wait(2), 2)
        self.assertEqual(self.messages, ["Took verify slot 1 of 2.", "Took verify slot 2 of 2."])

    def test_release_removes_only_our_slot(self):
        number = self.wait(1)
        verify_slots.release(self.directory, number, self.output)
        self.assertFalse(verify_slots.slot_path(self.directory, number).exists())

    def test_release_leaves_another_holders_record(self):
        self.write_holder(1, os.getppid())
        verify_slots.release(self.directory, 1, self.output)
        self.assertTrue(verify_slots.slot_path(self.directory, 1).exists())
        self.assertIn("no longer ours", self.messages[-1])

    def test_held_slot_releases_when_the_body_raises(self):
        with self.assertRaises(RuntimeError):
            with verify_slots.held_slot(1, self.directory, self.output):
                self.assertTrue(verify_slots.slot_path(self.directory, 1).exists())
                raise RuntimeError("check failed")
        self.assertFalse(verify_slots.slot_path(self.directory, 1).exists())

    @unittest.skipIf(os.name == "nt", "POSIX folder permissions")
    def test_refuses_a_folder_others_can_write(self):
        self.directory.mkdir(mode=0o777)
        os.chmod(self.directory, 0o777)
        with self.assertRaisesRegex(SlotError, "mode 700"):
            self.wait(1)


class WaitingTest(SlotFolderTest):
    def test_waits_while_full_and_reports_once(self):
        self.write_holder(1, os.getppid(), cwd="/work/a")
        sleeps = []

        def sleep(seconds):
            sleeps.append(seconds)
            if len(sleeps) == 3:
                verify_slots.slot_path(self.directory, 1).unlink()

        self.assertEqual(self.wait(1, sleep=sleep), 1)
        self.assertEqual(len(sleeps), 3)
        self.assertEqual(self.messages[0], "Waiting for a verify slot (1 in use: /work/a)")
        self.assertEqual(len(self.messages), 2)
        self.assertRegex(self.messages[1], r"^Took verify slot 1 of 1 after \d+ s\.$")

    def test_a_fresh_unwritten_slot_counts_as_in_use(self):
        self.directory.mkdir(mode=0o700)
        verify_slots.slot_path(self.directory, 1).write_text("")
        number, holders = verify_slots.try_claim(
            self.directory, 1, verify_slots.own_record("verify.py"), self.output)
        self.assertIsNone(number)
        self.assertEqual(holders, ["(slot being written)"])


class StaleSlotTest(SlotFolderTest):
    def test_removes_a_slot_whose_process_has_exited(self):
        pid = dead_pid()
        self.write_holder(1, pid, cwd="/work/gone")
        self.assertEqual(self.wait(1), 1)
        self.assertIn(f"process {pid} from /work/gone is no longer running", self.messages[0])

    @unittest.skipUnless(Path("/proc/self/stat").exists(), "needs Linux process start times")
    def test_removes_a_slot_whose_pid_was_reused(self):
        parent = os.getppid()
        start = verify_slots.probe(parent).start
        self.write_holder(1, parent, process_start=start + 1)
        self.assertEqual(self.wait(1), 1)
        self.assertIn("no longer running", self.messages[0])

    def test_keeps_a_slot_whose_process_runs(self):
        parent = os.getppid()
        self.write_holder(1, parent, process_start=verify_slots.probe(parent).start)
        number, holders = verify_slots.try_claim(
            self.directory, 1, verify_slots.own_record("verify.py"), self.output)
        self.assertIsNone(number)
        self.assertEqual(holders, ["/elsewhere"])

    def test_removes_an_old_unreadable_slot(self):
        self.directory.mkdir(mode=0o700)
        path = verify_slots.slot_path(self.directory, 1)
        path.write_text("{")
        old = path.stat().st_mtime - verify_slots.UNREADABLE_GRACE_SECONDS - 1
        os.utime(path, (old, old))
        self.assertEqual(self.wait(1), 1)
        self.assertIn("Removed unreadable verify slot slot-1", self.messages[0])


class SlotCountTest(unittest.TestCase):
    def test_default(self):
        self.assertEqual(verify_slots.slot_count(None, {}), verify_slots.DEFAULT_SLOTS)

    def test_environment_variable(self):
        self.assertEqual(verify_slots.slot_count(None, {"STEELGUM_VERIFY_SLOTS": "2"}), 2)

    def test_option_wins_over_environment_variable(self):
        self.assertEqual(verify_slots.slot_count(6, {"STEELGUM_VERIFY_SLOTS": "2"}), 6)

    def test_bad_values_are_errors(self):
        for text in ("", "0", "-1", "abc", "2.5", " 3", "03"):
            with self.subTest(text=text):
                with self.assertRaisesRegex(SlotError, "positive whole number"):
                    verify_slots.slot_count(None, {"STEELGUM_VERIFY_SLOTS": text})

    def test_no_slot_needs_ci(self):
        verify_slots.require_ci_for_no_slot({"CI": "true"})
        for environment in ({}, {"CI": "1"}):
            with self.subTest(environment=environment):
                with self.assertRaisesRegex(SlotError, "only for CI"):
                    verify_slots.require_ci_for_no_slot(environment)


class VerifyOptionsTest(unittest.TestCase):
    def run_verify(self, *arguments, environment=None):
        script = Path(__file__).resolve().parent / "verify.py"
        return subprocess.run([sys.executable, script, *arguments], capture_output=True,
                              text=True, env={**os.environ, **(environment or {})})

    def test_rejects_a_bad_slots_option(self):
        result = self.run_verify("--slots", "0")
        self.assertEqual(result.returncode, 2)
        self.assertIn("--slots must be a positive whole number", result.stderr)

    def test_slots_and_no_slot_are_exclusive(self):
        result = self.run_verify("--slots", "2", "--no-slot")
        self.assertEqual(result.returncode, 2)
        self.assertIn("not allowed with argument", result.stderr)


if __name__ == "__main__":
    unittest.main()
