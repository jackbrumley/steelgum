"""Read, check and write a game's code ledger, `steelgum-game-ledger.json`.

The ledger records every code file in a game, the engine porting item that
will replace it, and a baseline of total lines and flag counts. The baseline
only falls. Growth needs an `approved_growth` entry that names who approved it
and the tool request in Steelgum that would have avoided it.
"""

from dataclasses import dataclass, field
from datetime import date
from fnmatch import fnmatchcase
import json
from pathlib import Path
import re

from game_audit_scan import CATEGORIES


LEDGER_NAME = "steelgum-game-ledger.json"
LEDGER_VERSION = 1
GAME_RULE = "game-rule"
UNMAPPED = "unmapped"
PORTING_PLAN = Path(__file__).resolve().parent.parent / "docs/engine-porting.md"
PLAN_ROW = re.compile(r"^\|\s*(\d+)\s*\|([^|]*)\|([^|]*)\|")
GROWTH_FIELDS = {"date", "files", "lines", "approved_by", "tool_request"}


class LedgerError(ValueError):
    """The ledger file is malformed."""


@dataclass
class PortItem:
    number: int
    system: str
    sources: list


@dataclass
class Check:
    errors: list = field(default_factory=list)
    warnings: list = field(default_factory=list)

    @property
    def ok(self):
        return not self.errors


def porting_items(plan=PORTING_PLAN):
    """Parse the porting queue table into numbered items with source patterns."""
    items = {}
    for line in Path(plan).read_text(encoding="utf-8").splitlines():
        row = PLAN_ROW.match(line)
        if row:
            number = int(row.group(1))
            sources = re.findall(r"`([^`]+)`", row.group(3))
            items[number] = PortItem(number, row.group(2).strip(), sources)
    if not items:
        raise LedgerError(f"{plan} has no porting table rows.")
    return items


def _expect(condition, message):
    if not condition:
        raise LedgerError(message)


def _exact_keys(value, required, optional, where):
    _expect(isinstance(value, dict), f"{where} must be an object.")
    missing = sorted(set(required) - value.keys())
    unknown = sorted(value.keys() - set(required) - set(optional))
    _expect(not missing, f"{where} is missing {', '.join(missing)}.")
    _expect(not unknown, f"{where} has unknown fields {', '.join(unknown)}.")


def _count(value, where):
    _expect(type(value) is int and value >= 0, f"{where} must be a whole number of 0 or more.")


def _flag_counts(value, where, partial):
    _expect(isinstance(value, dict), f"{where} must be an object.")
    if not partial:
        _exact_keys(value, CATEGORIES, (), where)
    for category, count in value.items():
        _expect(category in CATEGORIES, f"{where} has unknown flag category {category!r}.")
        _count(count, f"{where}.{category}")


def _text(value, where):
    _expect(isinstance(value, str) and value.strip(), f"{where} must be non-empty text.")


def validate(ledger, items):
    """Raise LedgerError unless the ledger matches the schema exactly."""
    _exact_keys(ledger, ("version", "baseline", "files", "approved_growth"), (), "The ledger")
    _expect(ledger["version"] == LEDGER_VERSION, f"Ledger version must be {LEDGER_VERSION}.")

    baseline = ledger["baseline"]
    _exact_keys(baseline, ("lines", "test_lines", "flags"), (), "baseline")
    _count(baseline["lines"], "baseline.lines")
    _count(baseline["test_lines"], "baseline.test_lines")
    _expect(baseline["test_lines"] <= baseline["lines"],
            "baseline.test_lines cannot exceed baseline.lines.")
    _flag_counts(baseline["flags"], "baseline.flags", partial=False)

    _expect(isinstance(ledger["files"], dict), "files must be an object.")
    for path, entry in ledger["files"].items():
        where = f"files[{path!r}]"
        _expect(isinstance(path, str) and path and not path.startswith("/")
                and "\\" not in path and ".." not in Path(path).parts,
                f"{where} must be a relative POSIX path inside the game.")
        _exact_keys(entry, ("port_item", "note"), (), where)
        port = entry["port_item"]
        _expect(port in (GAME_RULE, UNMAPPED) or (type(port) is int and port in items),
                f"{where}.port_item {port!r} is not a porting plan item, "
                f"{GAME_RULE!r} or {UNMAPPED!r}.")
        _expect(isinstance(entry["note"], str), f"{where}.note must be text.")

    _expect(isinstance(ledger["approved_growth"], list), "approved_growth must be a list.")
    for index, entry in enumerate(ledger["approved_growth"]):
        where = f"approved_growth[{index}]"
        _exact_keys(entry, GROWTH_FIELDS, ("flags",), where)
        try:
            date.fromisoformat(entry["date"])
        except (TypeError, ValueError):
            raise LedgerError(f"{where}.date must be a YYYY-MM-DD date.") from None
        _expect(isinstance(entry["files"], list) and entry["files"]
                and all(isinstance(name, str) and name for name in entry["files"]),
                f"{where}.files must list the files that grew.")
        _count(entry["lines"], f"{where}.lines")
        _text(entry["approved_by"], f"{where}.approved_by")
        _text(entry["tool_request"], f"{where}.tool_request")
        if "flags" in entry:
            _flag_counts(entry["flags"], f"{where}.flags", partial=True)


def load(path, items):
    try:
        ledger = json.loads(Path(path).read_text(encoding="utf-8"))
    except json.JSONDecodeError as error:
        raise LedgerError(f"{path} is not valid JSON: {error}") from None
    validate(ledger, items)
    return ledger


def write(path, ledger):
    Path(path).write_text(json.dumps(ledger, indent=2) + "\n", encoding="utf-8")


def measured(inventory):
    return {
        "lines": inventory.lines,
        "test_lines": inventory.test_lines,
        "flags": inventory.flag_counts(),
    }


def allowance(ledger):
    """Return the baseline plus every approved growth entry."""
    baseline = ledger["baseline"]
    lines = sum(entry["lines"] for entry in ledger["approved_growth"])
    flags = dict(baseline["flags"])
    for entry in ledger["approved_growth"]:
        for category, count in entry.get("flags", {}).items():
            flags[category] += count
    return {
        "lines": baseline["lines"] + lines,
        "test_lines": baseline["test_lines"] + lines,
        "flags": flags,
    }


def check(ledger, inventory, game):
    """Compare a valid ledger with the scanned game."""
    result = Check()
    listed = ledger["files"]
    for path in sorted(inventory.files.keys() - listed.keys()):
        result.errors.append(f"{path} is game code missing from the ledger.")
    for path in sorted(listed.keys() - inventory.files.keys()):
        reason = "no longer exists" if not (Path(game) / path).exists() else "is not code"
        result.errors.append(f"The ledger lists {path}, which {reason}.")
    for path, entry in sorted(listed.items()):
        if entry["port_item"] == UNMAPPED:
            result.warnings.append(f"{path} has no porting item; map it by hand.")

    now = measured(inventory)
    limit = allowance(ledger)
    approved = " with approved growth" if ledger["approved_growth"] else ""
    for key, label in (("lines", "Game code"), ("test_lines", "Test code")):
        if now[key] > limit[key]:
            result.errors.append(
                f"{label} grew to {now[key]:,} lines, past the ledger's "
                f"{limit[key]:,}{approved}. Port the code to Steelgum or record "
                f"an approved_growth entry with approved_by and a tool_request.")
    for category in CATEGORIES:
        if now["flags"][category] > limit["flags"][category]:
            result.errors.append(
                f"{category} flags grew to {now['flags'][category]}, past the "
                f"ledger's {limit['flags'][category]}{approved}.")
    return result


def lowered(ledger, inventory):
    """Return a ledger whose baseline falls to the current counts but never rises.

    Deleted files leave the ledger. Approved growth entries stay while the code
    still uses them, and drop once every count they cover is back within the
    baseline, so an old approval cannot hide later growth.
    """
    now = measured(inventory)
    old = ledger["baseline"]
    baseline = {
        "lines": min(old["lines"], now["lines"]),
        "test_lines": min(old["test_lines"], now["test_lines"]),
        "flags": {name: min(old["flags"][name], now["flags"][name]) for name in CATEGORIES},
    }

    def still_needed(entry):
        if entry["lines"] and (now["lines"] > baseline["lines"]
                               or now["test_lines"] > baseline["test_lines"]):
            return True
        return any(count and now["flags"][name] > baseline["flags"][name]
                   for name, count in entry.get("flags", {}).items())

    return {
        "version": LEDGER_VERSION,
        "baseline": baseline,
        "files": {path: entry for path, entry in ledger["files"].items()
                  if path in inventory.files},
        "approved_growth": [entry for entry in ledger["approved_growth"] if still_needed(entry)],
    }


def subject(path):
    """Return the source file a test file exercises, or the path itself."""
    relative = Path(path)
    if relative.stem == "tests" and len(relative.parts) > 1:
        return relative.parent.with_suffix(".rs").as_posix()
    if relative.stem.endswith("_tests"):
        return relative.with_name(relative.stem[:-6] + relative.suffix).as_posix()
    return path


def _suffixes(path):
    parts = Path(path).parts
    return ["/".join(parts[index:]) for index in range(len(parts))]


def map_port_item(path, items):
    """Match a game file against the porting plan's source column.

    A plain file name beats a wildcard, and a longer pattern beats a shorter
    one. Patterns without an extension, such as `ordnance*`, also cover the
    module directory beneath them. Files under `src/` match by any trailing
    part of their path; other files, such as `tools/*.py` or
    `tests/scene_authoring.rs`, match by their whole path.
    """
    best = None
    for candidate in (path, subject(path)):
        if candidate.startswith("src/"):
            names = _suffixes(candidate[len("src/"):])
        else:
            names = [candidate]
        for item in items.values():
            for pattern in item.sources:
                globs = [pattern] if "." in pattern else [pattern, pattern + ".rs",
                                                         pattern + "/*"]
                if any(fnmatchcase(name, glob) for name in names for glob in globs):
                    rank = ("*" not in pattern, len(pattern))
                    if best is None or rank > best[0]:
                        best = (rank, item.number, pattern)
        if best:
            return best[1], best[2]
    return None, None


def initial(inventory, items):
    files = {}
    for path in sorted(inventory.files):
        number, pattern = map_port_item(path, items)
        if number is None:
            files[path] = {"port_item": UNMAPPED, "note": ""}
        else:
            files[path] = {"port_item": number, "note": f"Matched `{pattern}` in the porting plan."}
    return {
        "version": LEDGER_VERSION,
        "baseline": measured(inventory),
        "files": files,
        "approved_growth": [],
    }
