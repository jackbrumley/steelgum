"""The layout of each kind's history in schemas/ (docs/data-formats.md).

A kind folder `schemas/<kind id>/` holds a schema snapshot per version
(`v1.json` to `vN.json`), a before and after fixture per migration step
(`v1-to-v2.before.json`, `v1-to-v2.after.json`, ...) and `example.json`.
The Rust test `kinds::history_tests` checks the contents against the
registry; this rule checks that no file is missing or stray, so a kind
cannot skip a version, a snapshot or a fixture. An exchange kind has only
its current version, so its folder holds one snapshot and `example.json`.

`frozen_versions` keeps every version already on dev as dev has it: a
committed snapshot and its step fixtures never change in place.
"""

import json
import re
import subprocess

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


# A version is frozen once it reaches dev (Jack, 2026-12-06). See
# "Frozen versions" in docs/data-formats.md for the defaults below.
FROZEN_VERSION = "frozen-version"
BASE_BRANCH = "dev"


class BaseMissing(Exception):
    """No commit to compare against, so the freeze cannot be checked."""


def frozen_versions(root=ROOT, branch=BASE_BRANCH, exchange=frozenset()):
    """Findings for every frozen snapshot or fixture changed or deleted.

    The base is where HEAD left `branch` (local, else `origin/<branch>`).
    A snapshot `vN.json` in the base's `schemas/` is frozen, and so is a
    step fixture whose target snapshot is in the base. They must keep the
    base's content: git's blob of the working file must equal the base
    blob, so line-ending conversion at checkout does not count as a change.
    An exchange kind keeps only its current snapshot, so its frozen
    snapshot may go once a newer one replaces it, but never change.
    """
    try:
        base = base_commit(root, branch)
    except BaseMissing as problem:
        yield Finding(FROZEN_VERSION, SCHEMAS_FOLDER, 0, str(problem))
        return
    frozen = _frozen_blobs(_tree_blobs(root, base))
    present = sorted(path for path in frozen if (root / path).is_file())
    current = dict(zip(present, _working_blobs(root, present)))
    tree = schema_files(root)
    for path, (kind, version, blob) in sorted(frozen.items()):
        if current.get(path) == blob:
            continue
        names = tree.get(kind) or []
        newest = max([version, *_snapshot_versions(names)])
        if path not in current:
            if kind in exchange and _replaced(path, version, names):
                continue
            yield Finding(FROZEN_VERSION, path, 0,
                          f"was deleted, but version {version} is already on {branch} and "
                          f"frozen. Restore it: git checkout {base[:12]} -- {path}")
            continue
        fix = (f"Add version {newest + 1} and delete this snapshot instead"
               if kind in exchange else
               f"Add version {newest + 1} with a migration step instead")
        yield Finding(FROZEN_VERSION, path, 0,
                      f"changed, but version {version} is already on {branch} and frozen. "
                      f"{fix}.")


def base_commit(root, branch):
    """The commit where HEAD left `branch`, or `origin/<branch>` without a local one.

    On a commit of `branch` itself this is HEAD, so nothing is frozen that
    the commit does not already hold.
    """
    for ref in (f"refs/heads/{branch}", f"refs/remotes/origin/{branch}"):
        resolved = _git(root, "rev-parse", "--verify", "--quiet", f"{ref}^{{commit}}")
        if resolved.returncode != 0:
            continue
        merge_base = _git(root, "merge-base", "HEAD", resolved.stdout.strip())
        if merge_base.returncode != 0:
            raise BaseMissing(
                f"HEAD shares no history with {ref}, so the frozen versions cannot be "
                f"checked. Fetch the full history: git fetch --unshallow origin {branch}")
        return merge_base.stdout.strip()
    raise BaseMissing(
        f"neither the branch {branch} nor origin/{branch} exists, so the frozen versions "
        f"cannot be checked. Fetch it: git fetch origin {branch}:{branch}")


def _git(root, *arguments, stdin=None):
    return subprocess.run(["git", *arguments], cwd=root, input=stdin,
                          capture_output=True, text=True, check=False)


def _checked_git(root, *arguments, stdin=None):
    result = _git(root, *arguments, stdin=stdin)
    if result.returncode != 0:
        raise subprocess.CalledProcessError(result.returncode, ["git", *arguments],
                                            result.stdout, result.stderr)
    return result.stdout


def _tree_blobs(root, commit):
    """Every file under schemas/ in `commit`, with its blob ID."""
    listing = _checked_git(root, "ls-tree", "-r", "-z", commit, "--", f"{SCHEMAS_FOLDER}/")
    blobs = {}
    for entry in listing.split("\0"):
        if entry:
            header, path = entry.split("\t", 1)
            blobs[path] = header.split()[2]
    return blobs


def _frozen_blobs(blobs):
    """The frozen files among `blobs`: path to (kind, version, blob)."""
    frozen = {}
    for path, blob in blobs.items():
        parts = path.split("/")
        if len(parts) != 3:
            continue
        kind, name = parts[1], parts[2]
        snapshot = _SNAPSHOT.fullmatch(name)
        fixture = _FIXTURE.fullmatch(name)
        if snapshot:
            frozen[path] = (kind, int(snapshot.group(1)), blob)
        elif fixture:
            target = int(fixture.group(2))
            if f"{SCHEMAS_FOLDER}/{kind}/v{target}.json" in blobs:
                frozen[path] = (kind, target, blob)
    return frozen


def _working_blobs(root, paths):
    """The blob IDs git would store for `paths` as they are on disk."""
    if not paths:
        return []
    output = _checked_git(root, "hash-object", "--stdin-paths", stdin="\n".join(paths) + "\n")
    return output.split()


def _snapshot_versions(names):
    return [int(match.group(1)) for name in names if (match := _SNAPSHOT.fullmatch(name))]


def _replaced(path, version, names):
    """Whether an exchange kind's snapshot gave way to a newer one."""
    return (_SNAPSHOT.fullmatch(path.rsplit("/", 1)[1]) is not None
            and any(other > version for other in _snapshot_versions(names)))
