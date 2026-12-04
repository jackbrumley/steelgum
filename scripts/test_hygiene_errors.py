"""Tests for the error-type hygiene rule, one small source per case."""

import textwrap
import unittest

import hygiene_errors as rules
from hygiene_source import RustSource


def found(text):
    source = RustSource("crates/demo/src/lib.rs", textwrap.dedent(text))
    return [item.line for item in rules.repeated_sources(source)]


class RepeatedSourceTest(unittest.TestCase):
    def test_each_way_a_field_becomes_the_source(self):
        text = """\
            #[derive(Debug, thiserror::Error)]
            pub enum LoadError {
                #[error("could not read {path}: {source}")]
                Read { path: PathBuf, source: io::Error },
                #[error("could not parse scene JSON: {0}")]
                Json(#[from] serde_json::Error),
                #[error("exit {exit:?} points to {destination}: {cause}")]
                Destination {
                    exit: String,
                    destination: PathBuf,
                    #[source]
                    cause: Box<LinkError>,
                },
                #[error("could not check releases: {0:#}")]
                Request(#[source] Box<ureq::Error>),
            }
            """
        self.assertEqual(found(text), [3, 5, 7, 14])

    def test_a_struct_error(self):
        text = """\
            #[derive(Debug, Error)]
            #[error("{context}: {source}")]
            pub struct IoError {
                context: String,
                #[source]
                source: io::Error,
            }
            """
        self.assertEqual(found(text), [2])

    def test_format_arguments_that_read_the_source(self):
        text = """\
            enum E {
                #[error("could not open {}: {}", .path.display(), .source)]
                Open { path: PathBuf, source: io::Error },
                #[error("failed: {reason}", reason = .0)]
                Failed(#[from] io::Error),
                #[error("{}", .0)]
                Plain(String),
            }
            """
        self.assertEqual(found(text), [2, 4])

    def test_messages_that_describe_their_own_level_pass(self):
        text = """\
            enum E {
                #[error("could not read {path}")]
                Read { path: PathBuf, source: io::Error },
                #[error(transparent)]
                Project(#[from] ProjectError),
                #[error("{0} changed since it was read")]
                Stale(PathBuf),
                #[error("player bindings for {action:?} were ignored: {error}")]
                Rejected { action: String, error: InputMapError },
                #[error("{path} failed with {{source}} braces")]
                Escaped { path: PathBuf, source: io::Error },
                #[error("{0} could not be read")]
                Pair(String, #[source] io::Error),
                #[error("unit variant")]
                Unit,
            }
            """
        self.assertEqual(found(text), [])

    def test_a_named_argument_can_shadow_the_source_name(self):
        text = """\
            enum E {
                #[error("{source}", source = .path.display())]
                Read { path: PathBuf, source: io::Error },
            }
            """
        self.assertEqual(found(text), [])

    def test_strings_and_comments_do_not_count(self):
        text = """\
            // #[error("could not read {path}: {source}")]
            const A: &str = "#[error(\\"{source}\\")] Read { source: io::Error }";
            """
        self.assertEqual(found(text), [])


if __name__ == "__main__":
    unittest.main()
