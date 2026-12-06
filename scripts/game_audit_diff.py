"""Compare a game's audit against a base Git ref, as a dry run during the work.

`game_audit.py GAME --diff BASE_REF` scans the game's working tree and the
tree at BASE_REF with the same rules, lists the flags the change adds and
removes by file and line, and shows the effect on the ledger: each count
before and after, and what the ledger allows. It writes nothing; the base
tree is read with `git archive` into a temporary folder.

A flag is matched across the two trees by its file, category, reason and the
text of its line, so flags that only moved to another line are neither added
nor removed.
"""

from collections import Counter
from dataclasses import dataclass
import io
import json
from pathlib import Path
import subprocess
import tarfile
import tempfile

import game_audit_ledger as ledgers
from game_ledger_versions import LedgerError
from game_audit_scan import CATEGORIES, scan


@dataclass
class Tree:
    """One side of the comparison: its inventory, ledger and source lines."""

    label: str
    inventory: object
    ledger_path: Path
    ledger: dict | None
    # Why the tree's ledger mapping was not applied to its flags, if it was not.
    note: str | None
    root: Path

    def line_text(self, flag):
        lines = (self.root / flag.path).read_text(encoding="utf-8").splitlines()
        return lines[flag.line - 1].strip() if flag.line <= len(lines) else ""

    def keyed_flags(self):
        """Return each flag with the key that matches it across trees."""
        return [((flag.path, flag.category, flag.reason, self.line_text(flag)), flag)
                for flag in self.inventory.flags()]


def git(game, *arguments):
    """Run a read-only Git command in the game and return its output bytes."""
    result = subprocess.run(["git", "-C", str(game), *arguments],
                            capture_output=True, check=False)
    if result.returncode != 0:
        problem = result.stderr.decode("utf-8", "replace").strip()
        raise SystemExit(f"--diff could not run git {arguments[0]} in {game}: {problem}")
    return result.stdout


def export_tree(game, ref, destination):
    """Write the game's files at `ref` into `destination` without touching the game.

    Run from a folder inside a larger repository, `git archive` takes only
    that folder, so a game kept in a subfolder works too.
    """
    archive_bytes = git(game, "archive", "--format=tar", ref)
    with tarfile.open(fileobj=io.BytesIO(archive_bytes)) as archive:
        archive.extractall(destination, filter="data")


def load_tree(label, root, items, ledger_path):
    """Scan a tree and apply its own ledger's mapping when the ledger loads."""
    inventory = scan(root)
    if not ledger_path.exists():
        return Tree(label, inventory, ledger_path, None,
                    f"{ledger_path.name} does not exist", root)
    try:
        ledger = ledgers.load(ledger_path, items)
    except LedgerError as error:
        return Tree(label, inventory, ledger_path, None,
                    f"its ledger did not load: {error}", root)
    ledgers.apply_hints(inventory, ledger["files"])
    return Tree(label, inventory, ledger_path, ledger, None, root)


def flag_order(flag):
    return (flag.path, flag.line, flag.category)


def only_in(first, second):
    """Return the flags of `first` that `second` has no match for."""
    unmatched = Counter(key for key, _ in first)
    unmatched.subtract(key for key, _ in second)
    found = []
    for key, flag in first:
        if unmatched[key] > 0:
            unmatched[key] -= 1
            found.append(flag)
    return sorted(found, key=flag_order)


def changed_flags(base, current):
    """Return the flags only the current tree has, and those only the base has."""
    before = base.keyed_flags()
    after = current.keyed_flags()
    return only_in(after, before), only_in(before, after)


def effect_rows(base, current, ledger):
    """Return one row per ledger count: before, after and what the ledger allows."""
    before = ledgers.measured(base.inventory)
    after = ledgers.measured(current.inventory)
    allowed = ledgers.allowance(ledger) if ledger else None
    rows = []
    for name in ("lines", "test_lines", *CATEGORIES):
        flag = name in CATEGORIES
        rows.append({
            "count": name,
            "before": before["flags"][name] if flag else before[name],
            "after": after["flags"][name] if flag else after[name],
            "allowed": None if allowed is None else (
                allowed["flags"][name] if flag else allowed[name]),
        })
    return rows


def base_ledger_path(game, ledger_path, base_root):
    """Return where the base tree keeps the ledger the audit checks."""
    if ledger_path.is_relative_to(game):
        return base_root / ledger_path.relative_to(game)
    return base_root / ledgers.LEDGER_NAME


def compare(game, base_ref, items, current, check):
    """Scan BASE_REF and compare it with the current tree, returning data.

    `current` is the working tree, already scanned with its ledger's mapping
    applied, and `check` its ledger check.
    """
    with tempfile.TemporaryDirectory(prefix="steelgum-audit-base-") as folder:
        base_root = Path(folder)
        export_tree(game, base_ref, base_root)
        base = load_tree(base_ref, base_root, items,
                         base_ledger_path(game, current.ledger_path, base_root))
        added, removed = changed_flags(base, current)
        return {
            "game": str(game),
            "base": base_ref,
            "added": [flag.as_dict() for flag in added],
            "removed": [flag.as_dict() for flag in removed],
            "effect": effect_rows(base, current, current.ledger),
            "notes": [f"{tree.label}: ledger mapping not applied, {tree.note}."
                      for tree in (base, current) if tree.note],
            "ledger": {"ok": check.ok, "errors": check.errors, "warnings": check.warnings},
        }


def flag_lines(flags, heading):
    lines = []
    path = None
    for flag in flags:
        if flag["path"] != path:
            path = flag["path"]
            lines.append(f"    {path}")
        test = " [test]" if flag["test"] else ""
        lines.append(f"        {flag['line']:>5}  {flag['category']}{test}: {flag['reason']}")
    if not flags:
        lines.append("    none")
    return [heading.format(count=len(flags)), *lines]


def effect_line(row):
    change = row["after"] - row["before"]
    text = (f"    {row['count']:<17} {row['before']:>7,} -> {row['after']:>7,} "
            f"({change:+,})")
    if row["allowed"] is None:
        return text
    over = row["after"] - row["allowed"]
    state = f"over by {over:,}" if over > 0 else "within"
    return f"{text}  ledger allows {row['allowed']:,}: {state}"


def text_report(result):
    lines = [f"Steelgum game code audit diff: {result['game']} against {result['base']}", ""]
    lines += flag_lines(result["added"], "Added flags ({count}):")
    lines.append("")
    lines += flag_lines(result["removed"],
                        "Removed flags ({count}), at their lines in " + result["base"] + ":")
    lines.append("")
    lines.append("Ledger effect:")
    lines += [effect_line(row) for row in result["effect"]]
    for note in result["notes"]:
        lines.append(f"Note: {note}")
    for warning in result["ledger"]["warnings"]:
        lines.append(f"Warning: {warning}")
    for error in result["ledger"]["errors"]:
        lines.append(f"Error: {error}")
    lines.append("")
    state = "ledger OK" if result["ledger"]["ok"] else (
        f"ledger FAILED ({len(result['ledger']['errors'])} errors)")
    added = len(result["added"])
    noun = "flag" if added == 1 else "flags"
    lines.append(f"{added} {noun} added · {len(result['removed'])} removed · "
                 f"{state}. Nothing was written.")
    return "\n".join(lines)


def json_report(result):
    return json.dumps(result, indent=2)
