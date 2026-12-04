"""The hygiene ledger: per-file counts of findings that are allowed to remain.

Some rules catch code with rare legitimate uses, or debt that predates the
rule. `scripts/hygiene_ledger.json` records, per rule and file, how many
findings may remain and why. The counts only fall:

- More findings than recorded fails. Fix the code. If a finding must stay,
  raise the count by hand and change that entry's `reason` to say why.
- Fewer findings than recorded also fails, so the ledger stays exact.
  `python3 scripts/hygiene.py --update-ledger` lowers those counts and
  removes entries that reach zero. It never raises or adds an entry.
"""

from dataclasses import dataclass, field
import json
import subprocess

from hygiene_source import ROOT, Finding


LEDGER_PATH = "scripts/hygiene_ledger.json"
LEDGER_VERSION = 1
LEDGER_RULE = "hygiene-ledger"


class LedgerError(ValueError):
    """The ledger file is malformed."""


@dataclass
class LedgerCheck:
    errors: list = field(default_factory=list)
    lowered: dict = field(default_factory=dict)


def _expect(condition, message):
    if not condition:
        raise LedgerError(f"{LEDGER_PATH}: {message}")


def parse_ledger(text, rules):
    """Validate the ledger JSON and return {rule: {path: entry}}."""
    try:
        data = json.loads(text)
    except json.JSONDecodeError as error:
        raise LedgerError(f"{LEDGER_PATH}: invalid JSON: {error}") from None
    _expect(isinstance(data, dict) and set(data) == {"version", "rules"},
            "must be an object with exactly version and rules.")
    _expect(data["version"] == LEDGER_VERSION, f"version must be {LEDGER_VERSION}.")
    _expect(isinstance(data["rules"], dict), "rules must be an object.")
    unknown = sorted(set(data["rules"]) - set(rules))
    _expect(not unknown, f"rules has unknown rule IDs {', '.join(unknown)}.")
    for rule, files in data["rules"].items():
        _expect(isinstance(files, dict), f"rules.{rule} must be an object of files.")
        for path, entry in files.items():
            where = f"rules.{rule}.{path}"
            _expect(isinstance(entry, dict) and set(entry) == {"count", "reason"},
                    f"{where} must have exactly count and reason.")
            _expect(type(entry["count"]) is int and entry["count"] > 0,
                    f"{where}.count must be a whole number above 0.")
            _expect(isinstance(entry["reason"], str) and entry["reason"].strip(),
                    f"{where}.reason must be non-empty text.")
    return {rule: dict(data["rules"].get(rule, {})) for rule in rules}


def parse_committed_ledger(text, rules):
    """HEAD's ledger, without the rules that no longer take a ledger.

    A rule leaves the ledger when its last exception goes, so HEAD may still
    name it while the working ledger does not. Its old counts allow nothing.
    """
    try:
        data = json.loads(text)
    except json.JSONDecodeError as error:
        raise LedgerError(f"HEAD:{LEDGER_PATH}: invalid JSON: {error}") from None
    if isinstance(data, dict) and isinstance(data.get("rules"), dict):
        data["rules"] = {rule: files for rule, files in data["rules"].items() if rule in rules}
    return parse_ledger(json.dumps(data), rules)


def render_ledger(ledger):
    rules = {rule: dict(sorted(files.items())) for rule, files in sorted(ledger.items())
             if files}
    return json.dumps({"version": LEDGER_VERSION, "rules": rules}, indent=2) + "\n"


def committed_ledger_text(root=ROOT):
    """The ledger in HEAD, or None when HEAD has no ledger yet."""
    spec = f"HEAD:{LEDGER_PATH}"
    exists = subprocess.run(["git", "cat-file", "-e", spec], cwd=root,
                            capture_output=True, check=False)
    if exists.returncode != 0:
        return None
    return subprocess.check_output(["git", "show", spec], cwd=root, text=True)


def compare(ledger, findings, committed=None):
    """Compare findings of the ledgered rules with the recorded counts.

    `committed` is HEAD's ledger. A count above HEAD's must come with a new
    reason, so every raise says why.
    """
    check = LedgerCheck()
    committed = committed or {}
    for rule, recorded in ledger.items():
        by_path = {}
        for finding in findings:
            if finding.rule == rule:
                by_path.setdefault(finding.path, []).append(finding)
        for path in sorted(set(by_path) | set(recorded)):
            actual = len(by_path.get(path, []))
            entry = recorded.get(path)
            allowed = entry["count"] if entry else 0
            if actual > allowed:
                check.errors.extend(by_path[path])
                check.errors.append(Finding(
                    rule, path, 0,
                    f"{actual} findings, ledger allows {allowed}. Fix them. If one must "
                    f"stay, raise the count in {LEDGER_PATH} by hand and say why in reason."))
            elif actual < allowed:
                check.lowered.setdefault(rule, {})[path] = actual
                check.errors.append(Finding(
                    LEDGER_RULE, path, 0,
                    f"{rule} has {actual} findings, ledger records {allowed}. Lower the "
                    "ledger: python3 scripts/hygiene.py --update-ledger"))
            before = committed.get(rule, {}).get(path)
            if entry and entry["count"] > (before["count"] if before else 0) and before \
                    and entry["reason"] == before["reason"]:
                check.errors.append(Finding(
                    LEDGER_RULE, path, 0,
                    f"{rule} count rose from {before['count']} to {entry['count']} with the "
                    "same reason; say why the new findings must stay."))
    return check


def lowered_ledger(ledger, lowered):
    """The ledger with stale counts lowered and empty entries removed."""
    updated = {rule: {path: dict(entry) for path, entry in files.items()}
               for rule, files in ledger.items()}
    for rule, paths in lowered.items():
        for path, actual in paths.items():
            if actual == 0:
                del updated[rule][path]
            else:
                updated[rule][path]["count"] = actual
    return updated
