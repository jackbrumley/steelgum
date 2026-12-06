"""Run the same verification commands locally and in CI."""

import argparse
import contextlib
import os
from pathlib import Path
import shutil
import subprocess
import sys
import time

import verify_changed
import verify_slots


ROOT = Path(__file__).resolve().parent.parent
RENDERER = ROOT / "apps/door-game-bevy"
DESKTOP = ROOT / "apps/steelgum-gpui"
BEVY_CRATE = ROOT / "crates/steelgum-bevy"
# Every Cargo workspace: the headless root and the three graphics workspaces.
WORKSPACES = (ROOT, RENDERER, DESKTOP, BEVY_CRATE)
DEMO_CHECK = (ROOT, ["cargo", "run", "--locked", "-p", "door-game", "--", "--demo"])
DESKTOP_BUILD_CHECK = (ROOT, ["cargo", "dev", "--build-only"])
# Cargo subcommands verify.py needs, and the crate that installs each one.
DEPENDENCY_TOOLS = {"deny": "cargo-deny", "machete": "cargo-machete"}


class MissingTool(RuntimeError):
    """A Cargo subcommand the checks need is not installed."""


def require_dependency_tools():
    missing = [package for package in DEPENDENCY_TOOLS.values() if shutil.which(package) is None]
    if missing:
        raise MissingTool(
            f"{', '.join(missing)} not found. Install with: "
            f"cargo install --locked {' '.join(missing)}")


def dependency_checks(offline):
    """Licences, advisories, bans and sources, then unused dependencies. Neither
    tool builds anything, so they cover the graphics workspaces in every mode."""
    network = ["--offline"] if offline else []
    for workspace in WORKSPACES:
        yield ROOT, [
            "cargo", "deny", "--manifest-path", (workspace / "Cargo.toml").as_posix(),
            "--locked", *network, "--config", "deny.toml", "check", "--hide-inclusion-graph",
        ]
    # cargo-machete checks every manifest below the directory, so one run
    # covers all the workspaces.
    yield ROOT, ["cargo", "machete"]


def bevy_feature_checks():
    """steelgum-bevy stays outside the headless workspace. Check it on its own, with
    every feature enabled together."""
    yield BEVY_CRATE, ["cargo", "fmt", "--check"]
    yield BEVY_CRATE, [
        "cargo", "clippy", "--all-features", "--all-targets", "--", "-D", "warnings",
    ]
    yield BEVY_CRATE, ["cargo", "test", "--all-features"]


def workspace_checks(directory, lock_flags, packages=None):
    """Check the whole workspace, or only `packages` when it names some."""
    selection = [f"--package={name}" for name in packages] if packages else None
    yield directory, ["cargo", "fmt", *(selection or ["--all"]), "--check"]
    yield directory, [
        "cargo", "clippy", *(selection or ["--workspace"]), *lock_flags,
        "--all-targets", "--", "-D", "warnings",
    ]
    yield directory, ["cargo", "test", *(selection or ["--workspace"]), *lock_flags]


def changed_checks(full_checks, base, offline, headless_only):
    """The checks for the files changed since `base`: every Python check from
    the full run, then only the Cargo checks those files can affect."""
    base = base or verify_changed.default_base(ROOT)
    plan = verify_changed.plan_for(ROOT, base, WORKSPACES)
    print(f"Checking the changes since {base}.", flush=True)
    checks = [check for check in full_checks if check[1][0] == sys.executable]
    if plan.dependency_checks:
        checks.extend(dependency_checks(offline))
    lock_flags = {ROOT: ["--locked"], RENDERER: [], DESKTOP: ["--locked"]}
    for workspace in WORKSPACES:
        if headless_only and workspace != ROOT:
            continue
        key = verify_changed.normalise(workspace.relative_to(ROOT).as_posix())
        selection = plan.workspaces.get(key)
        if selection is None:
            continue
        if workspace == BEVY_CRATE:
            checks.extend(bevy_feature_checks())
            continue
        packages = None if selection == verify_changed.ALL else selection
        checks.extend(workspace_checks(workspace, lock_flags[workspace], packages))
    if plan.demo:
        checks.append(DEMO_CHECK)
    if plan.desktop_build and not headless_only:
        checks.append(DESKTOP_BUILD_CHECK)
    return checks


def game_checks(games):
    """`cargo dev verify-game` for each game folder, built from this checkout,
    so each game is checked against it. `cargo dev land` passes the paired
    games it checked out beside the candidate."""
    for game in games:
        yield ROOT, ["cargo", "run", "--locked", "-p", "steelgum-dev", "--",
                     "verify-game", str(Path(game).resolve())]


def run_checks(checks, env, log):
    """Run each check, stopping at the first failure. With a log, the checks'
    output goes to the log and the terminal shows only progress and each
    check's time."""
    for directory, command in checks:
        line = f"+ [{directory.relative_to(ROOT)}] {' '.join(command)}"
        print(line, flush=True)
        if log is not None:
            log.write(line + "\n")
            log.flush()
        started = time.monotonic()
        try:
            subprocess.run(command, cwd=directory, env=env, check=True,
                           stdout=log, stderr=subprocess.STDOUT if log else None)
        except subprocess.CalledProcessError:
            if log is not None:
                print(f"Failed. The full output is in {log.name}", file=sys.stderr)
            raise
        took = f"  took {time.monotonic() - started:.0f} s"
        print(took, flush=True)
        if log is not None:
            log.write(took + "\n")


def open_log(path):
    """A new log file. An existing file is refused, so two runs never share one."""
    if path is None:
        return None
    path = Path(path).resolve()
    path.parent.mkdir(parents=True, exist_ok=True)
    return path.open("x", encoding="utf-8")


def coverage_checks(headless_only):
    """Line coverage per crate against scripts/coverage_ledger.json. Opt-in: it
    builds and tests every workspace again with instrumentation."""
    workspaces = ["--workspace", "."] if headless_only else []
    yield ROOT, [sys.executable, "scripts/coverage.py", *workspaces]


def git(*args):
    return subprocess.check_output(["git", *args], cwd=ROOT, text=True).strip()


def record_verified_commit():
    """Let the pre-push hook skip a commit that passed. Only a full run of a
    commit without tracked changes counts, so the record matches the commit."""
    if git("status", "--porcelain", "--untracked-files=no"):
        print("Tracked files have changes, so this run is not recorded for the pre-push hook.")
        return
    commit = git("rev-parse", "HEAD")
    record = Path(git("rev-parse", "--path-format=absolute", "--git-common-dir")) / "verify-passed"
    with record.open("a", encoding="utf-8") as passed:
        passed.write(commit + "\n")


def slot_count_argument(text):
    try:
        return verify_slots.parse_slot_count(text, "--slots")
    except verify_slots.SlotError as error:
        raise argparse.ArgumentTypeError(str(error)) from error


def machine_slot_count(args):
    """How many runs may build at once, or None for CI, whose runners do not
    share a machine. Checked before anything runs, so a bad value fails fast."""
    if args.no_slot:
        verify_slots.require_ci_for_no_slot(os.environ)
        return None
    return verify_slots.slot_count(args.slots, os.environ)


def machine_slot(count):
    """Every run that builds holds one of the machine-wide slots, so parallel
    sessions cannot exhaust memory."""
    if count is None:
        return contextlib.nullcontext()
    return verify_slots.held_slot(count)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--headless-only", action="store_true", help="Skip the desktop and Bevy builds.")
    parser.add_argument("--offline", action="store_true", help="Use cached Cargo dependencies.")
    parser.add_argument(
        "--changed", nargs="?", const="", metavar="BASE",
        help="Check only what the changes since BASE (default: the merge base with dev) "
             "can affect. Hygiene always runs.")
    parser.add_argument(
        "--log", metavar="PATH",
        help="Write the checks' output to PATH, a new file, and show only progress.")
    slots = parser.add_mutually_exclusive_group()
    slots.add_argument(
        "--slots", type=slot_count_argument, metavar="N",
        help=f"Runs allowed at once on this machine (default {verify_slots.DEFAULT_SLOTS}, "
             f"or ${verify_slots.SLOTS_VARIABLE}).")
    slots.add_argument(
        "--no-slot", action="store_true",
        help="Skip the machine-wide limit. Only for CI, where runners do not share a machine.")
    parser.add_argument(
        "--game", action="append", default=[], metavar="FOLDER",
        help="Also run `cargo dev verify-game FOLDER` against this checkout. Repeatable.")
    parser.add_argument("--coverage", action="store_true",
                        help="Also check line coverage per crate against its ledger (slow).")
    args = parser.parse_args()
    slot_count = machine_slot_count(args)

    env = os.environ.copy()
    if args.offline:
        env["CARGO_NET_OFFLINE"] = "true"

    require_dependency_tools()
    checks = [
        (ROOT, [sys.executable, "-m", "unittest", "discover", "-s", "scripts",
                "-p", "test_hygiene*.py"]),
        (ROOT, [sys.executable, "-m", "unittest", "discover", "-s", "scripts",
                "-p", "test_registry*.py"]),
        (ROOT, [sys.executable, "scripts/hygiene.py"]),
        (ROOT, [sys.executable, "-m", "unittest", "discover", "-s", "scripts",
                "-p", "test_game_audit*.py"]),
        (ROOT, [sys.executable, "-m", "unittest", "discover", "-s", "scripts",
                "-p", "test_dependency_refresh.py"]),
        (ROOT, [sys.executable, "-m", "unittest", "discover", "-s", "scripts",
                "-p", "test_verify_changed.py"]),
        (ROOT, [sys.executable, "-m", "unittest", "discover", "-s", "scripts",
                "-p", "test_verify_slots.py"]),
        (ROOT, [sys.executable, "-m", "unittest", "discover", "-s", "scripts",
                "-p", "test_coverage*.py"]),
        *dependency_checks(args.offline),
        *workspace_checks(ROOT, ["--locked"]),
        DEMO_CHECK,
    ]
    if not args.headless_only:
        checks.insert(2, DESKTOP_BUILD_CHECK)
        checks.extend(workspace_checks(RENDERER, []))
        checks.extend(workspace_checks(DESKTOP, ["--locked"]))
        checks.extend(bevy_feature_checks())
    if args.coverage:
        checks.extend(coverage_checks(args.headless_only))

    if args.changed is not None:
        checks = changed_checks(checks, args.changed, args.offline, args.headless_only)
    checks.extend(game_checks(args.game))

    log = open_log(args.log)
    try:
        with machine_slot(slot_count):
            run_checks(checks, env, log)
    finally:
        if log is not None:
            log.close()

    if args.changed is not None:
        print("Verification of the changed packages passed. Landing still runs the full check.")
        return
    scope = "Headless verification" if args.headless_only else "Verification"
    print(f"{scope} passed.")
    if not args.headless_only:
        record_verified_commit()


if __name__ == "__main__":
    try:
        main()
    except subprocess.CalledProcessError as error:
        sys.exit(error.returncode)
    except (OSError, MissingTool, verify_slots.SlotError) as error:
        print(f"Could not run verification: {error}", file=sys.stderr)
        sys.exit(1)
    except KeyboardInterrupt:
        print("Verification interrupted.", file=sys.stderr)
        sys.exit(130)
