"""Rules over comments in every source language: task markers and lint
suppressions outside Rust attributes.
"""

import re

from hygiene_source import Finding, hash_comments, python_comments, slash_comments


TODO_COMMENT = "todo-comment"
LINT_BYPASS = "lint-bypass-reason"

TASK_MARKER = re.compile(r"\b(TODO|FIXME|XXX|HACK)\b")
PYTHON_BYPASS = re.compile(r"#\s*(?:noqa\b|type:\s*ignore\b|pylint:\s*disable\b)")
SCRIPT_BYPASS = re.compile(r"eslint-disable|@ts-(?:ignore|expect-error|nocheck)")


def comments_for(path, text, rust_comments=None):
    """(line, comment) pairs for a source file, by its extension."""
    if path.endswith(".rs"):
        return sorted(rust_comments.items()) if rust_comments is not None else []
    if path.endswith(".py"):
        return python_comments(text)
    if path.endswith((".sh", ".ps1")):
        return hash_comments(text)
    if path.endswith(".mjs"):
        return slash_comments(text)
    return []


def task_markers(path, comments):
    """Task markers belong in the plan documents, not in code comments."""
    for line, comment in comments:
        if match := TASK_MARKER.search(comment):
            yield Finding(TODO_COMMENT, path, line,
                          f"{match.group(1)} comment; do the work now, or record it in "
                          "docs/engine-porting.md or Tool requests and remove the comment.")


def script_bypasses(path, comments):
    """Python and JavaScript lint suppressions; Rust ones live in hygiene_rust."""
    pattern = PYTHON_BYPASS if path.endswith(".py") else SCRIPT_BYPASS
    if not path.endswith((".py", ".mjs")):
        return
    for line, comment in comments:
        if match := pattern.search(comment):
            yield Finding(LINT_BYPASS, path, line,
                          f"\"{match.group(0).strip()}\" suppresses a checker; "
                          "change the code so the check passes.")
