"""The layout of each kind's history in schemas/ (docs/data-formats.md).

A kind folder `schemas/<kind id>/` holds a schema snapshot per version
(`v1.json` to `vN.json`), a before and after fixture per migration step
(`v1-to-v2.before.json`, `v1-to-v2.after.json`, ...) and `example.json`.
The Rust test `kinds::history_tests` checks the contents against the
registry; this rule checks that no file is missing or stray, so a kind
cannot skip a version, a snapshot or a fixture.
"""

import re

from hygiene_source import ROOT, Finding

KIND_HISTORY = "kind-history"
SCHEMAS_FOLDER = "schemas"
EXAMPLE = "example.json"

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


def kind_history(kinds):
    """Findings for every kind folder whose history is incomplete or stray."""
    for kind, names in sorted(kinds.items()):
        path = f"{SCHEMAS_FOLDER}/{kind}"
        if names is None:
            yield Finding(KIND_HISTORY, path, 0, "schemas/ holds only kind folders")
            continue
        if not _KIND.fullmatch(kind):
            yield Finding(KIND_HISTORY, path, 0,
                          "a kind folder is named by its kind ID, steelgum.NAME")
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
