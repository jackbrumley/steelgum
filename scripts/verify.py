"""Run the same verification commands locally and in CI."""

import argparse
import os
from pathlib import Path
import shutil
import subprocess
import sys


ROOT = Path(__file__).resolve().parent.parent
RENDERER = ROOT / "apps/door-game-bevy"
DESKTOP = ROOT / "apps/steelgum-gpui"
BEVY_CRATE = ROOT / "crates/steelgum-bevy"
# Every Cargo workspace: the headless root and the three graphics workspaces.
WORKSPACES = (ROOT, RENDERER, DESKTOP, BEVY_CRATE)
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


def workspace_checks(directory, lock_flags):
    yield directory, ["cargo", "fmt", "--all", "--check"]
    yield directory, [
        "cargo", "clippy", "--workspace", *lock_flags,
        "--all-targets", "--", "-D", "warnings",
    ]
    yield directory, ["cargo", "test", "--workspace", *lock_flags]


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


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--headless-only", action="store_true", help="Skip the desktop and Bevy builds.")
    parser.add_argument("--offline", action="store_true", help="Use cached Cargo dependencies.")
    args = parser.parse_args()

    env = os.environ.copy()
    if args.offline:
        env["CARGO_NET_OFFLINE"] = "true"

    require_dependency_tools()
    checks = [
        (ROOT, [sys.executable, "-m", "unittest", "discover", "-s", "scripts",
                "-p", "test_hygiene*.py"]),
        (ROOT, [sys.executable, "scripts/hygiene.py"]),
        (ROOT, [sys.executable, "-m", "unittest", "discover", "-s", "scripts",
                "-p", "test_game_audit*.py"]),
        (ROOT, [sys.executable, "-m", "unittest", "discover", "-s", "scripts",
                "-p", "test_dependency_refresh.py"]),
        *dependency_checks(args.offline),
        *workspace_checks(ROOT, ["--locked"]),
        (ROOT, ["cargo", "run", "--locked", "-p", "door-game", "--", "--demo"]),
    ]
    if not args.headless_only:
        checks.insert(2, (ROOT, ["cargo", "dev", "--build-only"]))
        checks.extend(workspace_checks(RENDERER, []))
        checks.extend(workspace_checks(DESKTOP, ["--locked"]))
        checks.extend(bevy_feature_checks())

    for directory, command in checks:
        print(f"+ [{directory.relative_to(ROOT)}] {' '.join(command)}", flush=True)
        subprocess.run(command, cwd=directory, env=env, check=True)

    scope = "Headless verification" if args.headless_only else "Verification"
    print(f"{scope} passed.")
    if not args.headless_only:
        record_verified_commit()


if __name__ == "__main__":
    try:
        main()
    except subprocess.CalledProcessError as error:
        sys.exit(error.returncode)
    except (OSError, MissingTool) as error:
        print(f"Could not run verification: {error}", file=sys.stderr)
        sys.exit(1)
