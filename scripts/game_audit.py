"""Audit the code in a Steelgum game and hold it to a shrinking ledger.

Games exist to drive Steelgum's capabilities. A game should be built from
authored data through Steelgum's tools, so every line of game code is a gap in
the engine and debt to port. This audit lists the code in a game, flags engine
work, tuning constants, style, embedded data, raw input and external tooling, and
fails when the code grows past the game's ledger, `steelgum-game-ledger.json`.
The scan heuristics are documented in game_audit_rules.py.

    python3 scripts/game_audit.py GAME_PATH
    python3 scripts/game_audit.py GAME_PATH --init --output ledger.json
    python3 scripts/game_audit.py GAME_PATH --update-baseline
    python3 scripts/game_audit.py GAME_PATH --rebaseline-rules-changed --reason "..."
    python3 scripts/game_audit.py GAME_PATH --diff BASE_REF
"""

import argparse
import json
from pathlib import Path
import sys

import game_audit_diff as diffs
import game_audit_ledger as ledgers
from game_ledger_versions import LedgerError
from game_audit_scan import CATEGORIES, scan


TOP_FILES = 10


def parse_arguments(argv):
    parser = argparse.ArgumentParser(
        description="List a game's code and fail when it grows past its ledger.")
    parser.add_argument("game", type=Path, help="The game repository root.")
    parser.add_argument("--ledger", type=Path,
                        help=f"The ledger to check (default GAME/{ledgers.LEDGER_NAME}).")
    parser.add_argument("--output", type=Path,
                        help="Where --init, --update-baseline or --rebaseline-rules-changed "
                             "writes the ledger (default: the ledger path).")
    action = parser.add_mutually_exclusive_group()
    action.add_argument("--init", action="store_true",
                        help="Write a first ledger from the current code.")
    action.add_argument("--update-baseline", action="store_true",
                        help="Lower the baseline to the current counts and drop deleted files.")
    action.add_argument("--rebaseline-rules-changed", action="store_true",
                        help="Measure the baseline again after the audit rules changed. "
                             "Needs --reason; refused when the rules have not changed.")
    action.add_argument("--diff", metavar="BASE_REF",
                        help="Dry run: list the flags the working tree adds and removes "
                             "against a Git ref of the game, with the ledger effect. "
                             "Writes nothing.")
    parser.add_argument("--reason",
                        help="Why --rebaseline-rules-changed is needed; kept in the ledger.")
    parser.add_argument("--json", action="store_true", help="Print the result as JSON.")
    parser.add_argument("--list-flags", action="store_true",
                        help="List every flag with its file and line.")
    parser.add_argument("--porting-plan", type=Path, default=ledgers.PORTING_PLAN,
                        help="The porting plan whose table numbers the port items.")
    args = parser.parse_args(argv)
    if args.rebaseline_rules_changed and not (args.reason and args.reason.strip()):
        parser.error("--rebaseline-rules-changed needs a --reason.")
    if args.reason is not None and not args.rebaseline_rules_changed:
        parser.error("--reason only goes with --rebaseline-rules-changed.")
    return args


def port_key(port):
    if isinstance(port, int):
        return (0, port)
    return (1, {ledgers.GAME_RULE: 0, ledgers.UNMAPPED: 1}.get(port, 2), str(port))


def file_rows(inventory, ledger):
    listed = ledger["files"] if ledger else {}
    rows = []
    for path, item in inventory.files.items():
        counts = dict.fromkeys(CATEGORIES, 0)
        for flag in item.flags:
            counts[flag.category] += 1
        entry = listed.get(path)
        ports = ledgers.ports_of(entry) if entry else ["unlisted"]
        rows.append({
            "path": path,
            "kind": item.kind,
            "lines": item.lines,
            "test_lines": item.test_lines,
            "port_item": ports[0],
            "port_items": ports,
            "shares": entry.get("shares", {}) if entry else {},
            "flags": counts,
        })
    return sorted(rows, key=lambda row: (port_key(row["port_item"]), -row["lines"], row["path"]))


def summary(inventory, check):
    flags = len(inventory.flags())
    if check is None:
        state = "no ledger"
    elif check.ok:
        state = "ledger OK"
    else:
        state = f"ledger FAILED ({len(check.errors)} errors)"
    scripts = inventory.flag_counts()["external-tooling"]
    tooling = ""
    if scripts:
        script_lines = inventory.flag_lines()["external-tooling"]
        noun = "script" if scripts == 1 else "scripts"
        tooling = f" · {scripts} content {noun} ({script_lines:,} lines)"
    return (f"Game code: {inventory.lines:,} lines ({inventory.test_lines:,} test) · "
            f"{flags:,} flags{tooling} · {state}")


def flag_text(counts):
    shown = [f"{count} {name}" for name, count in counts.items() if count]
    return ", ".join(shown) if shown else "no flags"


def mixed_text(row):
    """Describe a mixed file's port items, with shares where given."""
    if len(row["port_items"]) < 2:
        return ""
    parts = []
    for port in row["port_items"]:
        share = row["shares"].get(str(port))
        parts.append(f"{port} {share:.0%}" if share else str(port))
    return f" [mixed: {', '.join(parts)}]"


def group_title(port, items):
    if isinstance(port, int):
        return f"{port}. {items[port].system}" if port in items else f"{port}. (not in the plan)"
    return {
        ledgers.GAME_RULE: "Game rules (become scenario and mission data)",
        ledgers.UNMAPPED: "Unmapped (map these by hand)",
        "unlisted": "Not in the ledger",
    }[port]


def text_report(game, inventory, rows, items, check, list_flags):
    lines = [f"Steelgum game code audit: {game}", ""]
    groups = {}
    for row in rows:
        groups.setdefault(row["port_item"], []).append(row)
    for port, members in groups.items():
        total = sum(row["lines"] for row in members)
        tests = sum(row["test_lines"] for row in members)
        flags = sum(sum(row["flags"].values()) for row in members)
        lines.append(f"{group_title(port, items)}: {total:,} lines ({tests:,} test) · {flags} flags")
        for row in members:
            lines.append(f"    {row['lines']:>6,}  {row['path']}  ({flag_text(row['flags'])})"
                         f"{mixed_text(row)}")
    lines.append("")

    lines.append(f"Top {TOP_FILES} files by lines:")
    for row in sorted(rows, key=lambda row: (-row["lines"], row["path"]))[:TOP_FILES]:
        flags = sum(row["flags"].values())
        lines.append(f"    {row['lines']:>6,}  {row['path']}  · {flags} flags · "
                     f"port item {row['port_item']}")
    lines.append("")
    lines.append(f"Top {TOP_FILES} files by flags:")
    by_flags = sorted(rows, key=lambda row: (-sum(row["flags"].values()), row["path"]))
    for row in by_flags[:TOP_FILES]:
        lines.append(f"    {sum(row['flags'].values()):>6,}  {row['path']}  "
                     f"({flag_text(row['flags'])})")
    lines.append("")
    lines.append("Flags by category:")
    weights = inventory.flag_lines()
    for name, count in inventory.flag_counts().items():
        weight = f" ({weights[name]:,} lines)" if weights[name] else ""
        lines.append(f"    {count:>6,}  {name}{weight}")

    if list_flags:
        lines.append("")
        lines.append("Flags:")
        for flag in sorted(inventory.flags(), key=lambda flag: (flag.path, flag.line)):
            test = " [test]" if flag.test else ""
            lines.append(f"    {flag.path}:{flag.line}: {flag.category}{test}: {flag.reason}")

    if check is not None:
        for warning in check.warnings:
            lines.append(f"Warning: {warning}")
        for error in check.errors:
            lines.append(f"Error: {error}")
    lines.append("")
    lines.append(summary(inventory, check))
    return "\n".join(lines)


def json_report(game, inventory, rows, check, ledger):
    return json.dumps({
        "game": str(game),
        "summary": summary(inventory, check),
        "totals": ledgers.measured(inventory) | {
            "files": len(inventory.files), "flag_lines": inventory.flag_lines()},
        "allowance": ledgers.allowance(ledger) if ledger else None,
        "files": rows,
        "flags": [flag.as_dict() for flag in inventory.flags()],
        "ledger": None if check is None else {
            "ok": check.ok, "errors": check.errors, "warnings": check.warnings,
        },
    }, indent=2)


def initialise(args, inventory, items, ledger_path):
    output = args.output or ledger_path
    if output.exists():
        raise SystemExit(f"{output} already exists. Remove it or choose another --output.")
    ledger = ledgers.initial(inventory, items)
    ledgers.write(output, ledger)
    unmapped = sum(1 for entry in ledger["files"].values()
                   if entry["port_item"] == ledgers.UNMAPPED)
    print(f"Wrote {output}: {len(ledger['files'])} files, {unmapped} unmapped.", file=sys.stderr)
    return ledger


def update_baseline(args, inventory, ledger, game):
    result = ledgers.check(ledger, inventory, game)
    unlisted = [error for error in result.errors if "missing from the ledger" in error]
    grown = [error for error in result.errors if "grew to" in error]
    if unlisted or grown:
        for error in unlisted + grown:
            print(f"Error: {error}", file=sys.stderr)
        raise SystemExit("--update-baseline only lowers the ledger. It never raises a "
                         "number or adds a file; it wrote nothing.")
    if ledgers.rules_changed(ledger):
        raise SystemExit("The audit rules changed since the ledger was measured, so "
                         "--update-baseline cannot compare the counts; it wrote nothing. "
                         "Use --rebaseline-rules-changed with a --reason.")
    updated = ledgers.lowered(ledger, inventory)
    output = args.output or args.ledger_path
    ledgers.write(output, updated)
    print(f"Wrote {output}: baseline {updated['baseline']['lines']:,} lines.", file=sys.stderr)
    return updated


def rebaseline(args, inventory, ledger, game):
    result = ledgers.check(ledger, inventory, game)
    unlisted = [error for error in result.errors if "missing from the ledger" in error]
    if unlisted:
        for error in unlisted:
            print(f"Error: {error}", file=sys.stderr)
        raise SystemExit("--rebaseline-rules-changed never adds a file; it wrote nothing.")
    try:
        updated = ledgers.rebaselined(ledger, inventory, args.reason)
    except LedgerError as error:
        raise SystemExit(f"{error} It wrote nothing.") from None
    output = args.output or args.ledger_path
    ledgers.write(output, updated)
    record = updated["rebaselines"][-1]
    print(f"Wrote {output}: rules version {record['previous_rules_version']} to "
          f"{record['rules_version']}, baseline {record['before']['lines']:,} to "
          f"{record['after']['lines']:,} lines.", file=sys.stderr)
    return updated


def main(argv=None):
    args = parse_arguments(sys.argv[1:] if argv is None else argv)
    game = args.game.resolve()
    if not game.is_dir():
        raise SystemExit(f"{args.game} is not a directory.")
    ledger_path = args.ledger or game / ledgers.LEDGER_NAME
    args.ledger_path = ledger_path
    items = ledgers.porting_items(args.porting_plan)
    inventory = scan(game)

    ledger = None
    check = None
    if args.init:
        ledger = initialise(args, inventory, items, ledger_path)
        check = ledgers.check(ledger, inventory, game)
    elif not ledger_path.exists():
        check = ledgers.Check(errors=[
            f"{ledger_path} does not exist. Run with --init to write a first ledger."])
    else:
        try:
            ledger = ledgers.load(ledger_path, items)
        except LedgerError as error:
            check = ledgers.Check(errors=[f"{ledger_path} is malformed: {error}"])
        else:
            ledgers.apply_hints(inventory, ledger["files"])
            if args.update_baseline:
                ledger = update_baseline(args, inventory, ledger, game)
            elif args.rebaseline_rules_changed:
                ledger = rebaseline(args, inventory, ledger, game)
            check = ledgers.check(ledger, inventory, game)

    if args.diff:
        note = None if ledger else "the ledger did not load; see the errors"
        current = diffs.Tree("working tree", inventory, ledger_path, ledger, note, game)
        result = diffs.compare(game, args.diff, items, current, check)
        print(diffs.json_report(result) if args.json else diffs.text_report(result))
        return 0 if check.ok else 1

    rows = file_rows(inventory, ledger)
    if args.json:
        print(json_report(game, inventory, rows, check, ledger))
    else:
        print(text_report(game, inventory, rows, items, check, args.list_flags))
    return 0 if check.ok else 1


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (OSError, UnicodeDecodeError, LedgerError) as error:
        print(f"Could not run the game audit: {error}", file=sys.stderr)
        sys.exit(1)
