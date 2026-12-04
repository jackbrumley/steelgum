"""Use the repository's Git hooks in .githooks (the pre-push verification).

    python3 scripts/install_hooks.py

Git for Windows runs the same sh hooks through its bundled shell.
"""

from pathlib import Path
import subprocess
import sys


ROOT = Path(__file__).resolve().parent.parent
HOOKS = ".githooks"


def main():
    hook = ROOT / HOOKS / "pre-push"
    if not hook.is_file():
        print(f"Could not install hooks: {hook} is missing.", file=sys.stderr)
        return 1
    subprocess.run(["git", "config", "core.hooksPath", HOOKS], cwd=ROOT, check=True)
    configured = subprocess.check_output(
        ["git", "config", "--get", "core.hooksPath"], cwd=ROOT, text=True).strip()
    print(f"Git hooks now run from {configured}. Pushes to dev and main run scripts/verify.py.")
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (OSError, subprocess.CalledProcessError) as error:
        print(f"Could not install hooks: {error}", file=sys.stderr)
        sys.exit(1)
