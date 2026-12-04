"""Tests for the hygiene source reader: Rust stripping and test-code marking."""

import textwrap
import unittest

from hygiene_source import (Finding, RustSource, hash_comments, is_test_path,
                            python_comments, slash_comments, strip_rust)


def rust(text, path="crates/demo/src/lib.rs"):
    return RustSource(path, textwrap.dedent(text))


class StripRustTest(unittest.TestCase):
    def test_blanks_strings_and_comments_and_keeps_layout(self):
        text = 'let a = "x.unwrap()"; // .unwrap() here\nlet b = r#"legacy"#;\n'
        code, comments = strip_rust(text)
        self.assertEqual(len(code), len(text))
        self.assertNotIn("unwrap", code)
        self.assertNotIn("legacy", code)
        self.assertEqual(comments, {1: " .unwrap() here"})

    def test_nested_block_comments_and_escapes(self):
        code, comments = strip_rust('/* a /* b */ c */ let s = "q\\"x"; let c = \'\\\'\';\n')
        self.assertNotIn("x", code.replace("let", ""))
        self.assertIn("c ", comments[1])
        self.assertIn("let c = '  '", code)

    def test_lifetimes_stay_code(self):
        code, _ = strip_rust("fn f<'a>(x: &'a str) -> &'a str { x }\n")
        self.assertIn("&'a str", code)


class TestMarkingTest(unittest.TestCase):
    def test_cfg_test_module_lines_are_test_code(self):
        source = rust("""\
            fn real() {}

            #[cfg(test)]
            mod tests {
                fn helper() {}
            }
            fn after() {}
            """)
        self.assertFalse(source.is_test(1))
        self.assertTrue(source.is_test(5))
        self.assertFalse(source.is_test(7))

    def test_cfg_all_with_test_marks_test_code(self):
        source = rust("""\
            #[cfg(all(test, target_os = "linux"))]
            mod tests {
                fn helper() {}
            }
            #[cfg(all(not(test), unix))]
            fn real() {}
            """)
        self.assertTrue(source.is_test(3))
        self.assertFalse(source.is_test(6))

    def test_cfg_test_use_ends_at_semicolon(self):
        source = rust("#[cfg(test)]\nuse a::b;\nfn real() {}\n")
        self.assertTrue(source.is_test(2))
        self.assertFalse(source.is_test(3))

    def test_declared_test_module_files(self):
        source = rust('#[cfg(test)]\n#[path = "x_tests.rs"]\nmod tests;\n#[cfg(test)]\nmod fixture;\n',
                      path="crates/demo/src/scene.rs")
        self.assertEqual(list(source.test_module_files()), [
            "crates/demo/src/x_tests.rs",
            "crates/demo/src/scene/fixture.rs",
            "crates/demo/src/scene/fixture/mod.rs",
        ])

    def test_test_paths_by_name(self):
        self.assertTrue(is_test_path("crates/a/src/b/tests.rs"))
        self.assertTrue(is_test_path("crates/a/src/b_tests.rs"))
        self.assertTrue(is_test_path("crates/a/tests/flow.rs"))
        self.assertFalse(is_test_path("crates/a/src/attests.rs"))


class CommentReadersTest(unittest.TestCase):
    def test_python_comments_skip_strings(self):
        self.assertEqual(python_comments('x = "# not"  # yes\n'), [(1, "# yes")])

    def test_hash_and_slash_comments(self):
        self.assertEqual(hash_comments("#!/bin/sh\necho a # note\n"), [(2, "# note")])
        self.assertEqual(slash_comments("const a = 'http://x'; // note\n"), [(1, "// note")])

    def test_finding_text_names_rule_place_and_message(self):
        self.assertEqual(str(Finding("rule-id", "a.rs", 3, "Fix it.")), "rule-id: a.rs:3: Fix it.")
        self.assertEqual(str(Finding("rule-id", "a.rs", 0, "Fix it.")), "rule-id: a.rs: Fix it.")


if __name__ == "__main__":
    unittest.main()
