"""Refresh every Cargo lockfile within the version ranges in Cargo.toml.

    python3 scripts/dependency_refresh.py              update the lockfiles
    python3 scripts/dependency_refresh.py --dry-run    report without writing
    python3 scripts/dependency_refresh.py --body FILE  also write a PR body

Runs `cargo update --verbose` with the pinned toolchain in each workspace,
then prints a Markdown summary to standard output: every crate that
changed, old to new, and every crate cargo held back because a newer
release is outside the allowed range. Held-back crates need a manual
upgrade and are never changed here.
The weekly Dependency refresh workflow uses the summary, cut to GitHub's
size limit, as its pull request body. See docs/release.md.
"""

import argparse
from dataclasses import dataclass
from pathlib import Path
import re
import subprocess
import sys
import tomllib


ROOT = Path(__file__).resolve().parent.parent
# Every Cargo workspace, as verify.py lists them.
WORKSPACES = ("", "apps/door-game-bevy", "apps/steelgum-gpui", "crates/steelgum-bevy")
# GitHub rejects a pull request body over 65,536 characters.
BODY_LIMIT = 60_000

# `cargo update --verbose` lines. A crate cargo moved or added can still be
# behind a newer release, which cargo notes as "(available: vX)".
AVAILABLE = r"(?: \(available: v(?P<available>\S+)\))?\s*$"
UPDATE_LINE = re.compile(r"^\s*(?:Updating|Downgrading) (?P<name>\S+) v(?P<old>\S+) -> v(?P<new>\S+)" + AVAILABLE)
ADDED_LINE = re.compile(r"^\s*Adding (?P<name>\S+) v(?P<new>\S+)" + AVAILABLE)
REMOVED_LINE = re.compile(r"^\s*Removing (?P<name>\S+) v(?P<old>\S+)\s*$")
UNCHANGED_LINE = re.compile(r"^\s*Unchanged (?P<name>\S+) v(?P<new>\S+)" + AVAILABLE)


class RefreshError(RuntimeError):
    """A lockfile or cargo's output could not be read."""


@dataclass(frozen=True, order=True)
class Change:
    """One crate version leaving or entering a lockfile. `None` marks an
    added (old) or removed (new) crate."""

    name: str
    old: str | None
    new: str | None


@dataclass(frozen=True, order=True)
class HeldBack:
    name: str
    locked: str
    available: str


def toolchain():
    """The pinned Rust version. rust-toolchain.toml owns it."""
    path = ROOT / "rust-toolchain.toml"
    with path.open("rb") as file:
        channel = tomllib.load(file).get("toolchain", {}).get("channel")
    if not channel:
        raise RefreshError(f"{path} has no [toolchain] channel.")
    return channel


def version_key(version):
    core, _, pre = version.partition("+")[0].partition("-")
    numbers = tuple(int(part) for part in core.split("."))
    # A pre-release sorts before its release.
    return numbers, pre == "", pre


def compatible(version):
    """Cargo's caret range: versions sharing this key are semver-compatible."""
    major, minor, patch = version_key(version)[0][:3]
    if major:
        return (major,)
    return (0, minor) if minor else (0, 0, patch)


def lock_versions(text, path):
    """Crate name to the set of locked versions, from Cargo.lock text."""
    try:
        packages = tomllib.loads(text).get("package", [])
    except tomllib.TOMLDecodeError as error:
        raise RefreshError(f"{path} is not valid TOML: {error}") from error
    versions = {}
    for package in packages:
        if "name" not in package or "version" not in package:
            raise RefreshError(f"{path} has a package without a name or version: {package}")
        versions.setdefault(package["name"], set()).add(package["version"])
    return versions


def diff_locks(old, new):
    """Changes between two `lock_versions` maps. A removed and an added version
    of one crate in the same compatibility range count as one update; any
    other unmatched version is reported as added or removed."""
    changes = []
    for name in sorted(old.keys() | new.keys()):
        removed = sorted(old.get(name, set()) - new.get(name, set()), key=version_key)
        added = sorted(new.get(name, set()) - old.get(name, set()), key=version_key)
        for version in list(removed):
            match = next((candidate for candidate in added
                          if compatible(candidate) == compatible(version)), None)
            if match is not None:
                changes.append(Change(name, version, match))
                removed.remove(version)
                added.remove(match)
        # Pair what is left in version order, so a crate that moved to a new
        # major version still reads as one update.
        while removed and added:
            changes.append(Change(name, removed.pop(0), added.pop(0)))
        changes.extend(Change(name, version, None) for version in removed)
        changes.extend(Change(name, None, version) for version in added)
    return sorted(changes)


def parse_cargo_output(text):
    """Changes and held-back crates from `cargo update --verbose` output."""
    changes, held = [], []
    for line in text.splitlines():
        match = (UPDATE_LINE.match(line) or ADDED_LINE.match(line)
                 or REMOVED_LINE.match(line) or UNCHANGED_LINE.match(line))
        if match is None:
            continue
        fields = match.groupdict()
        if match.re is not UNCHANGED_LINE:
            changes.append(Change(fields["name"], fields.get("old"), fields.get("new")))
        if fields.get("available"):
            held.append(HeldBack(fields["name"], fields["new"], fields["available"]))
    return sorted(changes), sorted(held)


def merge(per_workspace):
    """Map each item to the workspaces it appears in, keeping item order."""
    merged = {}
    for workspace, items in per_workspace:
        for item in items:
            merged.setdefault(item, []).append(workspace or "root")
    return sorted(merged.items())


def held_reason(item):
    if compatible(item.locked) != compatible(item.available):
        return "semver-incompatible"
    return "pinned or needs a newer Rust"


def table(header, rows):
    lines = ["| " + " | ".join(header) + " |", "|" + "---|" * len(header)]
    lines.extend("| " + " | ".join(row) + " |" for row in rows)
    return lines


def summary(changes, held, rust):
    """Markdown summary. `changes` and `held` come from `merge`."""
    lines = [
        "## Weekly dependency refresh",
        "",
        f"`cargo update` with Rust {rust} in the root, `apps/door-game-bevy`, "
        "`apps/steelgum-gpui` and `crates/steelgum-bevy` workspaces, within the "
        "version ranges in each `Cargo.toml`.",
        "",
        f"### Changed crates ({len(changes)})",
        "",
    ]
    if changes:
        lines += table(["Crate", "Old", "New", "Workspaces"], [
            (f"`{item.name}`", item.old or "(added)", item.new or "(removed)",
             ", ".join(workspaces)) for item, workspaces in changes])
    else:
        lines.append("No lockfile changes.")
    lines += [
        "",
        f"### Needs a manual upgrade ({len(held)})",
        "",
        "Cargo kept these at the locked version because the newer release is "
        "outside a `Cargo.toml` range, is pinned, or needs a newer Rust. A "
        "transitive crate moves when the crates that depend on it upgrade. This "
        "pull request does not change them.",
        "",
    ]
    if held:
        lines += table(["Crate", "Locked", "Available", "Reason", "Workspaces"], [
            (f"`{item.name}`", item.locked, item.available, held_reason(item),
             ", ".join(workspaces)) for item, workspaces in held])
    else:
        lines.append("None.")
    return "\n".join(lines) + "\n"


def truncate(text, limit=BODY_LIMIT):
    if len(text) <= limit:
        return text
    note = ("\n\n_Summary truncated. The full list is in the workflow run's job "
            "summary and in `python3 scripts/dependency_refresh.py --dry-run`._\n")
    cut = text.rfind("\n", 0, limit - len(note))
    return text[:cut] + note


def refresh(workspace, rust, dry_run):
    manifest = ROOT / workspace / "Cargo.toml"
    lockfile = ROOT / workspace / "Cargo.lock"
    before = lock_versions(lockfile.read_text(encoding="utf-8"), lockfile)
    command = ["cargo", f"+{rust}", "update", "--verbose",
               "--manifest-path", manifest.relative_to(ROOT).as_posix()]
    if dry_run:
        command.append("--dry-run")
    print(f"+ {' '.join(command)}", file=sys.stderr, flush=True)
    result = subprocess.run(command, cwd=ROOT, capture_output=True, text=True)
    sys.stderr.write(result.stderr)
    if result.returncode:
        raise subprocess.CalledProcessError(result.returncode, command)
    reported, held = parse_cargo_output(result.stderr)
    if dry_run:
        return reported, held
    after = lock_versions(lockfile.read_text(encoding="utf-8"), lockfile)
    return diff_locks(before, after), held


def main():
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--dry-run", action="store_true",
                        help="Report available updates without writing any lockfile.")
    parser.add_argument("--body", type=Path,
                        help="Also write the summary, cut to fit a pull request body, to this file.")
    args = parser.parse_args()

    rust = toolchain()
    changes, held = [], []
    for workspace in WORKSPACES:
        changed, kept = refresh(workspace, rust, args.dry_run)
        changes.append((workspace, changed))
        held.append((workspace, kept))
    text = summary(merge(changes), merge(held), rust)
    sys.stdout.write(text)
    if args.body:
        args.body.write_text(truncate(text), encoding="utf-8")


if __name__ == "__main__":
    try:
        main()
    except subprocess.CalledProcessError as error:
        sys.exit(error.returncode)
    except (OSError, RefreshError) as error:
        print(f"Could not refresh dependencies: {error}", file=sys.stderr)
        sys.exit(1)
