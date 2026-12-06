"""Tests for the JSON parse owner rule, one small source per case."""

import textwrap
import unittest

import hygiene_json_parse as rules
from hygiene_source import RustSource


def found(text, path="crates/steelgum/src/demo.rs", test_file=False):
    source = RustSource(path, textwrap.dedent(text), test_file)
    return [(item.rule, item.line) for item in rules.json_parses(source)]


class JsonParseOwnerTest(unittest.TestCase):
    rule = rules.JSON_PARSE_OWNER

    def test_each_parse_call_counts_in_an_engine_crate(self):
        text = """\
            fn load(text: &str, bytes: &[u8], file: File) {
                let a: Value = serde_json::from_str(text)?;
                let b: Value = serde_json::from_slice(bytes)?;
                let c: Value = serde_json :: from_reader(file)?;
            }
            """
        self.assertEqual(found(text), [(self.rule, 2), (self.rule, 3), (self.rule, 4)])

    def test_an_import_of_a_parse_call_counts(self):
        text = "use serde_json::{Value, from_str};\n"
        self.assertEqual(found(text), [(self.rule, 1)])
        self.assertEqual(found("use serde_json::from_slice;\n"), [(self.rule, 1)])

    def test_other_serde_json_calls_do_not_count(self):
        text = """\
            fn save(value: &Value) -> String {
                let typed: Thing = serde_json::from_value(value.clone())?;
                serde_json::to_string_pretty(&typed)?
            }
            """
        self.assertEqual(found(text), [])

    def test_the_owner_and_listed_modules_are_exempt(self):
        text = "fn parse(text: &[u8]) { serde_json::from_slice::<Unique>(text); }\n"
        self.assertEqual(found(text, "crates/steelgum/src/json_text/value.rs"), [])
        self.assertEqual(found(text, "crates/steelgum/src/json_text.rs"), [])
        listed = next(iter(rules.NOT_KIND_FILES))
        self.assertEqual(found(text, listed), [])

    def test_every_listed_module_gives_a_reason(self):
        for path, reason in rules.NOT_KIND_FILES.items():
            self.assertTrue(path.startswith(rules.ENGINE_CRATES), path)
            self.assertTrue(reason.strip().endswith("."), path)

    def test_tests_apps_and_text_do_not_count(self):
        test = "#[test]\nfn reads() { serde_json::from_str::<Value>(TEXT).unwrap(); }\n"
        self.assertEqual(found(test), [])
        self.assertEqual(found("fn a() { serde_json::from_str(t); }\n", test_file=True), [])
        app = "fn a() { serde_json::from_str::<Value>(t); }\n"
        self.assertEqual(found(app, "apps/steelgum-gpui/src/settings.rs"), [])
        text = '// serde_json::from_str is forbidden\nfn a() { let s = "serde_json::from_str"; }\n'
        self.assertEqual(found(text), [])


if __name__ == "__main__":
    unittest.main()
