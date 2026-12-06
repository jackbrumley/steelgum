"""The versions of a game's code ledger, `steelgum-game-ledger.json`.

The ledger is the authored kind `steelgum.game-ledger` (docs/data-formats.md).
This module owns its header, its versions and its migration steps; the game
audit (`game_audit_ledger.py`) owns what a current ledger holds and checks it.

Versions 1 and 2 stored `version` without `kind`; version 3 starts with the
full header. Loading refuses any version but the current one: an older ledger
names `steelgum --upgrade-project`, which alone runs `upgrade`. Each migration
step has a before and an after fixture in `schemas/steelgum.game-ledger/`,
which the tests check.

It uses the standard library alone and imports no other script, because the
Steelgum binary carries this file inside it and runs it with
`python3 -I - --upgrade LEDGER`, reading it from standard input. An installed
Steelgum has no checkout to find the script in.
"""

import json
from pathlib import Path
import sys


LEDGER_KIND = "steelgum.game-ledger"
LEDGER_VERSION = 3
# The last version that stored `version` without `kind`.
UNHEADED_THROUGH = 2
UPGRADE_COMMAND = "steelgum --upgrade-project"


class LedgerError(ValueError):
    """The ledger file is malformed."""


def expect(condition, message):
    if not condition:
        raise LedgerError(message)


def stored_version(ledger):
    """Return the version a ledger stores, read from its header."""
    expect(isinstance(ledger, dict), "The ledger must be an object.")
    version = ledger.get("version")
    expect(type(version) is int and version >= 1,
           'The ledger needs a top-level whole-number "version" from 1. '
           "Steelgum never assumes one.")
    if "kind" in ledger:
        expect(ledger["kind"] == LEDGER_KIND,
               f"The ledger's kind must be {LEDGER_KIND!r}, not {ledger['kind']!r}.")
        expect(version > UNHEADED_THROUGH,
               f'Version {version} ledgers have no "kind" field; remove it or raise the '
               f"version.")
    else:
        expect(version <= UNHEADED_THROUGH,
               f'The ledger needs a top-level "kind": "{LEDGER_KIND}". If an older '
               f"Steelgum wrote it, run `{UPGRADE_COMMAND}`.")
    return version


def _newer(version):
    return (f"The ledger is {LEDGER_KIND} version {version}, newer than this Steelgum "
            f"reads ({LEDGER_VERSION}). Update Steelgum.")


def require_current(ledger):
    """Raise LedgerError unless the ledger is at the current version."""
    version = stored_version(ledger)
    expect(version <= LEDGER_VERSION, _newer(version))
    expect(version == LEDGER_VERSION,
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
    expect(stored_version(ledger) == start, f"The ledger is not version {start}.")
    return STEPS[start](ledger)


def upgrade(ledger):
    """Return the ledger raised to the current version, unchecked and unwritten.

    Only the project upgrade calls this; loading never upgrades.
    """
    version = stored_version(ledger)
    expect(version <= LEDGER_VERSION, _newer(version))
    for start in range(version, LEDGER_VERSION):
        ledger = step(ledger, start)
    return ledger


def main(argv=None):
    """`--upgrade LEDGER`: print the ledger raised to the current version as
    JSON, `{"from": N, "to": M, "ledger": ...}`.

    Only `steelgum --upgrade-project` runs it. It writes nothing: the
    project upgrade writes the result with every other file in one batch.
    """
    arguments = sys.argv[1:] if argv is None else argv
    if len(arguments) != 2 or arguments[0] != "--upgrade":
        print("Usage: game_ledger_versions.py --upgrade LEDGER", file=sys.stderr)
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
