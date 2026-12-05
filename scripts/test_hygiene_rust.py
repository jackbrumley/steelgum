"""Tests for the Rust hygiene rules, one small source per case."""

import textwrap
import unittest

import hygiene_rust as rules
from hygiene_source import RustSource


def found(check, text, path="crates/demo/src/lib.rs"):
    return [(item.rule, item.line) for item in check(RustSource(path, textwrap.dedent(text)))]


class LintBypassTest(unittest.TestCase):
    def test_allow_and_expect_need_a_reason(self):
        text = """\
            #[allow(dead_code)]
            fn a() {}
            #[expect(clippy::too_many_lines, reason = "one table")]
            fn b() {}
            #![allow(
                unused,
            )]
            #[cfg_attr(test, allow(unused))]
            """
        self.assertEqual(found(rules.lint_bypasses, text),
                         [(rules.LINT_BYPASS, 1), (rules.LINT_BYPASS, 5), (rules.LINT_BYPASS, 8)])

    def test_reason_on_a_later_line_counts(self):
        text = '#[allow(\n    unsafe_code,\n    reason = "FFI handle"\n)]\n'
        self.assertEqual(found(rules.lint_bypasses, text), [])

    def test_rustfmt_skip_is_forbidden(self):
        self.assertEqual(found(rules.lint_bypasses, "#[rustfmt::skip]\nfn a() {}\n// rustfmt::skip\n"),
                         [(rules.LINT_BYPASS, 1), (rules.LINT_BYPASS, 3)])

    def test_patterns_in_strings_do_not_count(self):
        self.assertEqual(found(rules.lint_bypasses, 'const A: &str = "#[allow(x)]";\n'), [])


class BackwardCompatibilityTest(unittest.TestCase):
    rule = rules.BACKWARD_COMPATIBILITY

    def test_alias_hidden_and_deprecated_reexports(self):
        text = """\
            pub use crate::scene::Scene as World;
            pub use io::Write as _;
            #[doc(hidden)]
            pub use crate::old::Thing;
            #[deprecated]
            pub fn load() {}
            pub use child::{Item, Other};
            use std::fmt::Write as FmtWrite;
            """
        self.assertEqual(found(rules.backward_compatibility, text),
                         [(self.rule, 1), (self.rule, 3), (self.rule, 5)])

    def test_restricted_visibility_aliases(self):
        text = """\
            pub(crate) use steelgum::state::directory as state_directory;
            pub(super) use runner::{tail, capture as capture_frame};
            pub(in crate::editor) use scenes::discover as discover_scenes;
            pub(crate) use io::Write as _;
            pub(crate) use runner::tail;
            """
        findings = rules.backward_compatibility(RustSource("a.rs", textwrap.dedent(text)))
        self.assertEqual([item.line for item in findings], [1, 2, 3])
        self.assertIn("pub(crate) use ... as state_directory", findings[0].message)

    def test_identifier_words_and_comments(self):
        text = """\
            let legacy_route = 1;
            const COMPAT_MODE: bool = true;
            struct LoaderShim;
            fn load_old() {}
            let old_head = 2;
            mod compatibility;
            // Kept for backwards compatibility with 0.1 projects.
            // The texture shimmers without mips.
            let s = "deprecated";
            """
        self.assertEqual(found(rules.backward_compatibility, text),
                         [(self.rule, 1), (self.rule, 2), (self.rule, 3), (self.rule, 4),
                          (self.rule, 7)])

    def test_migrations_and_tests_are_exempt(self):
        text = """\
            impl EngineKind for Door {
                fn migrations() -> Vec<Migration> {
                    let legacy = 1;
                    vec![]
                }
            }
            #[cfg(test)]
            mod tests {
                fn reads_legacy_files() {}
            }
            """
        self.assertEqual(found(rules.backward_compatibility, text), [])
        self.assertEqual(found(rules.backward_compatibility, "let legacy = 1;\n",
                               path="crates/demo/src/migration_v2.rs"), [])

    def test_one_finding_per_line(self):
        self.assertEqual(found(rules.backward_compatibility, "let legacy_a = legacy_b; // legacy\n"),
                         [(self.rule, 1)])


class SilentFallbackTest(unittest.TestCase):
    rule = rules.SILENT_FALLBACK

    def test_each_fallback_shape(self):
        text = """\
            let a = value.unwrap_or_default();
            sender.send(x).ok();
            let _ = fs::remove_file(&path);
            let _ = writeln!(out, "x");
            let n = text.parse::<u32>().unwrap_or(0);
            let s = fs::read_to_string(p).unwrap_or(String::new());
            let t = fs::read_to_string(p)
                .unwrap_or_else(|_| String::new())
                .trim()
                .parse::<u8>()
                .unwrap_or(1);
            """
        self.assertEqual(found(rules.silent_fallbacks, text),
                         [(self.rule, n) for n in (1, 2, 3, 4, 5, 6, 11)])

    def test_accepted_shapes(self):
        text = """\
            let found = map.get(key).ok();
            let _ = entity.update(cx, |view, cx| { fs::write(a, b) });
            let _ = (focus, window);
            let width = settings.width.unwrap_or(1.0);
            let x = list.first().map(parse).unwrap_or(3);
            let start = match initial {
                Some(value) => Node::from_value(value),
                None => version.unwrap_or(Node::empty()),
            };
            let width = match read_json(path) {
                Ok(width) => width.filter(|w| *w > 0.).unwrap_or(default),
            };
            let item = from_slice(&bytes, path.parent().unwrap_or(here));
            """
        self.assertEqual(found(rules.silent_fallbacks, text), [])

    def test_writes_into_a_string_are_accepted(self):
        text = """\
            fn render(output: &mut String) {
                let _ = writeln!(output, "a");
            }
            fn build() -> String {
                let mut text = String::new();
                let _ = write!(text, "b");
                let mut sized = String::with_capacity(8);
                let _ = writeln!(&mut sized, "c");
                let mut report = format!("d");
                let mut copy = report;
                let _ = writeln!(copy, "e");
                let mut typed: String = make();
                let _ = writeln!(typed, "f");
                text
            }
            fn copy_request(&self) {
                let request = self.draft.build();
                run(|| {
                    let mut request = request;
                    let _ = writeln!(request, "g");
                });
            }
            """
        self.assertEqual(found(rules.silent_fallbacks, text), [])

    def test_writes_to_other_targets_are_flagged(self):
        text = """\
            fn save(file: &mut File, path: &Path) {
                let _ = writeln!(file, "a");
                let mut out = open(path);
                let _ = write!(out, "b");
                let _ = writeln!(self.buffer, "c");
            }
            fn shadowed() {
                let text = String::new();
                let _ = writeln!(other, "d");
            }
            fn later(text: &str) {
                let _ = writeln!(text, "e");
            }
            """
        self.assertEqual(found(rules.silent_fallbacks, text),
                         [(self.rule, n) for n in (2, 4, 5, 9, 12)])

    def test_test_code_is_exempt(self):
        text = "#[test]\nfn t() { let a = v.unwrap_or_default(); }\n"
        self.assertEqual(found(rules.silent_fallbacks, text), [])


class UnwrapTest(unittest.TestCase):
    def test_counts_unwrap_and_expect_outside_tests(self):
        text = """\
            let a = b.unwrap();
            let c = d.expect("present");
            let e = f.unwrap_or(1);
            let g = h.unwrap_err();
            #[cfg(test)]
            mod tests { fn t() { x.unwrap(); } }
            """
        self.assertEqual(found(rules.unwraps, text), [(rules.UNWRAP, 1), (rules.UNWRAP, 2)])

    def test_test_files_are_exempt(self):
        source = RustSource("crates/a/src/b_tests.rs", "x.unwrap();\n", test_file=True)
        self.assertEqual(list(rules.unwraps(source)), [])


class UserFolderOwnerTest(unittest.TestCase):
    rule = rules.USER_FOLDER_OWNER

    def test_folder_variables_and_dirs_calls_are_forbidden(self):
        text = """\
            let a = env::var_os("XDG_CONFIG_HOME");
            let b = std::env::var("HOME");
            let c = env::var_os("LOCALAPPDATA");
            let d = dirs::config_dir();
            let e = std::env::home_dir();
            #[cfg(test)]
            mod tests { fn t() { env::var_os("USERPROFILE"); } }
            let f = env::var_os("STEELGUM_STATE_DIR");
            let g = env!("APPDATA");
            let h = env::var_os("XDG_RUNTIME_DIR");
            """
        self.assertEqual(found(rules.user_folder_owner, text),
                         [(self.rule, n) for n in (1, 2, 3, 7, 8, 9, 10, 4, 5)])

    def test_comments_longer_strings_and_other_names_pass(self):
        text = """\
            // Reads "HOME" through the owner.
            let a = "HOME and away";
            let b = env::var_os("PATH");
            let c = "say \\"HOME\\"";
            let d = my_dirs::folder();
            let e = env::var_os("XDG_SESSION_TYPE");
            let f = env::var_os("XDG_CURRENT_DESKTOP");
            """
        self.assertEqual(found(rules.user_folder_owner, text), [])

    def test_the_owner_may_read_them(self):
        text = 'let a = env::var_os("HOME");\n'
        self.assertEqual(found(rules.user_folder_owner, text, rules.USER_FOLDER_CRATE), [])


class TestExecutableWriteTest(unittest.TestCase):
    rule = rules.TEST_EXECUTABLE_WRITE

    def test_execute_bits_in_test_code_are_forbidden(self):
        text = """\
            #[cfg(test)]
            mod tests {
                fn a(path: &Path) {
                    fs::set_permissions(path, Permissions::from_mode(0o755)).unwrap();
                    permissions.set_mode(0o7_00);
                    OpenOptions::new().mode(0o711).open(path);
                    DirBuilder::new().mode(0o100);
                    Permissions::from_mode(493u32);
                    Permissions::from_mode(0x1ed);
                    Command::new("chmod").arg("+x").arg(path);
                    Command::new("/bin/chmod");
                    Permissions::from_mode(mode);
                }
            }
            """
        self.assertEqual(found(rules.test_executable_writes, text),
                         [(self.rule, n) for n in (4, 5, 6, 7, 8, 9, 12, 10, 11)])

    def test_test_files_count_as_test_code(self):
        source = RustSource("crates/demo/src/tests.rs",
                            "fn a() { Permissions::from_mode(0o700); }\n", test_file=True)
        self.assertEqual([(item.rule, item.line) for item in rules.test_executable_writes(source)],
                         [(self.rule, 1)])

    def test_modes_without_execute_bits_and_reads_pass(self):
        text = """\
            #[test]
            fn a() {
                Permissions::from_mode(0o644);
                OpenOptions::new().mode(0o600);
                let mode = metadata.permissions().mode();
                assert_eq!(mode & 0o777, 0o755);
                // Command::new("chmod") in a comment.
                let text = "Permissions::from_mode(0o755)";
                Command::new("/bin/sh").args(["-c", "chmod 755 \\"$1\\""]);
            }
            """
        self.assertEqual(found(rules.test_executable_writes, text), [])

    def test_code_outside_tests_is_not_checked(self):
        text = "fn private() { builder.permissions(Permissions::from_mode(0o700)); }\n"
        self.assertEqual(found(rules.test_executable_writes, text), [])


if __name__ == "__main__":
    unittest.main()
