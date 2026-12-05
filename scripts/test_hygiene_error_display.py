"""Tests for error-shown-without-chain, one small source per case."""

import textwrap
import unittest

import hygiene_error_display as rules
from hygiene_source import RustSource


RULE = rules.ERROR_SHOWN_WITHOUT_CHAIN


def lines(text, path="crates/demo/src/lib.rs"):
    source = RustSource(path, textwrap.dedent(text))
    return [(item.rule, item.line) for item in rules.errors_shown_without_chain(source)]


class ShownErrorTest(unittest.TestCase):
    def test_inline_display_in_each_shown_form_counts(self):
        text = """\
            fn show(error: io::Error) {
                steelgum_platform::log::error(format_args!("could not save: {error}"));
                self.status = Some(format!("{err}"));
                println!("{e}");
                anyhow::bail!("could not read: {error}");
                writeln!(out, "{error}")?;
                anyhow::ensure!(ok, "failed: {error}");
            }
            """
        self.assertEqual(lines(text), [(RULE, line) for line in range(2, 8)])

    def test_positional_and_named_arguments_count(self):
        text = """\
            fn show(error: io::Error) {
                format!("{} at {}: {}", path.display(), line, error);
                format!("{1}: {0}", &error, path);
                format!("{cause}", cause = err);
            }
            """
        self.assertEqual(lines(text), [(RULE, 2), (RULE, 3), (RULE, 4)])

    def test_to_string_on_an_error_name_counts(self):
        text = """\
            fn show() {
                let text = error.to_string();
                result.map_err(|e| e.to_string())?;
                result.map_err(ToString::to_string)?;
            }
            """
        self.assertEqual(lines(text), [(RULE, 2), (RULE, 3), (RULE, 4)])

    def test_error_chain_text_and_other_forms_pass(self):
        text = """\
            fn show(error: io::Error, message: String) {
                format!("could not save: {}", ErrorChain(&error));
                format!("could not save: {message}");
                format!("{error:#}");
                format!("{error:?}");
                format!("{{error}}");
                format!("{errors}");
                let text = ErrorChain(&error).to_string();
                let name = self.error.to_string();
                anyhow::anyhow!(error);
            }
            """
        self.assertEqual(lines(text), [])

    def test_raw_format_strings_count(self):
        text = 'fn show() { format!(r#"failed "{error}""#); }\n'
        self.assertEqual(lines(text), [(RULE, 1)])

    def test_tests_and_the_owner_are_exempt(self):
        test = '#[test]\nfn shows() { assert!(ok, "{error}"); panic!("{error}"); }\n'
        self.assertEqual(lines(test), [])
        owner = 'fn fmt() { write!(formatter, ": {error}")?; }\n'
        self.assertEqual(lines(owner, rules.ERROR_CHAIN_OWNER), [])

    def test_displayed_errors_counts_each_placeholder(self):
        self.assertEqual(rules.displayed_errors("{error} and {error}", []), 2)
        self.assertEqual(rules.displayed_errors("{} {}", ["path", "*e"]), 1)
        self.assertEqual(rules.displayed_errors("{0:>8}", ["err"]), 1)


if __name__ == "__main__":
    unittest.main()
