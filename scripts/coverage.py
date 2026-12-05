"""Measure line coverage per crate and hold it to the coverage ledger.

    python3 scripts/coverage.py                    measure every workspace, check the ledger
    python3 scripts/coverage.py --workspace .      measure one workspace (repeatable)
    python3 scripts/coverage.py --update-ledger    raise risen crates and add new ones

`scripts/coverage_ledger.json` records each crate's line coverage, in
percent, and the workspace that measures it. Coverage may only rise:

- A crate more than TOLERANCE points below its recorded coverage fails. Add
  tests. `--update-ledger` never lowers a crate.
- A crate more than TOLERANCE points above its recorded coverage also fails,
  so the ledger keeps up with the tests. `--update-ledger` raises it.
- A crate the ledger lacks fails. `--update-ledger` adds it.
- A recorded crate its workspace no longer has fails. Remove its entry by hand.

Each workspace runs `cargo llvm-cov` once, with the flags verify.py tests it
with. A crate's coverage counts only the files under its own folder, measured
by its own workspace's tests: files of path dependencies from another
workspace belong to that workspace's crates.
"""

import argparse
from dataclasses import dataclass, field
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import time

from verify import BEVY_CRATE, DESKTOP, RENDERER, ROOT


LEDGER_PATH = ROOT / "scripts/coverage_ledger.json"
LEDGER_VERSION = 1
# Percentage points a crate may move before the check fails. Tests that take
# timing-dependent branches (thread scheduling, retries, timeouts) cover a few
# lines more or less from run to run. 0.1 points is 10 lines of a
# 10,000-line crate: it absorbs that noise, and an untested addition of any
# size still shows.
TOLERANCE = 0.1
# Each workspace and the `cargo llvm-cov` flags that match its verify.py tests.
# cargo-llvm-cov leaves out files under any `examples/` folder unless told
# otherwise, and the root workspace's door-game crate lives in one.
WORKSPACE_FLAGS = {
    ROOT: ("--workspace", "--locked", "--include-examples"),
    RENDERER: ("--workspace",),
    DESKTOP: ("--workspace", "--locked"),
    BEVY_CRATE: ("--all-features",),
}


class LedgerError(ValueError):
    """The coverage ledger file is malformed."""


class ReportError(ValueError):
    """A coverage report or workspace layout cannot be attributed to crates."""


@dataclass
class LedgerCheck:
    errors: list = field(default_factory=list)
    # Crates --update-ledger may write: new crates and risen ones.
    raised: dict = field(default_factory=dict)


def workspace_label(directory):
    return directory.relative_to(ROOT).as_posix() or "."


def _expect(condition, message):
    if not condition:
        raise LedgerError(f"{LEDGER_PATH.relative_to(ROOT).as_posix()}: {message}")


def parse_ledger(text):
    """Validate the ledger JSON and return {crate: {"workspace", "lines"}}."""
    try:
        data = json.loads(text)
    except json.JSONDecodeError as error:
        raise LedgerError(f"{LEDGER_PATH.name}: invalid JSON: {error}") from None
    _expect(isinstance(data, dict) and set(data) == {"version", "crates"},
            "must be an object with exactly version and crates.")
    _expect(data["version"] == LEDGER_VERSION, f"version must be {LEDGER_VERSION}.")
    _expect(isinstance(data["crates"], dict), "crates must be an object.")
    for name, entry in data["crates"].items():
        where = f"crates.{name}"
        _expect(isinstance(entry, dict) and set(entry) == {"workspace", "lines"},
                f"{where} must have exactly workspace and lines.")
        _expect(isinstance(entry["workspace"], str) and entry["workspace"].strip(),
                f"{where}.workspace must be a workspace folder.")
        lines = entry["lines"]
        _expect(type(lines) in (int, float) and 0 <= lines <= 100,
                f"{where}.lines must be a percentage from 0 to 100.")
    return {name: dict(entry) for name, entry in data["crates"].items()}


def render_ledger(ledger):
    crates = {name: {"workspace": entry["workspace"], "lines": entry["lines"]}
              for name, entry in sorted(ledger.items())}
    return json.dumps({"version": LEDGER_VERSION, "crates": crates}, indent=2) + "\n"


def crate_coverage(report, packages):
    """Line coverage per crate from an `llvm-cov export` JSON report.

    `packages` maps each workspace member's name to its folder. A file
    belongs to the member with the deepest folder that contains it; files
    under no member come from another workspace and are left out.
    Returns {crate: percent}, rounded to two places.
    """
    counts = {name: [0, 0] for name in packages}
    folders = sorted(packages.items(), key=lambda item: len(item[1].parts), reverse=True)
    for data in report.get("data", []):
        for entry in data.get("files", []):
            path = Path(entry["filename"])
            owner = next((name for name, folder in folders if path.is_relative_to(folder)), None)
            if owner is None:
                continue
            lines = entry["summary"]["lines"]
            counts[owner][0] += lines["covered"]
            counts[owner][1] += lines["count"]
    empty = sorted(name for name, (_, total) in counts.items() if total == 0)
    if empty:
        raise ReportError(
            f"no instrumented lines for {', '.join(empty)}. A crate without tests or "
            "code under its folder cannot be measured; check the report covers it.")
    return {name: round(100 * covered / total, 2) for name, (covered, total) in counts.items()}


def compare(ledger, measured, workspaces):
    """Compare measured coverage with the ledger.

    `measured` is {crate: (workspace, percent)} for the measured
    `workspaces`; recorded crates of other workspaces are not checked.
    """
    check = LedgerCheck()
    update = "python3 scripts/coverage.py --update-ledger"
    for name, (workspace, lines) in sorted(measured.items()):
        entry = ledger.get(name)
        if entry is None:
            check.raised[name] = {"workspace": workspace, "lines": lines}
            check.errors.append(f"{name}: new crate at {lines:.2f}%. Add it: {update}")
            continue
        if entry["workspace"] != workspace:
            check.errors.append(
                f"{name}: recorded under workspace {entry['workspace']}, measured in "
                f"{workspace}. Fix its workspace in the ledger by hand.")
            continue
        change = round(lines - entry["lines"], 2)
        if change < -TOLERANCE:
            check.errors.append(
                f"{name}: line coverage fell from {entry['lines']:.2f}% to {lines:.2f}%. "
                "Add tests for the new or changed code.")
        elif change > TOLERANCE:
            check.raised[name] = {"workspace": workspace, "lines": lines}
            check.errors.append(
                f"{name}: line coverage rose from {entry['lines']:.2f}% to {lines:.2f}%. "
                f"Raise the ledger: {update}")
    for name, entry in sorted(ledger.items()):
        if entry["workspace"] in workspaces and name not in measured:
            check.errors.append(
                f"{name}: recorded, but workspace {entry['workspace']} has no such crate. "
                "Remove its entry by hand.")
    return check


def raised_ledger(ledger, raised):
    """The ledger with risen crates raised and new crates added. Never lowers."""
    updated = {name: dict(entry) for name, entry in ledger.items()}
    for name, entry in raised.items():
        current = updated.get(name)
        if current is None or entry["lines"] > current["lines"]:
            updated[name] = dict(entry)
    return updated


def workspace_packages(directory):
    """{member name: member folder} for the Cargo workspace in `directory`."""
    metadata = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--format-version", "1", "--no-deps"],
        cwd=directory, text=True))
    members = set(metadata["workspace_members"])
    return {package["name"]: Path(package["manifest_path"]).resolve().parent
            for package in metadata["packages"] if package["id"] in members}


def measure(directory):
    """Run the workspace's tests under `cargo llvm-cov` and return {crate: percent}."""
    with tempfile.TemporaryDirectory() as scratch:
        report_path = Path(scratch) / "coverage.json"
        command = ["cargo", "llvm-cov", *WORKSPACE_FLAGS[directory],
                   "--json", "--summary-only", "--output-path", str(report_path)]
        print(f"+ [{workspace_label(directory)}] {' '.join(command[:-1])} REPORT", flush=True)
        subprocess.run(command, cwd=directory, check=True)
        report = json.loads(report_path.read_text(encoding="utf-8"))
    return crate_coverage(report, workspace_packages(directory))


def selected_workspaces(labels):
    by_label = {workspace_label(directory): directory for directory in WORKSPACE_FLAGS}
    unknown = sorted(set(labels) - set(by_label))
    if unknown:
        raise ReportError(f"unknown workspace {', '.join(unknown)}; choose from "
                          f"{', '.join(sorted(by_label))}.")
    return [by_label[label] for label in labels] if labels else list(WORKSPACE_FLAGS)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--workspace", action="append", default=[], metavar="FOLDER",
                        help="Measure only this workspace, relative to the repository.")
    parser.add_argument("--update-ledger", action="store_true",
                        help="Raise risen crates and add new ones. Never lowers.")
    args = parser.parse_args(argv)

    ledger = parse_ledger(LEDGER_PATH.read_text(encoding="utf-8"))
    workspaces = selected_workspaces(args.workspace)
    labels = {workspace_label(directory) for directory in workspaces}
    measured = {}
    started = time.monotonic()
    for directory in workspaces:
        workspace_started = time.monotonic()
        for name, lines in measure(directory).items():
            measured[name] = (workspace_label(directory), lines)
            print(f"  {name}: {lines:.2f}% of lines", flush=True)
        print(f"  {workspace_label(directory)} measured in "
              f"{time.monotonic() - workspace_started:.0f} s", flush=True)
    print(f"Coverage measured in {time.monotonic() - started:.0f} s.")

    check = compare(ledger, measured, labels)
    if args.update_ledger and check.raised:
        LEDGER_PATH.write_text(render_ledger(raised_ledger(ledger, check.raised)),
                               encoding="utf-8")
        print(f"Raised or added {', '.join(sorted(check.raised))} in "
              f"{LEDGER_PATH.relative_to(ROOT).as_posix()}.")
        check = compare(raised_ledger(ledger, check.raised), measured, labels)
    for error in check.errors:
        print(f"coverage-ledger: {error}")
    if check.errors:
        return 1
    print("Coverage matches the ledger.")
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except subprocess.CalledProcessError as error:
        sys.exit(error.returncode)
    except (OSError, LedgerError, ReportError) as error:
        print(f"Could not check coverage: {error}", file=sys.stderr)
        sys.exit(1)
