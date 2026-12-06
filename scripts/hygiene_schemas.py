"""The layout of each kind's history in schemas/ (docs/data-formats.md).

A kind folder `schemas/<kind id>/` holds a schema snapshot per version
(`v1.json` to `vN.json`), a before and after fixture per migration step
(`v1-to-v2.before.json`, `v1-to-v2.after.json`, ...) and `example.json`.
The Rust test `kinds::history_tests` checks the contents against the
registry; this rule checks that no file is missing or stray, so a kind
cannot skip a version, a snapshot or a fixture. An exchange kind has only
its current version, so its folder holds one snapshot and `example.json`.
"""

import json
import re

from hygiene_source import ROOT, Finding

KIND_HISTORY = "kind-history"
SCHEMAS_FOLDER = "schemas"
EXAMPLE = "example.json"
# The start of `EXCHANGE_COMMENT` in crates/steelgum/src/kinds/header.rs.
EXCHANGE_MARK = "exchange:"

_KIND = re.compile(r"steelgum\.[a-z0-9_-]+")
_SNAPSHOT = re.compile(r"v([1-9][0-9]*)\.json")
_FIXTURE = re.compile(r"v([1-9][0-9]*)-to-v([1-9][0-9]*)\.(before|after)\.json")


def schema_files(root=ROOT):
    """Each kind folder name with the names of the files in it."""
    folder = root / SCHEMAS_FOLDER
    if not folder.is_dir():
        return {}
    kinds = {}
    for entry in sorted(folder.iterdir()):
        if entry.is_dir():
            kinds[entry.name] = sorted(item.name for item in entry.iterdir())
        else:
            kinds[entry.name] = None
    return kinds


def exchange_kinds(root=ROOT):
    """The kind folders whose newest snapshot is an exchange kind's schema.

    An exchange kind (`Scope::Exchange` in `kinds/header.rs`) has only its
    current version, so its folder holds one snapshot and the example. Its
    schema carries a `$comment` starting with EXCHANGE_MARK; the Rust
    history test checks that the snapshot equals the registered schema.
    """
    exchange = set()
    for kind, names in schema_files(root).items():
        snapshots = sorted(
            (int(match.group(1)), name)
            for name in names or []
            if (match := _SNAPSHOT.fullmatch(name))
        )
        if not snapshots:
            continue
        path = root / SCHEMAS_FOLDER / kind / snapshots[-1][1]
        try:
            schema = json.loads(path.read_text(encoding="utf-8"))
        except (OSError, ValueError):
            # The Rust history test reports an unreadable snapshot.
            continue
        comment = schema.get("$comment") if isinstance(schema, dict) else None
        if isinstance(comment, str) and comment.startswith(EXCHANGE_MARK):
            exchange.add(kind)
    return exchange


def kind_history(kinds, exchange=frozenset()):
    """Findings for every kind folder whose history is incomplete or stray."""
    for kind, names in sorted(kinds.items()):
        path = f"{SCHEMAS_FOLDER}/{kind}"
        if names is None:
            yield Finding(KIND_HISTORY, path, 0, "schemas/ holds only kind folders")
            continue
        if not _KIND.fullmatch(kind):
            yield Finding(KIND_HISTORY, path, 0,
                          "a kind folder is named by its kind ID, steelgum.NAME")
        if kind in exchange:
            yield from _exchange_history(path, names)
            continue
        versions = set()
        steps = set()
        for name in names:
            snapshot = _SNAPSHOT.fullmatch(name)
            fixture = _FIXTURE.fullmatch(name)
            if snapshot:
                versions.add(int(snapshot.group(1)))
            elif fixture and int(fixture.group(2)) == int(fixture.group(1)) + 1:
                steps.add((int(fixture.group(1)), fixture.group(3)))
            elif name != EXAMPLE:
                yield Finding(KIND_HISTORY, f"{path}/{name}", 0,
                              "not a snapshot, a step fixture or example.json")
        if not versions:
            yield Finding(KIND_HISTORY, path, 0, "has no schema snapshot")
            continue
        current = max(versions)
        for version in range(1, current + 1):
            if version not in versions:
                yield Finding(KIND_HISTORY, path, 0,
                              f"has no snapshot v{version}.json below v{current}.json")
        for start in range(1, current):
            for side in ("before", "after"):
                if (start, side) not in steps:
                    yield Finding(KIND_HISTORY, path, 0,
                                  f"has no v{start}-to-v{start + 1}.{side}.json")
        for start, side in sorted(steps):
            if start >= current:
                yield Finding(KIND_HISTORY, path, 0,
                              f"has v{start}-to-v{start + 1}.{side}.json beyond v{current}.json")
        if EXAMPLE not in names:
            yield Finding(KIND_HISTORY, path, 0, "has no example.json")


def _exchange_history(path, names):
    """An exchange kind's folder: one snapshot, the example, nothing else."""
    snapshots = [name for name in names if _SNAPSHOT.fullmatch(name)]
    for name in names:
        if name != EXAMPLE and name not in snapshots:
            yield Finding(KIND_HISTORY, f"{path}/{name}", 0,
                          "an exchange kind has no migrations, so no step fixtures")
    if len(snapshots) != 1:
        yield Finding(KIND_HISTORY, path, 0,
                      "an exchange kind keeps only the snapshot of its current version")
    if EXAMPLE not in names:
        yield Finding(KIND_HISTORY, path, 0, "has no example.json")
