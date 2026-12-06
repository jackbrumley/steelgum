"""Read, check and write a game's code ledger, `steelgum-game-ledger.json`.

The ledger records every code file in a game, the engine porting items that
will replace it, and a baseline of total lines and flag counts. The baseline
only falls. Growth needs an `approved_growth` entry that names who approved it
and the tool request in Steelgum that would have avoided it. When the audit
rules themselves change, `rebaselined` measures the baseline again once and
records why in `rebaselines`.

The ledger is the authored kind `steelgum.game-ledger` (docs/data-formats.md).
Versions 1 and 2 stored `version` without `kind`; version 3 starts with the
full header. `load` refuses any other version: an older ledger names
`steelgum --upgrade-project`, which alone runs `upgrade`. Each migration step
has a before and an after fixture in `schemas/steelgum.game-ledger/`, which
the tests check.
"""

from dataclasses import dataclass, field
from datetime import date
from fnmatch import fnmatchcase
import json
from pathlib import Path
import re

from game_audit_scan import CATEGORIES, RULES_VERSION, reclassify_engine_input


LEDGER_NAME = "steelgum-game-ledger.json"
LEDGER_KIND = "steelgum.game-ledger"
LEDGER_VERSION = 3
# The last version that stored `version` without `kind`.
UNHEADED_THROUGH = 2
UPGRADE_COMMAND = "steelgum --upgrade-project"
GAME_RULE = "game-rule"
UNMAPPED = "unmapped"
PORTING_PLAN = Path(__file__).resolve().parent.parent / "docs/engine-porting.md"
PLAN_ROW = re.compile(r"^\|\s*(\d+)\s*\|([^|]*)\|([^|]*)\|")
LEDGER_FIELDS = ("kind", "version", "rules_version", "baseline", "files", "approved_growth",
                 "rebaselines")
GROWTH_FIELDS = {"date", "files", "lines", "approved_by", "tool_request"}
REBASELINE_FIELDS = ("date", "rules_version", "previous_rules_version", "reason",
                     "before", "after")
# Shares are rough fractions of a mixed file; allow for rounding.
SHARE_TOLERANCE = 0.01
# Porting items that own input. A file mapped to one of them reads raw keys to
# implement that engine feature, such as a rebind screen or capture injecting
# input, so its raw-input flags count as engine-domain.
ENGINE_INPUT_ITEMS = {
    1: "the runner kit's capture and playtests drive input",
    6: "the input runtime owns key handling and the rebind screen",
}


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


def _date(value, where):
    try:
        date.fromisoformat(value)
    except (TypeError, ValueError):
        raise LedgerError(f"{where}.date must be a YYYY-MM-DD date.") from None


def _baseline(value, where, history=False):
    """Check a baseline. History entries keep the categories of their day."""
    _exact_keys(value, ("lines", "test_lines", "flags"), (), where)
    _count(value["lines"], f"{where}.lines")
    _count(value["test_lines"], f"{where}.test_lines")
    _expect(value["test_lines"] <= value["lines"],
            f"{where}.test_lines cannot exceed {where}.lines.")
    if not history:
        _flag_counts(value["flags"], f"{where}.flags", partial=False)
        return
    _expect(isinstance(value["flags"], dict), f"{where}.flags must be an object.")
    for category, count in value["flags"].items():
        _count(count, f"{where}.flags.{category}")


def _rules_version(value, where):
    _expect(type(value) is int and 1 <= value <= RULES_VERSION,
            f"{where} must be an audit rules version from 1 to {RULES_VERSION}.")


def _port(value, items, where, allow_unmapped):
    allowed = (GAME_RULE, UNMAPPED) if allow_unmapped else (GAME_RULE,)
    named = " or ".join(repr(name) for name in allowed)
    _expect(value in allowed or (type(value) is int and value in items),
            f"{where} {value!r} is not a porting plan item or {named}.")


def _file_entry(entry, items, where):
    """Check a file entry: `port_item` for one item, `port_items` for several.

    A mixed file lists its main item first. `shares` optionally gives the rough
    fraction of the file per item, keyed by the item as text: {"7": 0.6}.
    """
    _expect(isinstance(entry, dict), f"{where} must be an object.")
    if "port_items" not in entry:
        _exact_keys(entry, ("port_item", "note"), (), where)
        _port(entry["port_item"], items, f"{where}.port_item", allow_unmapped=True)
    else:
        _exact_keys(entry, ("port_items", "note"), ("shares",), where)
        ports = entry["port_items"]
        _expect(isinstance(ports, list) and len(ports) >= 2,
                f"{where}.port_items must list two or more items; use port_item for one.")
        for index, port in enumerate(ports):
            _port(port, items, f"{where}.port_items[{index}]", allow_unmapped=False)
        _expect(len({str(port) for port in ports}) == len(ports),
                f"{where}.port_items must not repeat an item.")
        if "shares" in entry:
            _shares(entry["shares"], {str(port) for port in ports}, f"{where}.shares")
    _expect(isinstance(entry["note"], str), f"{where}.note must be text.")


def _shares(shares, names, where):
    _expect(isinstance(shares, dict) and shares, f"{where} must be a non-empty object.")
    for key, share in shares.items():
        _expect(key in names, f"{where} names {key!r}, which is not in port_items.")
        _expect(type(share) in (int, float) and 0 < share <= 1,
                f"{where}[{key!r}] must be a fraction above 0 and at most 1.")
    _expect(sum(shares.values()) <= 1 + SHARE_TOLERANCE, f"{where} must not add up to more than 1.")


def ports_of(entry):
    """Return a file entry's port items, the main item first."""
    return list(entry["port_items"]) if "port_items" in entry else [entry["port_item"]]


def input_owners(files):
    """Map each file whose port items own input to the reason, for the scan."""
    owners = {}
    for path, entry in files.items():
        owning = [port for port in ports_of(entry) if port in ENGINE_INPUT_ITEMS]
        if owning:
            owners[path] = f"port item {owning[0]}, {ENGINE_INPUT_ITEMS[owning[0]]}"
    return owners


def apply_hints(inventory, files):
    """Apply what the ledger's mapping tells the scan; call before measuring."""
    reclassify_engine_input(inventory, input_owners(files))


def stored_version(ledger):
    """Return the version a ledger stores, read from its header."""
    _expect(isinstance(ledger, dict), "The ledger must be an object.")
    version = ledger.get("version")
    _expect(type(version) is int and version >= 1,
            'The ledger needs a top-level whole-number "version" from 1. '
            "Steelgum never assumes one.")
    if "kind" in ledger:
        _expect(ledger["kind"] == LEDGER_KIND,
                f"The ledger's kind must be {LEDGER_KIND!r}, not {ledger['kind']!r}.")
        _expect(version > UNHEADED_THROUGH,
                f'Version {version} ledgers have no "kind" field; remove it or raise the '
                f"version.")
    else:
        _expect(version <= UNHEADED_THROUGH,
                f'The ledger needs a top-level "kind": "{LEDGER_KIND}". If an older '
                f"Steelgum wrote it, run `{UPGRADE_COMMAND}`.")
    return version


def _newer(version):
    return (f"The ledger is {LEDGER_KIND} version {version}, newer than this Steelgum "
            f"reads ({LEDGER_VERSION}). Update Steelgum.")


def require_current(ledger):
    """Raise LedgerError unless the ledger is at the current version."""
    version = stored_version(ledger)
    _expect(version <= LEDGER_VERSION, _newer(version))
    _expect(version == LEDGER_VERSION,
            f"The ledger is {LEDGER_KIND} version {version}, and this Steelgum reads only "
            f"version {LEDGER_VERSION}. Run `{UPGRADE_COMMAND}` to upgrade the project.")


def _version_1_to_2(ledger):
    """Version 1 had no rules version or rebaseline history; its counts were
    measured with audit rules version 1. Version 2 adds both, the `style`
    category and files mapped to several port items."""
    ledger = dict(ledger, version=2, rules_version=1, rebaselines=[])
    baseline = ledger.get("baseline")
    if isinstance(baseline, dict) and isinstance(baseline.get("flags"), dict):
        # Rules version 1 counted colours as tuning-constant.
        ledger["baseline"] = dict(baseline, flags=dict(baseline["flags"], style=0))
    return ledger


def _version_2_to_3(ledger):
    """Version 3 adds the `kind` header field, written first."""
    return dict({"kind": LEDGER_KIND, **ledger}, version=3)


STEPS = {1: _version_1_to_2, 2: _version_2_to_3}


def step(ledger, start):
    """Return a ledger of version `start` raised to the next version."""
    _expect(stored_version(ledger) == start, f"The ledger is not version {start}.")
    return STEPS[start](ledger)


def upgrade(ledger):
    """Return the ledger raised to the current version, unchecked and unwritten.

    Only the project upgrade calls this; loading never upgrades.
    """
    version = stored_version(ledger)
    _expect(version <= LEDGER_VERSION, _newer(version))
    for start in range(version, LEDGER_VERSION):
        ledger = step(ledger, start)
    return ledger


def validate(ledger, items):
    """Raise LedgerError unless the ledger matches the schema exactly."""
    require_current(ledger)
    _exact_keys(ledger, LEDGER_FIELDS, (), "The ledger")
    _rules_version(ledger["rules_version"], "rules_version")
    _baseline(ledger["baseline"], "baseline")

    _expect(isinstance(ledger["files"], dict), "files must be an object.")
    for path, entry in ledger["files"].items():
        where = f"files[{path!r}]"
        _expect(isinstance(path, str) and path and not path.startswith("/")
                and "\\" not in path and ".." not in Path(path).parts,
                f"{where} must be a relative POSIX path inside the game.")
        _file_entry(entry, items, where)

    _expect(isinstance(ledger["approved_growth"], list), "approved_growth must be a list.")
    for index, entry in enumerate(ledger["approved_growth"]):
        where = f"approved_growth[{index}]"
        _exact_keys(entry, GROWTH_FIELDS, ("flags",), where)
        _date(entry["date"], where)
        _expect(isinstance(entry["files"], list) and entry["files"]
                and all(isinstance(name, str) and name for name in entry["files"]),
                f"{where}.files must list the files that grew.")
        _count(entry["lines"], f"{where}.lines")
        _text(entry["approved_by"], f"{where}.approved_by")
        _text(entry["tool_request"], f"{where}.tool_request")
        if "flags" in entry:
            _flag_counts(entry["flags"], f"{where}.flags", partial=True)

    _expect(isinstance(ledger["rebaselines"], list), "rebaselines must be a list.")
    for index, entry in enumerate(ledger["rebaselines"]):
        where = f"rebaselines[{index}]"
        _exact_keys(entry, REBASELINE_FIELDS, (), where)
        _date(entry["date"], where)
        _rules_version(entry["rules_version"], f"{where}.rules_version")
        _rules_version(entry["previous_rules_version"], f"{where}.previous_rules_version")
        _expect(entry["previous_rules_version"] < entry["rules_version"],
                f"{where} must move to a newer rules version.")
        _text(entry["reason"], f"{where}.reason")
        _baseline(entry["before"], f"{where}.before", history=True)
        _baseline(entry["after"], f"{where}.after", history=True)


def load(path, items):
    """Read and validate a ledger at the current version. Never upgrades it."""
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


def rules_changed(ledger):
    return ledger["rules_version"] != RULES_VERSION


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
        if ports_of(entry) == [UNMAPPED]:
            result.warnings.append(f"{path} has no porting item; map it by hand.")

    if rules_changed(ledger):
        # Counts from different rules cannot be compared in either direction.
        result.errors.append(
            f"The ledger was measured with audit rules version {ledger['rules_version']}, "
            f"and the audit now uses version {RULES_VERSION}. Review the new counts, then "
            f"run --rebaseline-rules-changed with a --reason.")
        return result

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


def _listed_files(ledger, inventory):
    return {path: entry for path, entry in ledger["files"].items() if path in inventory.files}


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

    return dict(
        ledger,
        baseline=baseline,
        files=_listed_files(ledger, inventory),
        approved_growth=[entry for entry in ledger["approved_growth"] if still_needed(entry)],
    )


def rebaselined(ledger, inventory, reason, today=None):
    """Return the ledger measured again because the audit rules changed.

    This is the only way a baseline can rise, so it refuses unless the ledger
    was measured with older rules. It records the reason and the counts before
    and after, and folds approved growth into the new baseline.
    """
    _text(reason, "--reason")
    _expect(rules_changed(ledger),
            f"The ledger already uses audit rules version {RULES_VERSION}. Rebaselining "
            f"is only for rule changes; --update-baseline lowers the baseline.")
    after = measured(inventory)
    record = {
        "date": (today or date.today()).isoformat(),
        "rules_version": RULES_VERSION,
        "previous_rules_version": ledger["rules_version"],
        "reason": reason.strip(),
        "before": ledger["baseline"],
        "after": after,
    }
    return dict(
        ledger,
        rules_version=RULES_VERSION,
        baseline=after,
        files=_listed_files(ledger, inventory),
        approved_growth=[],
        rebaselines=[*ledger["rebaselines"], record],
    )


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
    apply_hints(inventory, files)
    return {
        "kind": LEDGER_KIND,
        "version": LEDGER_VERSION,
        "rules_version": RULES_VERSION,
        "baseline": measured(inventory),
        "files": files,
        "approved_growth": [],
        "rebaselines": [],
    }


def main(argv=None):
    """`game_audit_ledger.py --upgrade LEDGER`: print the ledger raised to
    the current version as JSON, `{"from": N, "to": M, "ledger": ...}`.

    Only `steelgum --upgrade-project` runs it. It writes nothing: the
    project upgrade writes the result with every other file in one batch.
    """
    import sys
    arguments = sys.argv[1:] if argv is None else argv
    if len(arguments) != 2 or arguments[0] != "--upgrade":
        print("Usage: game_audit_ledger.py --upgrade LEDGER", file=sys.stderr)
        return 2
    try:
        ledger = json.loads(Path(arguments[1]).read_text(encoding="utf-8"))
        start = stored_version(ledger)
        upgraded = upgrade(ledger)
    except (OSError, json.JSONDecodeError, LedgerError) as error:
        print(error, file=sys.stderr)
        return 1
    print(json.dumps({"from": start, "to": LEDGER_VERSION, "ledger": upgraded}, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
