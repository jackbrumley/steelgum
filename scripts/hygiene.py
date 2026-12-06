"""Check the repository's mechanical rules. docs/hygiene.md lists each rule.

    python3 scripts/hygiene.py                   check every rule
    python3 scripts/hygiene.py --update-ledger   lower stale ledger counts
"""

import argparse
import subprocess
import sys

import hygiene_comments
import hygiene_error_display
import hygiene_errors
import hygiene_json_parse
import hygiene_ledger
import hygiene_output
import hygiene_owners
import hygiene_registry
import hygiene_repo
import hygiene_rust
import hygiene_schemas
from hygiene_source import ROOT, read_rust_sources, tracked_sources


# Rules whose findings are counted against scripts/hygiene_ledger.json.
LEDGERED_RULES = (
    hygiene_rust.BACKWARD_COMPATIBILITY,
    hygiene_rust.SILENT_FALLBACK,
    hygiene_rust.UNWRAP,
    hygiene_error_display.ERROR_SHOWN_WITHOUT_CHAIN,
    hygiene_json_parse.JSON_PARSE_OWNER,
    hygiene_registry.SPLIT_OWNERSHIP,
)
RUST_RULES = (
    hygiene_rust.lint_bypasses,
    hygiene_rust.backward_compatibility,
    hygiene_rust.silent_fallbacks,
    hygiene_rust.unwraps,
    hygiene_rust.user_folder_owner,
    hygiene_rust.test_executable_writes,
    hygiene_output.diagnostic_output,
    hygiene_errors.repeated_sources,
    hygiene_error_display.errors_shown_without_chain,
    hygiene_owners.staged_writes,
    hygiene_owners.name_character_rules,
    hygiene_json_parse.json_parses,
)


def collect(root=ROOT):
    """Every finding in the repository, warnings included."""
    paths = tracked_sources(root)
    findings = list(hygiene_repo.headless_boundary(hygiene_repo.cargo_metadata(root)))
    exchange = hygiene_schemas.exchange_kinds(root)
    findings.extend(hygiene_schemas.kind_history(hygiene_schemas.schema_files(root), exchange))
    findings.extend(hygiene_schemas.frozen_versions(root, exchange=exchange))
    findings.extend(hygiene_output.stale_output_modules(paths))
    findings.extend(hygiene_registry.check(root))
    rust = read_rust_sources(paths, root)
    for path in paths:
        text = rust[path].text if path in rust else (root / path).read_text(encoding="utf-8")
        findings.extend(hygiene_repo.file_size(path, text))
        comments = hygiene_comments.comments_for(
            path, text, rust[path].comments if path in rust else None)
        findings.extend(hygiene_comments.task_markers(path, comments))
        findings.extend(hygiene_comments.script_bypasses(path, comments))
    for path in hygiene_repo.editor_paths(paths):
        findings.extend(hygiene_repo.editor_ui(path, rust[path].text))
    for source in rust.values():
        for rule in RUST_RULES:
            findings.extend(rule(source))
    return findings


def load_ledger(root):
    text = (root / hygiene_ledger.LEDGER_PATH).read_text(encoding="utf-8")
    return hygiene_ledger.parse_ledger(text, LEDGERED_RULES)


def committed_ledger(root):
    text = hygiene_ledger.committed_ledger_text(root)
    if text is None:
        return {}
    return hygiene_ledger.parse_committed_ledger(text, LEDGERED_RULES)


def main(argv=None, root=ROOT):
    parser = argparse.ArgumentParser(description=__doc__,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--update-ledger", action="store_true",
                        help="Lower ledger counts that the code has dropped below.")
    args = parser.parse_args(argv)

    findings = collect(root)
    ledger = load_ledger(root)
    check = hygiene_ledger.compare(ledger, findings, committed_ledger(root))
    if args.update_ledger and check.lowered:
        updated = hygiene_ledger.lowered_ledger(ledger, check.lowered)
        (root / hygiene_ledger.LEDGER_PATH).write_text(
            hygiene_ledger.render_ledger(updated), encoding="utf-8")
        print(f"Lowered {hygiene_ledger.LEDGER_PATH}; review and commit it.")
        check = hygiene_ledger.compare(updated, findings, committed_ledger(root))

    warnings = [item for item in findings if item.rule == hygiene_repo.FILE_SIZE_SOFT]
    errors = [item for item in findings
              if item.rule not in LEDGERED_RULES and item.rule != hygiene_repo.FILE_SIZE_SOFT]
    errors.extend(check.errors)
    for warning in warnings:
        print(f"Hygiene warning: {warning}")
    for error in errors:
        print(f"Hygiene error: {error}", file=sys.stderr)
    if errors:
        print(f"Hygiene failed with {len(errors)} errors. See docs/hygiene.md.",
              file=sys.stderr)
        return 1
    print("Hygiene passed.")
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (OSError, subprocess.CalledProcessError, ValueError) as error:
        print(f"Could not run hygiene: {error}", file=sys.stderr)
        sys.exit(1)
