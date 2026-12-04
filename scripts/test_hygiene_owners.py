"""Tests for the single-owner hygiene rules, one small source per case."""

import textwrap
import unittest

import hygiene_owners as rules
from hygiene_source import RustSource


def found(check, text, path="crates/demo/src/lib.rs"):
    return [(item.rule, item.line) for item in check(RustSource(path, textwrap.dedent(text)))]


class StagedWriteTest(unittest.TestCase):
    rule = rules.STAGED_WRITE

    def test_persist_outside_file_edit_counts(self):
        text = """\
            fn save(file: NamedTempFile, path: &Path) {
                file.persist(path)?;
                other.persist_noclobber(path)?;
            }
            """
        self.assertEqual(found(rules.staged_writes, text), [(self.rule, 2), (self.rule, 3)])

    def test_file_edit_and_tests_are_exempt(self):
        text = "fn save(file: NamedTempFile) { file.persist(path)?; }\n"
        self.assertEqual(found(rules.staged_writes, text, rules.STAGED_WRITE_OWNER), [])
        test = "#[test]\nfn saves() { file.persist(path).unwrap(); }\n"
        self.assertEqual(found(rules.staged_writes, test), [])

    def test_temporary_folders_and_strings_do_not_count(self):
        text = 'fn a() { let folder = tempfile::tempdir()?; let s = ".persist("; }\n'
        self.assertEqual(found(rules.staged_writes, text), [])


class NameRuleTest(unittest.TestCase):
    rule = rules.NAME_RULE

    def test_lowercase_and_digit_rule_counts(self):
        text = """\
            fn valid(name: &str) -> bool {
                name.bytes()
                    .all(|byte| byte.is_ascii_lowercase()
                        || byte.is_ascii_digit()
                        || byte == b'-')
            }
            """
        self.assertEqual(found(rules.name_character_rules, text), [(self.rule, 3)])

    def test_lowercase_alone_and_the_owner_pass(self):
        text = "fn a(w: &str) -> bool { w.chars().all(|c| c.is_ascii_lowercase()) }\n"
        self.assertEqual(found(rules.name_character_rules, text), [])
        rule = "fn b(x: u8) -> bool { x.is_ascii_lowercase() || x.is_ascii_digit() }\n"
        self.assertEqual(found(rules.name_character_rules, rule, rules.NAME_RULE_OWNER), [])

    def test_separate_statements_do_not_combine(self):
        text = """\
            fn a(x: u8) -> bool {
                let lower = x.is_ascii_lowercase();
                let digit = x.is_ascii_digit();
                lower && digit
            }
            """
        self.assertEqual(found(rules.name_character_rules, text), [])


if __name__ == "__main__":
    unittest.main()
