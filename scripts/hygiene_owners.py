"""Rules that keep a concern with its single owner (docs/ownership.md).

Each check takes a `RustSource` and returns `Finding`s for non-test code.
"""

import re

from hygiene_source import Finding, RustSource, line_of


STAGED_WRITE = "staged-file-write"
NAME_RULE = "name-character-rule"

# `file_edit` owns staging a file and publishing it into place.
STAGED_WRITE_OWNER = "crates/steelgum/src/file_edit.rs"
PERSIST_CALL = re.compile(r"\.persist(?:_noclobber)?\s*\(")

# `identity` owns the character rules for labels and generated file stems.
NAME_RULE_OWNER = "crates/steelgum/src/identity.rs"
LOWERCASE_TEST = re.compile(r"\bis_ascii_lowercase\s*\(\s*\)")
DIGIT_TEST = re.compile(r"\bis_ascii_digit\s*\(\s*\)")
# How far after a lowercase test a digit test still belongs to the same rule.
RULE_WINDOW = 200


def _non_test(source, offsets, rule, message):
    for offset in offsets:
        line = line_of(source.code, offset)
        if not source.is_test(line):
            yield Finding(rule, source.path, line, message)


def staged_writes(source: RustSource):
    """A temporary file published with `persist` outside `file_edit`."""
    if source.path == STAGED_WRITE_OWNER:
        return
    yield from _non_test(
        source, (match.start() for match in PERSIST_CALL.finditer(source.code)),
        STAGED_WRITE,
        "a temporary file is published with persist; write authored files through "
        "steelgum::file_edit and per-user state through file_edit::replace_local_state "
        "or file_edit::create_local_state.")


def name_character_rules(source: RustSource):
    """A lowercase-letters-and-digits character check outside `identity`."""
    if source.path == NAME_RULE_OWNER:
        return
    hits = []
    for match in LOWERCASE_TEST.finditer(source.code):
        # The same expression: up to the end of its statement or block opener.
        window = re.split(r"[;{}]", source.code[match.end():match.end() + RULE_WINDOW], 1)[0]
        if DIGIT_TEST.search(window):
            hits.append(match.start())
    yield from _non_test(
        source, hits, NAME_RULE,
        "a lowercase letter and digit character rule; use identity::valid_label or "
        "identity::valid_file_stem.")
