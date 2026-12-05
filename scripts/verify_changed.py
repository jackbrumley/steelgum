"""Choose the checks `verify.py --changed` runs for the files changed since a base.

A changed file selects the package that contains it, then every package that
depends on that package through a path dependency, in every Cargo workspace.
The manifests are read directly instead of through `cargo metadata`, which
resolves every registry dependency and waits on Cargo's package cache lock.
"""

from dataclasses import dataclass, field
from pathlib import Path, PurePosixPath
import subprocess
import tomllib


# Files that configure a whole workspace, or every workspace at the root.
WORKSPACE_FILES = frozenset({
    "Cargo.toml", "Cargo.lock", "rust-toolchain.toml", "clippy.toml", "rustfmt.toml", "deny.toml",
})
# Files the dependency checks (cargo-deny and cargo-machete) read.
DEPENDENCY_FILES = frozenset({"Cargo.toml", "Cargo.lock", "deny.toml"})
# Paths no Cargo check reads. Hygiene covers them on every run.
UNCHECKED_PREFIXES = ("docs/", "scripts/", ".claude/", ".github/")
DEPENDENCY_TABLES = ("dependencies", "dev-dependencies", "build-dependencies")
DESKTOP_APP = "apps/steelgum-gpui"
DEMO_PACKAGE = "door-game"


@dataclass(frozen=True)
class Package:
    name: str
    directory: str
    path_dependencies: frozenset


@dataclass
class Plan:
    """Each workspace directory maps to ALL, or to the package names to check."""
    workspaces: dict = field(default_factory=dict)
    dependency_checks: bool = False
    desktop_build: bool = False
    demo: bool = False


ALL = "all"


def changed_files(root, base):
    """Paths changed since `base`, committed or not, plus untracked files."""
    def lines(*args):
        output = subprocess.check_output(["git", *args], cwd=root, text=True)
        return [line for line in output.splitlines() if line]
    return sorted(set(lines("diff", "--name-only", "--no-renames", base))
                  | set(lines("ls-files", "--others", "--exclude-standard")))


def default_base(root):
    return subprocess.check_output(
        ["git", "merge-base", "HEAD", "dev"], cwd=root, text=True).strip()


def read_manifest(root, directory):
    with (root / directory / "Cargo.toml").open("rb") as manifest:
        return tomllib.load(manifest)


def path_dependencies(manifest, directory):
    tables = [manifest.get(name, {}) for name in DEPENDENCY_TABLES]
    for target in manifest.get("target", {}).values():
        tables.extend(target.get(name, {}) for name in DEPENDENCY_TABLES)
    found = set()
    for table in tables:
        for dependency in table.values():
            if isinstance(dependency, dict) and "path" in dependency:
                found.add(normalise(PurePosixPath(directory) / dependency["path"]))
    return frozenset(found)


def normalise(path):
    parts = []
    for part in PurePosixPath(path).parts:
        if part == "..":
            parts.pop()
        elif part != ".":
            parts.append(part)
    return "/".join(parts)


def workspace_members(root, workspace):
    """Package directories of one workspace, relative to the repository root."""
    manifest = read_manifest(root, workspace)
    prefix = PurePosixPath(workspace)
    members = list(manifest.get("workspace", {}).get("members", []))
    if "package" in manifest:
        members.append(".")
    return [normalise(prefix / member) for member in members]


def read_packages(root, workspaces):
    """Every package of every workspace, keyed by directory. The root is ""."""
    packages = {}
    for workspace in workspaces:
        for directory in workspace_members(root, workspace):
            manifest = read_manifest(root, directory)
            packages[directory] = Package(
                manifest["package"]["name"], directory, path_dependencies(manifest, directory))
    return packages


def owning_package(path, packages):
    matches = [directory for directory in packages
               if directory == "" or path.startswith(directory + "/")]
    return max(matches, key=len, default=None)


def dependents(touched, packages):
    """`touched` and every package that reaches one of them by path dependencies."""
    affected = set(touched)
    grew = True
    while grew:
        grew = False
        for directory, package in packages.items():
            if directory not in affected and package.path_dependencies & affected:
                affected.add(directory)
                grew = True
    return affected


def plan(paths, packages, workspaces):
    """`workspaces` maps each workspace directory to its member directories."""
    result = Plan()
    touched = set()
    whole = set()
    for path in paths:
        name = PurePosixPath(path).name
        if name in DEPENDENCY_FILES:
            result.dependency_checks = True
        if path.startswith(DESKTOP_APP + "/"):
            result.desktop_build = True
        if path.startswith(UNCHECKED_PREFIXES) or path.endswith(".md"):
            continue
        parent = normalise(PurePosixPath(path).parent)
        if parent in workspaces and name in WORKSPACE_FILES:
            # The root's lock file serves only the root workspace. Its other
            # files, such as clippy.toml, also configure the nested workspaces.
            spans_all = parent == "" and name != "Cargo.lock"
            whole.update(workspaces if spans_all else [parent])
            continue
        if path.startswith(".cargo/"):
            whole.update(workspaces)
            continue
        owner = owning_package(path, packages)
        if owner is None:
            # Data outside every package, such as schemas or playtests, is read by
            # the root workspace's tests.
            whole.add("")
        else:
            touched.add(owner)
    affected = dependents(touched, packages)
    for workspace, members in workspaces.items():
        if workspace in whole:
            result.workspaces[workspace] = ALL
            continue
        selected = sorted(packages[member].name for member in members if member in affected)
        if selected:
            result.workspaces[workspace] = selected
    root_selection = result.workspaces.get("")
    result.demo = root_selection == ALL or DEMO_PACKAGE in (root_selection or [])
    return result


def plan_for(root, base, workspace_directories):
    """The plan for the files changed in `root` since `base`."""
    relative = [normalise(Path(directory).relative_to(root).as_posix())
                for directory in workspace_directories]
    workspaces = {workspace: workspace_members(root, workspace) for workspace in relative}
    packages = read_packages(root, relative)
    return plan(changed_files(root, base), packages, workspaces)
