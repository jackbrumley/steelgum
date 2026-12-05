"""Tests for the diagnostic-output rule."""

import textwrap
import unittest

import hygiene_output as output
from hygiene_source import RustSource


RULE = output.DIAGNOSTIC_OUTPUT


def found(text, path="crates/demo/src/lib.rs"):
    source = RustSource(path, textwrap.dedent(text))
    return [(item.rule, item.line) for item in output.diagnostic_output(source)]


class DiagnosticOutputTest(unittest.TestCase):
    def test_print_and_logging_macros_outside_the_owner(self):
        text = """\
            fn a() {
                eprintln!("could not {}", x);
                eprint!("partial");
                println!("result");
                print!("help");
                warn!("bevy warning");
                bevy::log::error!("qualified");
                info! { "braces" };
            }
            """
        self.assertEqual(found(text), [(RULE, line) for line in range(2, 9)])

    def test_owner_calls_strings_and_comments_pass(self):
        text = """\
            fn a() {
                steelgum_platform::log::warn(format_args!("could not {}", x));
                steelgum_platform::log::error("eprintln!(\\"no\\")");
                // println!("commented out")
                let message = format!("{}", "error!(x)");
            }
            """
        self.assertEqual(found(text), [])

    def test_test_code_is_exempt(self):
        text = """\
            #[cfg(test)]
            mod tests {
                #[test]
                fn shows_a_summary() {
                    eprintln!("summary");
                }
            }
            """
        self.assertEqual(found(text), [])

    def test_listed_modules_may_use_only_their_macros(self):
        path = "crates/steelgum-bevy/src/runner/capture.rs"
        self.assertEqual(found('fn a() { println!("{}", path); }\n', path), [])
        self.assertEqual(found('fn a() { println!("x"); eprintln!("y"); }\n', path),
                         [(RULE, 1)])

    def test_an_unused_permission_is_a_finding(self):
        path = "crates/steelgum-bevy/src/runner/capture.rs"
        self.assertEqual(found("fn a() {}\n", path), [(RULE, 0)])

    def test_listed_files_must_exist(self):
        gone = "apps/door-game-bevy/src/game.rs"
        paths = [path for path in output.OUTPUT_MODULES if path != gone]
        stale = list(output.stale_output_modules(paths))
        self.assertEqual(len(stale), 1)
        self.assertIn(gone, stale[0].message)
        self.assertEqual(list(output.stale_output_modules(list(output.OUTPUT_MODULES))), [])


if __name__ == "__main__":
    unittest.main()
