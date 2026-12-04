"""Tests for the game audit ledger: migration, mixed files and rule changes."""

import json
from pathlib import Path
import sys
import unittest
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))

import game_audit_ledger as ledgers  # noqa: E402
from test_game_audit import GameFixture  # noqa: E402


def newer_rules():
    """Pretend the audit rules moved on, as they do when a rule changes."""
    return mock.patch.object(ledgers, "RULES_VERSION", ledgers.RULES_VERSION + 1)


class LedgerVersionTest(GameFixture, unittest.TestCase):
    def version_1(self):
        ledger = self.init()
        del ledger["rules_version"], ledger["rebaselines"]
        ledger["baseline"]["flags"].pop("style", None)
        ledger["version"] = 1
        self.save(ledger)
        return ledger

    def test_version_1_ledger_migrates_in_memory(self):
        original = self.version_1()
        items = ledgers.porting_items(self.plan)
        migrated = ledgers.load(self.ledger, items)
        self.assertEqual(migrated["version"], ledgers.LEDGER_VERSION)
        self.assertEqual(migrated["rules_version"], 1)
        self.assertEqual(migrated["rebaselines"], [])
        self.assertEqual(migrated["files"], original["files"])
        self.assertEqual(set(migrated["baseline"]["flags"]),
                         set(ledgers.CATEGORIES))
        self.audit()
        self.assertEqual(json.loads(self.ledger.read_text(encoding="utf-8")), original)

    def test_unknown_versions_fail(self):
        ledger = self.init()
        for version in (0, 3, "2"):
            with self.subTest(version=version):
                self.save(dict(ledger, version=version))
                code, report = self.report()
                self.assertEqual(code, 1)
                self.assertIn("Ledger version must be 1 or 2", report["ledger"]["errors"][0])

    def test_init_records_the_rules_version(self):
        ledger = self.init()
        self.assertEqual(ledger["version"], 2)
        self.assertEqual(ledger["rules_version"], ledgers.RULES_VERSION)
        self.assertEqual(ledger["rebaselines"], [])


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
