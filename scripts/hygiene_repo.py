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
# Crates with a Bevy name that hold no engine or graphics code, by the reason
# the headless workspace may use them.
HEADLESS_BEVY_EXCEPTIONS = {
    # A dependency-free, safe port of the MikkTSpace algorithm. glTF asks for
    # MikkTSpace tangents, and steelgum-model generates them when it loads a
    # normal-mapped model, so CPU-skinned previews match the baked map.
    "bevy_mikktspace": "MikkTSpace tangents for glTF normal maps",
}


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
    """The headless workspace holds the engine and the door game, without Bevy."""
    packages = {package["name"]: package for package in metadata["packages"]}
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

    for package in packages.values():
        names = {package["name"], *(dep["name"] for dep in package["dependencies"])}
        for name in sorted(names):
            if (name == "bevy" or name.startswith("bevy_")) \
                    and name not in HEADLESS_BEVY_EXCEPTIONS:
                yield Finding(HEADLESS_BOUNDARY, "Cargo.toml", 0,
                              f"{package['name']} brings {name} into the headless workspace.")


def cargo_metadata(root=ROOT):
    return json.loads(subprocess.check_output(
        ["cargo", "metadata", "--format-version", "1", "--no-deps"], cwd=root))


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
