"""Tests for the game audit ledger: migration, mixed files and rule changes."""

import json
from pathlib import Path
import unittest
from unittest import mock

import game_audit_ledger as ledgers
import game_ledger_versions as versions
from test_game_audit import GameFixture

SCHEMAS = Path(__file__).resolve().parent.parent / "schemas"


def newer_rules():
    """Pretend the audit rules moved on, as they do when a rule changes."""
    return mock.patch.object(ledgers, "RULES_VERSION", ledgers.RULES_VERSION + 1)


class LedgerVersionTest(GameFixture, unittest.TestCase):
    def test_older_ledgers_are_refused_and_name_the_upgrade_command(self):
        ledger = self.init()
        version_2 = {key: value for key, value in ledger.items() if key != "kind"}
        version_2["version"] = 2
        version_1 = {key: value for key, value in version_2.items()
                     if key not in ("rules_version", "rebaselines")}
        version_1["version"] = 1
        for older in (version_1, version_2):
            with self.subTest(version=older["version"]):
                self.save(older)
                code, report = self.report()
                self.assertEqual(code, 1)
                self.assertIn(versions.UPGRADE_COMMAND, report["ledger"]["errors"][0])
                # Loading never rewrites the file.
                self.assertEqual(json.loads(self.ledger.read_text(encoding="utf-8")), older)

    def test_malformed_and_newer_headers_fail(self):
        ledger = self.init()
        cases = (
            (dict(ledger, version=4), "Update Steelgum"),
            (dict(ledger, version="3"), 'whole-number "version"'),
            (dict(ledger, kind="steelgum.scene"), "kind must be"),
            (dict(ledger, version=2), 'no "kind" field'),
            ({key: value for key, value in ledger.items() if key != "kind"}, '"kind"'),
        )
        for broken, message in cases:
            with self.subTest(message=message):
                self.save(broken)
                code, report = self.report()
                self.assertEqual(code, 1)
                self.assertIn(message, report["ledger"]["errors"][0])

    def test_init_writes_the_header_first(self):
        ledger = self.init()
        self.assertEqual(list(ledger)[:2], ["kind", "version"])
        self.assertEqual(ledger["kind"], versions.LEDGER_KIND)
        self.assertEqual(ledger["version"], versions.LEDGER_VERSION)
        self.assertEqual(ledger["rules_version"], ledgers.RULES_VERSION)
        self.assertEqual(ledger["rebaselines"], [])


class LedgerHistoryTest(unittest.TestCase):
    """The migration steps against their fixtures in schemas/steelgum.game-ledger/.

    The Rust test `every_script_kind_has_a_consistent_history` checks the same
    files against the schema snapshots.
    """

    folder = SCHEMAS / versions.LEDGER_KIND

    def read(self, name):
        return json.loads((self.folder / name).read_text(encoding="utf-8"))

    def test_each_step_makes_exactly_its_after_fixture(self):
        for start in range(1, versions.LEDGER_VERSION):
            with self.subTest(step=start):
                before = self.read(f"v{start}-to-v{start + 1}.before.json")
                after = self.read(f"v{start}-to-v{start + 1}.after.json")
                self.assertEqual(versions.stored_version(before), start)
                stepped = versions.step(before, start)
                self.assertEqual(stepped, after)
                self.assertEqual(list(stepped), list(after), "the header comes first")

    def test_the_example_is_current_and_upgrading_it_changes_nothing(self):
        example = self.read("example.json")
        versions.require_current(example)
        self.assertEqual(versions.upgrade(example), example)
        self.assertEqual(versions.upgrade(self.read("v1-to-v2.before.json")),
                         self.read("v2-to-v3.after.json"))

    def test_the_upgrade_command_prints_the_raised_ledger_and_writes_nothing(self):
        import contextlib, io, tempfile
        before_path = self.folder / "v1-to-v2.before.json"
        with tempfile.TemporaryDirectory() as folder:
            path = Path(folder) / ledgers.LEDGER_NAME
            path.write_text(before_path.read_text(encoding="utf-8"), encoding="utf-8")
            printed = io.StringIO()
            with contextlib.redirect_stdout(printed):
                self.assertEqual(versions.main(["--upgrade", str(path)]), 0)
            result = json.loads(printed.getvalue())
            self.assertEqual((result["from"], result["to"]), (1, versions.LEDGER_VERSION))
            self.assertEqual(result["ledger"], self.read("v2-to-v3.after.json"))
            self.assertEqual(path.read_text(encoding="utf-8"),
                             before_path.read_text(encoding="utf-8"))
        with contextlib.redirect_stderr(io.StringIO()):
            self.assertEqual(versions.main(["--upgrade"]), 2)

    def test_the_upgrade_runs_from_standard_input_with_no_other_script(self):
        # The Steelgum binary carries the module and runs it this way, with
        # no checkout beside it, so it must not import any other script.
        import subprocess, sys, tempfile
        source = Path(versions.__file__).read_text(encoding="utf-8")
        ledger = self.folder / "v2-to-v3.before.json"
        with tempfile.TemporaryDirectory() as folder:
            done = subprocess.run([sys.executable, "-I", "-", "--upgrade", str(ledger)],
                                  input=source, capture_output=True, text=True, cwd=folder,
                                  check=False)
        self.assertEqual(done.returncode, 0, done.stderr)
        self.assertEqual(json.loads(done.stdout)["ledger"], self.read("v2-to-v3.after.json"))

    def test_every_version_has_a_snapshot(self):
        for version in range(1, versions.LEDGER_VERSION + 1):
            self.assertTrue((self.folder / f"v{version}.json").is_file(), version)
        self.assertFalse((self.folder / f"v{versions.LEDGER_VERSION + 1}.json").exists())


class MixedFileTest(GameFixture, unittest.TestCase):
    def test_a_file_may_map_to_several_items_with_shares(self):
        ledger = self.init()
        ledger["files"]["src/main.rs"] = {
            "port_items": [2, 1, "game-rule"], "shares": {"2": 0.6, "1": 0.3},
            "note": "Menus, runner wiring and a rule.",
        }
        self.save(ledger)
        code, report = self.report()
        self.assertEqual(code, 0, report["ledger"]["errors"])
        row = next(row for row in report["files"] if row["path"] == "src/main.rs")
        self.assertEqual(row["port_item"], 2)
        self.assertEqual(row["port_items"], [2, 1, "game-rule"])
        code, output, _ = self.audit()
        self.assertIn("src/main.rs  (", output)
        self.assertIn("[mixed: 2 60%, 1 30%, game-rule]", output)

    def test_files_owning_input_report_raw_input_as_engine_work(self):
        with (self.game / "src/main.rs").open("a", encoding="utf-8") as main:
            main.write("fn quit() -> KeyCode { KeyCode::KeyQ }\n")
        ledger = self.init()
        self.assertEqual(ledger["baseline"]["flags"]["raw-input"], 2)
        code, report = self.report()
        self.assertEqual(code, 0, report["ledger"]["errors"])
        main = [flag for flag in report["flags"] if flag["path"] == "src/main.rs"
                and "KeyQ" in flag["reason"]]
        self.assertEqual([flag["category"] for flag in main], ["engine-domain"])
        self.assertIn("port item 1", main[0]["reason"])

    def test_mixed_entries_are_strict(self):
        ledger = self.init()
        broken = {
            "two or more items": {"port_items": [1], "note": ""},
            "must not repeat": {"port_items": [1, 1], "note": ""},
            "'unmapped'": {"port_items": [1, "unmapped"], "note": ""},
            "is not a porting plan item": {"port_items": [1, 99], "note": ""},
            "unknown fields port_item": {"port_item": 1, "port_items": [1, 2], "note": ""},
            "unknown fields shares": {"port_item": 1, "shares": {"1": 1}, "note": ""},
            "not in port_items": {"port_items": [1, 2], "shares": {"3": 0.5}, "note": ""},
            "above 0 and at most 1": {"port_items": [1, 2], "shares": {"1": 0}, "note": ""},
            "more than 1": {"port_items": [1, 2], "shares": {"1": 0.7, "2": 0.5},
                            "note": ""},
            "missing note": {"port_items": [1, 2]},
        }
        for message, entry in broken.items():
            with self.subTest(message=message):
                self.save(dict(ledger, files=dict(ledger["files"], **{"src/main.rs": entry})))
                code, report = self.report()
                self.assertEqual(code, 1)
                self.assertIn("is malformed", report["ledger"]["errors"][0])
                self.assertIn(message, report["ledger"]["errors"][0])


class RulesChangeTest(GameFixture, unittest.TestCase):
    def test_check_fails_when_the_rules_changed(self):
        self.init()
        with newer_rules():
            code, report = self.report()
        self.assertEqual(code, 1)
        self.assertEqual(len(report["ledger"]["errors"]), 1)
        self.assertIn("--rebaseline-rules-changed", report["ledger"]["errors"][0])

    def test_update_baseline_refuses_after_a_rules_change(self):
        ledger = self.init()
        with newer_rules():
            code, _, errors = self.audit("--update-baseline")
        self.assertEqual(code, 1)
        self.assertIn("audit rules changed", errors)
        self.assertEqual(json.loads(self.ledger.read_text(encoding="utf-8")), ledger)

    def test_rebaseline_needs_a_reason(self):
        self.init()
        for arguments in (["--rebaseline-rules-changed"],
                          ["--rebaseline-rules-changed", "--reason", "  "],
                          ["--reason", "rules changed"]):
            with self.subTest(arguments=arguments), newer_rules():
                code, _, errors = self.audit(*arguments)
                self.assertEqual(code, 2)
                self.assertIn("--reason", errors)

    def test_rebaseline_refuses_when_the_rules_are_unchanged(self):
        ledger = self.init()
        code, _, errors = self.audit("--rebaseline-rules-changed", "--reason", "More code.")
        self.assertEqual(code, 1)
        self.assertIn("only for rule changes", errors)
        self.assertEqual(json.loads(self.ledger.read_text(encoding="utf-8")), ledger)

    def test_rebaseline_refuses_unlisted_files(self):
        ledger = self.init()
        self.save(dict(ledger, files={path: entry for path, entry in ledger["files"].items()
                                      if path != "tools/run.sh"}))
        with newer_rules():
            code, _, errors = self.audit("--rebaseline-rules-changed", "--reason", "Rules.")
        self.assertEqual(code, 1)
        self.assertIn("never adds a file", errors)

    def test_rebaseline_records_the_reason_and_may_raise_counts(self):
        ledger = self.init()
        ledger["baseline"]["lines"] -= 5
        ledger["approved_growth"].append({
            "date": "2026-12-04", "files": ["src/menu.rs"], "lines": 5,
            "approved_by": "Jack Brumley", "tool_request": "docs/agent-interface.md: screens",
        })
        self.save(ledger)
        output = self.root / "rebaselined.json"
        with newer_rules():
            code, _, errors = self.audit("--rebaseline-rules-changed", "--reason",
                                         "Engine API use is counted per file.",
                                         "--output", str(output))
            self.assertEqual(code, 0, errors)
            updated = json.loads(output.read_text(encoding="utf-8"))
            self.assertEqual(updated["rules_version"], ledgers.RULES_VERSION)
            self.assertEqual(updated["approved_growth"], [])
            [record] = updated["rebaselines"]
            self.assertEqual(record["reason"], "Engine API use is counted per file.")
            self.assertEqual(record["previous_rules_version"], ledger["rules_version"])
            self.assertEqual(record["before"], ledger["baseline"])
            self.assertEqual(record["after"], updated["baseline"])
            self.assertEqual(updated["baseline"]["lines"], ledger["baseline"]["lines"] + 5)
            code, _, _ = self.audit("--ledger", str(output))
            self.assertEqual(code, 0)
        # The game's own ledger is untouched.
        self.assertEqual(json.loads(self.ledger.read_text(encoding="utf-8")), ledger)

    def test_rebaseline_history_is_validated(self):
        ledger = self.init()
        record = {"date": "2026-12-04", "rules_version": 1, "previous_rules_version": 1,
                  "reason": "x", "before": ledger["baseline"], "after": ledger["baseline"]}
        self.save(dict(ledger, rebaselines=[record]))
        code, report = self.report()
        self.assertEqual(code, 1)
        self.assertIn("newer rules version", report["ledger"]["errors"][0])


if __name__ == "__main__":
    unittest.main()
