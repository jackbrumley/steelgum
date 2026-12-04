"""Tests for the hygiene ledger: validation, exact counts and raises."""

import json
import unittest

import hygiene_ledger as ledgers
from hygiene_source import Finding


RULE = "unwrap-ledger"


def ledger_text(files, rule=RULE):
    return json.dumps({"version": 1, "rules": {rule: files}})


def entry(count, reason="Reviewed."):
    return {"count": count, "reason": reason}


def findings(path, count):
    return [Finding(RULE, path, line, ".unwrap() panics.") for line in range(1, count + 1)]


class ParseTest(unittest.TestCase):
    def test_valid_ledger(self):
        parsed = ledgers.parse_ledger(ledger_text({"a.rs": entry(2)}), (RULE, "silent-fallback"))
        self.assertEqual(parsed, {RULE: {"a.rs": entry(2)}, "silent-fallback": {}})

    def test_rejects_malformed_entries(self):
        for bad in ({"a.rs": entry(0)}, {"a.rs": entry(1, " ")}, {"a.rs": {"count": 1}},
                    {"a.rs": {**entry(1), "extra": 1}}):
            with self.subTest(bad=bad), self.assertRaises(ledgers.LedgerError):
                ledgers.parse_ledger(ledger_text(bad), (RULE,))

    def test_rejects_unknown_rules_and_versions(self):
        with self.assertRaises(ledgers.LedgerError):
            ledgers.parse_ledger(ledger_text({}, rule="made-up"), (RULE,))
        with self.assertRaises(ledgers.LedgerError):
            ledgers.parse_ledger(json.dumps({"version": 9, "rules": {}}), (RULE,))

    def test_committed_ledger_drops_rules_that_left_the_ledger(self):
        text = json.dumps({"version": 1, "rules": {RULE: {"a.rs": entry(1)},
                                                    "retired": {"b.rs": entry(2)}}})
        self.assertEqual(ledgers.parse_committed_ledger(text, (RULE,)),
                         {RULE: {"a.rs": entry(1)}})
        with self.assertRaises(ledgers.LedgerError):
            ledgers.parse_committed_ledger(json.dumps({"version": 9, "rules": {}}), (RULE,))


class CompareTest(unittest.TestCase):
    def test_exact_counts_pass(self):
        check = ledgers.compare({RULE: {"a.rs": entry(2)}}, findings("a.rs", 2))
        self.assertEqual(check.errors, [])

    def test_rise_fails_and_lists_each_finding(self):
        check = ledgers.compare({RULE: {"a.rs": entry(1)}}, findings("a.rs", 2))
        self.assertEqual([item.line for item in check.errors], [1, 2, 0])
        self.assertIn("ledger allows 1", check.errors[-1].message)

    def test_unrecorded_file_fails(self):
        check = ledgers.compare({RULE: {}}, findings("b.rs", 1))
        self.assertEqual(len(check.errors), 2)

    def test_fall_fails_until_the_ledger_is_lowered(self):
        ledger = {RULE: {"a.rs": entry(3), "gone.rs": entry(1)}}
        check = ledgers.compare(ledger, findings("a.rs", 1))
        self.assertEqual({item.rule for item in check.errors}, {ledgers.LEDGER_RULE})
        self.assertEqual(check.lowered, {RULE: {"a.rs": 1, "gone.rs": 0}})
        lowered = ledgers.lowered_ledger(ledger, check.lowered)
        self.assertEqual(lowered, {RULE: {"a.rs": entry(1)}})
        self.assertEqual(ledgers.compare(lowered, findings("a.rs", 1)).errors, [])

    def test_raise_needs_a_new_reason(self):
        committed = {RULE: {"a.rs": entry(1, "Old reason.")}}
        same = ledgers.compare({RULE: {"a.rs": entry(2, "Old reason.")}},
                               findings("a.rs", 2), committed)
        self.assertEqual([item.rule for item in same.errors], [ledgers.LEDGER_RULE])
        new = ledgers.compare({RULE: {"a.rs": entry(2, "Startup must stop here.")}},
                              findings("a.rs", 2), committed)
        self.assertEqual(new.errors, [])

    def test_render_drops_empty_rules_and_sorts(self):
        text = ledgers.render_ledger({RULE: {"b.rs": entry(1), "a.rs": entry(1)},
                                      "silent-fallback": {}})
        data = json.loads(text)
        self.assertEqual(list(data["rules"]), [RULE])
        self.assertEqual(list(data["rules"][RULE]), ["a.rs", "b.rs"])
        self.assertTrue(text.endswith("\n"))


if __name__ == "__main__":
    unittest.main()
