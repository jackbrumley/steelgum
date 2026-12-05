"""Tests for the coverage ledger: validation, attribution, the ratchet and updates."""

import json
from pathlib import Path
import unittest

import coverage


def ledger_text(crates):
    return json.dumps({"version": 1, "crates": crates})


def entry(lines, workspace="."):
    return {"workspace": workspace, "lines": lines}


def report(*files):
    return {"data": [{"files": [
        {"filename": name, "summary": {"lines": {"covered": covered, "count": count}}}
        for name, covered, count in files]}]}


class ParseTest(unittest.TestCase):
    def test_valid_ledger(self):
        parsed = coverage.parse_ledger(ledger_text({"a": entry(81.5), "b": entry(100)}))
        self.assertEqual(parsed, {"a": entry(81.5), "b": entry(100)})

    def test_rejects_malformed_entries(self):
        for bad in ({"a": entry(101)}, {"a": entry(-1)}, {"a": entry("80")},
                    {"a": entry(True)}, {"a": entry(50, " ")}, {"a": {"lines": 50}},
                    {"a": {**entry(50), "extra": 1}}):
            with self.subTest(bad=bad), self.assertRaises(coverage.LedgerError):
                coverage.parse_ledger(ledger_text(bad))

    def test_rejects_bad_shape_and_version(self):
        for bad in ("[]", "{", json.dumps({"version": 9, "crates": {}}),
                    json.dumps({"version": 1, "crates": {}, "extra": 1})):
            with self.subTest(bad=bad), self.assertRaises(coverage.LedgerError):
                coverage.parse_ledger(bad)

    def test_render_round_trips_sorted(self):
        ledger = {"b": entry(10.0), "a": entry(20.25, "apps/x")}
        text = coverage.render_ledger(ledger)
        self.assertEqual(coverage.parse_ledger(text), ledger)
        self.assertLess(text.index('"a"'), text.index('"b"'))


class AttributionTest(unittest.TestCase):
    PACKAGES = {"outer": Path("/repo/crates/outer"),
                "inner": Path("/repo/crates/outer/inner")}

    def test_files_go_to_the_deepest_member_folder(self):
        measured = coverage.crate_coverage(report(
            ("/repo/crates/outer/src/lib.rs", 3, 4),
            ("/repo/crates/outer/inner/src/lib.rs", 1, 3),
            ("/repo/crates/outer/inner/src/more.rs", 1, 1)), self.PACKAGES)
        self.assertEqual(measured, {"outer": 75.0, "inner": 50.0})

    def test_files_outside_the_members_are_left_out(self):
        measured = coverage.crate_coverage(report(
            ("/repo/crates/outer/src/lib.rs", 1, 3),
            ("/repo/crates/outer/inner/src/lib.rs", 2, 2),
            ("/elsewhere/src/lib.rs", 0, 100)), self.PACKAGES)
        self.assertEqual(measured, {"outer": 33.33, "inner": 100.0})

    def test_a_member_without_lines_fails(self):
        with self.assertRaises(coverage.ReportError):
            coverage.crate_coverage(report(("/repo/crates/outer/src/lib.rs", 1, 2)),
                                    self.PACKAGES)


class CompareTest(unittest.TestCase):
    def test_within_tolerance_passes(self):
        ledger = {"a": entry(50.0), "b": entry(60.0)}
        check = coverage.compare(ledger, {"a": (".", 49.9), "b": (".", 60.1)}, {"."})
        self.assertEqual((check.errors, check.raised), ([], {}))

    def test_drop_past_tolerance_fails_and_is_never_raised(self):
        check = coverage.compare({"a": entry(50.0)}, {"a": (".", 49.89)}, {"."})
        self.assertEqual(len(check.errors), 1)
        self.assertIn("fell from 50.00% to 49.89%", check.errors[0])
        self.assertEqual(check.raised, {})

    def test_rise_past_tolerance_fails_and_offers_a_raise(self):
        check = coverage.compare({"a": entry(50.0)}, {"a": (".", 50.11)}, {"."})
        self.assertIn("rose from 50.00% to 50.11%", check.errors[0])
        self.assertEqual(check.raised, {"a": entry(50.11)})

    def test_new_crate_fails_and_offers_an_entry(self):
        check = coverage.compare({}, {"a": ("apps/x", 70.0)}, {"apps/x"})
        self.assertIn("new crate", check.errors[0])
        self.assertEqual(check.raised, {"a": entry(70.0, "apps/x")})

    def test_removed_crate_fails_only_for_measured_workspaces(self):
        ledger = {"gone": entry(40.0), "other": entry(40.0, "apps/x")}
        check = coverage.compare(ledger, {}, {"."})
        self.assertEqual(len(check.errors), 1)
        self.assertIn("gone", check.errors[0])

    def test_moved_crate_fails(self):
        check = coverage.compare({"a": entry(50.0)}, {"a": ("apps/x", 50.0)}, {"apps/x"})
        self.assertIn("recorded under workspace .", check.errors[0])
        self.assertEqual(check.raised, {})


class RaiseTest(unittest.TestCase):
    def test_raises_and_adds_but_never_lowers(self):
        ledger = {"a": entry(50.0), "b": entry(80.0)}
        updated = coverage.raised_ledger(
            ledger, {"a": entry(55.0), "b": entry(70.0), "c": entry(10.0)})
        self.assertEqual(updated, {"a": entry(55.0), "b": entry(80.0), "c": entry(10.0)})
        self.assertEqual(ledger["a"], entry(50.0))


class WorkspaceTest(unittest.TestCase):
    def test_selects_every_workspace_by_default(self):
        self.assertEqual(coverage.selected_workspaces([]), list(coverage.WORKSPACE_FLAGS))

    def test_selects_by_folder_and_rejects_unknown(self):
        self.assertEqual(coverage.selected_workspaces(["."]), [coverage.ROOT])
        with self.assertRaises(coverage.ReportError):
            coverage.selected_workspaces(["nowhere"])


if __name__ == "__main__":
    unittest.main()
