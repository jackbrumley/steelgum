"""Run the same verification commands locally and in CI."""

import argparse
import os
from pathlib import Path
import subprocess
import sys


ROOT = Path(__file__).resolve().parent.parent
RENDERER = ROOT / "apps/door-game-bevy"
DESKTOP = ROOT / "apps/steelgum-gpui"
BEVY_CRATE = ROOT / "crates/steelgum-bevy"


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


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--headless-only", action="store_true", help="Skip the desktop and Bevy builds.")
    parser.add_argument("--offline", action="store_true", help="Use cached Cargo dependencies.")
    args = parser.parse_args()

    env = os.environ.copy()
    if args.offline:
        env["CARGO_NET_OFFLINE"] = "true"

    checks = [
        (ROOT, [sys.executable, "-m", "unittest", "discover", "-s", "scripts",
                "-p", "test_hygiene*.py"]),
        (ROOT, [sys.executable, "scripts/hygiene.py"]),
        (ROOT, [sys.executable, "-m", "unittest", "discover", "-s", "scripts",
                "-p", "test_game_audit*.py"]),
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


if __name__ == "__main__":
    try:
        main()
    except subprocess.CalledProcessError as error:
        sys.exit(error.returncode)
    except OSError as error:
        print(f"Could not run verification: {error}", file=sys.stderr)
        sys.exit(1)
