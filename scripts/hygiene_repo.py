"""Repository-wide rules: source size, the headless workspace boundary and the
desktop editor's UI tokens.
"""

import json
from pathlib import Path
import re
import subprocess

from hygiene_source import ROOT, Finding, line_of


FILE_SIZE = "file-size"
FILE_SIZE_SOFT = "file-size-soft"
HEADLESS_BOUNDARY = "headless-boundary"
EDITOR_COLOUR = "editor-colour-token"
EDITOR_ICON = "editor-icon-component"
SOFT_LIMIT = 600
HARD_LIMIT = 1_000
def file_size(path, text):
    """Fail at the hard limit; warn past the soft limit."""
    count = len(text.splitlines())
    if count >= HARD_LIMIT:
        yield Finding(FILE_SIZE, path, 0,
                      f"{count} lines reaches the hard limit of {HARD_LIMIT}; split it by "
                      "responsibility.")
    elif count > SOFT_LIMIT:
        yield Finding(FILE_SIZE_SOFT, path, 0,
                      f"{count} lines passes the soft limit of {SOFT_LIMIT}; plan a split.")


def headless_boundary(metadata):
    """The headless workspace holds the engine and the door game, without Bevy.

    No crate named `bevy` or `bevy_*` may enter its dependency graph, directly
    or through another crate, whatever it does. The Bevy-free crates
    (steelgum, steelgum-model, steelgum-physics, steelgum-update,
    steelgum-user-folders) live here, so this keeps every one of them free.
    """
    by_id = {package["id"]: package for package in metadata["packages"]}
    members = [by_id[member] for member in metadata["workspace_members"]]
    packages = {package["name"]: package for package in members}
    engine = packages.get("steelgum")
    game = packages.get("door-game")
    if engine is None or game is None:
        yield Finding(HEADLESS_BOUNDARY, "Cargo.toml", 0,
                      "The headless workspace must contain the steelgum and door-game packages.")
    elif not any(
        dependency["name"] == "steelgum"
        and dependency["kind"] is None
        and dependency.get("path") is not None
        and Path(dependency["path"]) == Path(engine["manifest_path"]).parent
        for dependency in game["dependencies"]
    ):
        yield Finding(HEADLESS_BOUNDARY, "Cargo.toml", 0,
                      "door-game must consume the workspace's steelgum package as a dependency.")

    for node in metadata["resolve"]["nodes"]:
        for dependency in node["deps"]:
            name = by_id[dependency["pkg"]]["name"]
            if name == "bevy" or name.startswith("bevy_"):
                yield Finding(HEADLESS_BOUNDARY, "Cargo.toml", 0,
                              f"{by_id[node['id']]['name']} brings {name} into the headless "
                              "workspace.")


def cargo_metadata(root=ROOT):
    """The headless workspace with its whole resolved dependency graph."""
    return json.loads(subprocess.check_output(
        ["cargo", "metadata", "--format-version", "1", "--locked"], cwd=root))


DESKTOP = "apps/steelgum-gpui/src"
COLOUR_LITERAL = re.compile(r"\brgba?\(\s*(?:0x[\da-fA-F]+|\d+)\s*\)")
RAW_SVG = re.compile(r"\bsvg\s*\(")


def editor_paths(paths):
    """The desktop editor's UI sources that must use tokens and ui::Icon."""
    for path in paths:
        if not path.startswith(DESKTOP + "/") or not path.endswith(".rs"):
            continue
        inner = path[len(DESKTOP) + 1:]
        if (inner.startswith(("editor/", "ui/")) or inner in {"viewport.rs", "viewport/bevy.rs"}):
            yield path


def editor_ui(path, text):
    """Editor colours come from tokens and icons render through ui::Icon."""
    if path == f"{DESKTOP}/ui/tokens.rs":
        return
    checks = [(EDITOR_COLOUR, COLOUR_LITERAL, "Use an editor colour token.")]
    if path != f"{DESKTOP}/ui/icon.rs":
        checks.append((EDITOR_ICON, RAW_SVG, "Render editor icons through ui::Icon."))
    for rule, pattern, message in checks:
        for match in pattern.finditer(text):
            yield Finding(rule, path, line_of(text, match.start()), message)
