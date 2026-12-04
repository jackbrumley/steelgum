"""Inventory a game's code and flag the parts Steelgum should own.

The scan is heuristic by design. It reads source text without compiling it, so
each rule below names the pattern it looks for and the reason it counts. The
rules aim to over-report slightly: a false positive costs a line in the ledger,
while a missed engine dependency hides debt.

Lines of code are non-blank lines that are not only a comment.
"""

from dataclasses import dataclass, field
import os
from pathlib import Path
import re


SKIPPED_DIRECTORIES = {
    "target", ".git", "node_modules", "__pycache__", ".venv", "venv", ".claude",
}
SCRIPT_SUFFIXES = {".py", ".sh", ".ps1", ".js", ".mjs", ".cjs", ".ts"}
RUST_ROOTS = ("src", "tests", "benches", "examples")
TEST_ROOTS = ("tests", "benches")

# The version of the rules below. Bump it whenever a change to the rules
# alters what the scan counts, so ledgers measured with older rules are
# rebaselined deliberately with --rebaseline-rules-changed.
RULES_VERSION = 1

CATEGORIES = (
    "engine-domain",
    "tuning-constant",
    "embedded-data",
    "raw-input",
    "external-tooling",
)

# Bevy and engine-owned domains. Most Bevy names arrive through the prelude,
# so the rules match type and method names as well as `bevy::` paths.
ENGINE_DOMAINS = (
    ("rendering", r"\b(?:Mesh3d|MeshMaterial3d|StandardMaterial|Mesh::(?:new|from)|"
     r"PointLight|DirectionalLight|SpotLight|AmbientLight|RenderLayers|Gizmos|"
     r"NotShadowCaster|NotShadowReceiver|Screenshot|"
     r"bevy::(?:render|pbr|core_pipeline|light|mesh|image|capture|camera::visibility))\b"),
    ("ui", r"\b(?:Node\s*\{|Text::new|Text\(|Text2d|TextFont|TextColor|TextLayout|"
     r"BackgroundColor|BorderColor|UiRect|Interaction|ImageNode|bevy::(?:ui|text))"),
    ("audio", r"\b(?:AudioPlayer|AudioSource|PlaybackSettings|SpatialListener|AudioSink|"
     r"bevy::audio)\b"),
    ("input", r"\b(?:ButtonInput\s*<|AccumulatedMouse\w+|MouseMotion|MouseWheel|"
     r"Gamepad\b|bevy::input)"),
    ("camera", r"\b(?:Camera3d|Camera2d|Camera\s*\{|Projection::|PerspectiveProjection|"
     r"OrthographicProjection|bevy::camera(?!::visibility))"),
    ("asset", r"\b(?:AssetServer|asset_server\.load|Handle\s*<|Assets\s*<|"
     r"bevy::(?:asset|scene|gltf))"),
    ("window", r"\b(?:PrimaryWindow|Window\s*\{|WindowMode|CursorOptions|CursorGrabMode|"
     r"bevy::(?:window|winit))"),
    ("app", r"(?:\bApp::new\b|\.add_systems\b|\.add_plugins\b|\bimpl\s+Plugin\s+for\b|"
     r"\.init_resource\b|\.insert_resource\b|\.add_message\b|\.add_event\b|"
     r"\.configure_sets\b)"),
    ("skinning", r"\b(?:SkinnedMesh\w*|AnimationPlayer|AnimationGraph|AnimationClip|"
     r"inverse_bind\w*|skin_\w+|\w+_skin)\b"),
    ("particles", r"\b(?:[Pp]article\w*|[Ee]mitter\w*)\b"),
)
# A crate root keeps a thin entry point: building the App and adding the
# game's plugin. Everything else registered by game code is engine work.
THIN_PLUGIN = re.compile(r"\bApp::new\b|\.add_plugins\b|\bimpl\s+Plugin\s+for\b")
CRATE_ROOTS = {"src/main.rs", "src/lib.rs"}

# Physics stepping and collision queries outside `steelgum_physics` calls.
PHYSICS = re.compile(
    r"\b(?:ray_?cast\w*|sweep\w*|penetrat\w*|collid\w*|collision\w*|aabb\w*|"
    r"(?:\w+_)?vel(?:ocity)?(?:\.[xyz]|\[\d\])?\s*[-+]=)",
    re.IGNORECASE,
)

RAW_INPUT = re.compile(
    r"\b(?:KeyCode::\w+|MouseButton::\w+|GamepadButton\w*|ButtonInput\s*<\s*(?:KeyCode|MouseButton)\s*>)")

INCLUDE = re.compile(r"\b(include_str|include_bytes)!")
JSON_MACRO = re.compile(r"\bjson!\s*[(\[{]")
LARGE_JSON_LINES = 8
STRING = re.compile(r'"((?:[^"\\]|\\.)*)"')
ASSET_PATH = re.compile(
    r"(?:^|/)assets/|\.(?:glb|gltf|png|jpe?g|ktx2|wav|ogg|mp3|flac|fbx|obj)$",
    re.IGNORECASE,
)

CONST_ITEM = re.compile(
    r"^\s*(?:pub(?:\([^)]*\))?\s+)?(const|static)\s+(?:mut\s+)?([A-Z_][A-Z0-9_]*)\s*:"
    r"\s*([^=]+?)\s*=\s*(.*)$"
)
NON_NUMERIC_TYPE = re.compile(r"&(?:'static\s+)?(?:str|\[&)|\bbool\b|\bAtomicBool\b")
NUMBER = re.compile(
    r"(?<![\w.])\d[\d_]*(?:\.\d[\d_]*)?(?:[eE][+-]?\d+)?(?:_?(?:f32|f64|[ui](?:8|16|32|64|128|size)))?\b"
    r"|(?<![\w.])\d[\d_]*\.(?![\w.])"
)
TUNABLE = (
    r"speed|height|fov|gravity|ticks?|radius|damage|range|velocity|accel\w*|jump|"
    r"distance|reach|stamina|recoil|spread|duration|delay|cooldown|volume|mass|"
    r"friction|impulse|health|sensitivity|zoom|timeout|frames|rate|force|strength|"
    r"illuminance|brightness|intensity|lift|weight|drag|angle|pitch|yaw"
)
TUNABLE_ASSIGNMENT = re.compile(
    rf"(?:\blet\s+(?:mut\s+)?|^\s*|[{{,(]\s*)\"?(\w*(?:{TUNABLE})\w*)\"?\s*"
    rf"(?::\s*[\w<>\[\]; ]+\s*=|=|:)\s*(-?\d[\d_]*(?:\.\d*)?(?:[eE][+-]?\d+)?\w*)\s*[,;}})]?\s*$",
    re.IGNORECASE,
)
# Zero and one are resets and identities, not tuning.
TRIVIAL_VALUES = {0.0, 1.0, -1.0}
RUST_NUMBER = re.compile(
    r"(-?\d[\d_]*(?:\.\d*)?(?:[eE][+-]?\d+)?)(?:_?[fiu]\d+|_?[iu]size)?")

TOOLING = (
    ("Blender", re.compile(r"^\s*(?:import|from)\s+bpy\b|\bblender\b.*(?:-b|--background)")),
    ("download", re.compile(
        r"\burllib\.request\b|\brequests\.(?:get|post)\b|\burlretrieve\b|"
        r"(?:^|[\s;|&(])(?:curl|wget)\s|\bInvoke-WebRequest\b|\bfetch\(")),
    ("content bake", re.compile(
        r"\bexport_scene\b|\bsave_as_mainfile\b|\bbpy\.ops\.\w+\.export|\bwrite_bytes\(|"
        r"\bwrite_text\(|\bopen\(.*['\"][wa]b?['\"]|\bjson\.dump\(|\.save\(|\.write\(\w+,")),
    ("asset processing", re.compile(
        r"\.(?:glb|gltf|wav|png|fbx|obj|blend)\b|\b(?:read_glb|wave\.open)\b")),
)
# Names in test function signatures describe behaviour, not engine API use.
NAME_RULES = {"physics", "skinning", "particles"}
TEST_SIGNATURE = re.compile(r"^\s*(?:pub\s+)?(?:async\s+)?fn\s")

CHAR_LITERAL = re.compile(r"b?'(?:\\.[^']*|[^\\'])'")
RAW_STRING = re.compile(r'b?r(#*)"')
CFG_TEST = re.compile(r"#\[cfg\((?:all\()?test\b")
EXTERNAL_MODULE = re.compile(r"\bmod\s+(\w+)\s*;")
PATH_ATTRIBUTE = re.compile(r'#\[path\s*=\s*"([^"]+)"\]')


@dataclass
class Flag:
    path: str
    line: int
    category: str
    reason: str
    test: bool = False

    def as_dict(self):
        return {
            "path": self.path, "line": self.line, "category": self.category,
            "reason": self.reason, "test": self.test,
        }


@dataclass
class CodeFile:
    path: str
    kind: str
    lines: int = 0
    test_lines: int = 0
    flags: list = field(default_factory=list)


@dataclass
class Inventory:
    files: dict

    @property
    def lines(self):
        return sum(item.lines for item in self.files.values())

    @property
    def test_lines(self):
        return sum(item.test_lines for item in self.files.values())

    def flags(self):
        return [flag for item in self.files.values() for flag in item.flags]

    def flag_counts(self):
        counts = dict.fromkeys(CATEGORIES, 0)
        for flag in self.flags():
            counts[flag.category] += 1
        return counts


def code_paths(game):
    """Yield every code file in the game, relative to its root, in sorted order."""
    found = []
    for directory, subdirectories, files in os.walk(game):
        subdirectories[:] = [name for name in subdirectories if name not in SKIPPED_DIRECTORIES]
        for file_name in files:
            relative = (Path(directory) / file_name).relative_to(game)
            name = relative.as_posix()
            if relative.suffix == ".rs" and (relative.parts[0] in RUST_ROOTS
                                             or name == "build.rs"):
                found.append(name)
            elif relative.suffix in SCRIPT_SUFFIXES:
                found.append(name)
    return sorted(found)


def rust_code_lines(text):
    """Return each line with comments removed, and again with strings blanked."""
    code, bare = [], []
    depth = 0
    in_string = False
    raw_hashes = None
    for line in text.splitlines():
        kept, blank = [], []
        index = 0
        while index < len(line):
            char = line[index]
            pair = line[index:index + 2]
            if depth:
                if pair == "*/":
                    depth -= 1
                    index += 2
                elif pair == "/*":
                    depth += 1
                    index += 2
                else:
                    index += 1
                continue
            if in_string:
                kept.append(char)
                if raw_hashes is not None:
                    closing = '"' + "#" * raw_hashes
                    if line.startswith(closing, index):
                        kept.extend(closing[1:])
                        blank.append(closing)
                        index += len(closing)
                        in_string = False
                        continue
                elif char == "\\":
                    kept.append(line[index + 1:index + 2])
                    index += 2
                    continue
                elif char == '"':
                    blank.append('"')
                    in_string = False
                index += 1
                continue
            if pair == "//":
                break
            if pair == "/*":
                depth = 1
                index += 2
                continue
            literal = char in "b'" and CHAR_LITERAL.match(line, index)
            if literal:
                kept.append(literal.group(0))
                blank.append("' '")
                index += len(literal.group(0))
                continue
            raw = char in "br" and RAW_STRING.match(line, index)
            if raw and (index == 0 or not (line[index - 1].isalnum() or line[index - 1] == "_")):
                raw_hashes = len(raw.group(1))
                kept.append(raw.group(0))
                blank.append(raw.group(0))
                index += len(raw.group(0))
                in_string = True
                continue
            if char == '"':
                raw_hashes = None
                in_string = True
                kept.append(char)
                blank.append(char)
                index += 1
                continue
            kept.append(char)
            blank.append(char)
            index += 1
        code.append("".join(kept))
        bare.append("".join(blank))
    return code, bare


def script_code_lines(text, suffix):
    marker = "//" if suffix in {".js", ".mjs", ".cjs", ".ts"} else "#"
    lines = text.splitlines()
    code = [
        "" if line.strip().startswith(marker) and not line.startswith("#!") else line
        for line in lines
    ]
    return code, code


def item_end(bare, start):
    """Return the last line index of the item that begins at or after `start`."""
    depth = 0
    opened = False
    for index in range(start, len(bare)):
        line = bare[index]
        if not opened and line.strip().startswith("#["):
            continue
        for char in line:
            if char == "{":
                depth += 1
                opened = True
            elif char == "}":
                depth -= 1
            elif char == ";" and not opened:
                return index
        if opened and depth <= 0:
            return index
    return len(bare) - 1


def child_module_path(parent, name, attribute):
    directory = parent.parent
    if attribute:
        return (directory / attribute).as_posix()
    if parent.name in {"main.rs", "lib.rs", "mod.rs"}:
        return (directory / f"{name}.rs").as_posix()
    return (directory / parent.stem / f"{name}.rs").as_posix()


def test_regions(path, bare):
    """Return line indexes under `#[cfg(test)]` and test modules kept in other files."""
    lines = set()
    modules = set()
    for index, line in enumerate(bare):
        if not CFG_TEST.search(line):
            continue
        end = item_end(bare, index + 1)
        lines.update(range(index, end + 1))
        attribute = None
        for item_line in bare[index + 1:end + 1]:
            found = PATH_ATTRIBUTE.search(item_line)
            attribute = found.group(1) if found else attribute
        external = EXTERNAL_MODULE.search(bare[end])
        if external and "{" not in bare[end]:
            modules.add(child_module_path(Path(path), external.group(1), attribute))
    return lines, modules


def is_test_file(path):
    relative = Path(path)
    return (
        relative.parts[0] in TEST_ROOTS
        or relative.stem.endswith("_tests")
        or relative.stem.startswith("test_")
    )


def json_block_length(bare, start, column):
    depth = 0
    for index in range(start, len(bare)):
        line = bare[index][column:] if index == start else bare[index]
        for char in line:
            if char in "([{":
                depth += 1
            elif char in ")]}":
                depth -= 1
                if depth == 0:
                    return index - start + 1
    return len(bare) - start


def const_value(code, start):
    """Join a const item's value until its terminating semicolon."""
    parts = []
    for line in code[start:start + 40]:
        parts.append(line)
        if line.rstrip().endswith(";"):
            break
    return " ".join(parts)


def embedded_data(text, plain, bare, index):
    """Return why a line embeds data in the game, or None. One reason per line."""
    found = INCLUDE.search(plain)
    if found:
        return f"{found.group(1)}! compiles data into the game"
    found = JSON_MACRO.search(plain)
    if found:
        length = json_block_length(bare, index, found.start())
        if length >= LARGE_JSON_LINES:
            return f"json! block of {length} lines"
    for literal in STRING.findall(text):
        if ASSET_PATH.search(literal):
            return f'hard-coded asset path "{literal}"'
    return None


def rust_flags(path, code, bare, tests):
    def flag(index, category, reason):
        return Flag(path, index + 1, category, reason, index in tests)

    for index, (text, plain) in enumerate(zip(code, bare)):
        domains = []
        signature = index in tests and TEST_SIGNATURE.match(plain)
        for name, pattern in ENGINE_DOMAINS:
            found = re.search(pattern, plain)
            if not found or (signature and name in NAME_RULES):
                continue
            if name == "app" and (index in tests or (
                path in CRATE_ROOTS and THIN_PLUGIN.search(plain)
            )):
                continue
            domains.append(f"{name} ({found.group(0).strip()})")
        if "steelgum_physics" not in plain and not signature:
            found = PHYSICS.search(plain)
            if found:
                domains.append(f"physics ({found.group(0).strip()})")
        if domains:
            yield flag(index, "engine-domain", "Engine-owned " + ", ".join(domains))

        found = RAW_INPUT.search(plain)
        if found:
            yield flag(index, "raw-input", f"{found.group(0)} instead of an authored input action")

        embedded = embedded_data(text, plain, bare, index)
        if embedded:
            yield flag(index, "embedded-data", embedded)

        constant = CONST_ITEM.match(plain)
        if constant and not plain.lstrip().startswith(("const fn", "pub const fn")):
            kind, name, type_name, _ = constant.groups()
            value = const_value(bare, index).split("=", 1)[1]
            if not NON_NUMERIC_TYPE.search(type_name) and NUMBER.search(value):
                yield flag(index, "tuning-constant", f"numeric {kind} {name}")
            continue
        assignment = TUNABLE_ASSIGNMENT.search(text)
        if assignment:
            name, number = assignment.groups()
            value = RUST_NUMBER.fullmatch(number)
            if value and float(value.group(1).replace("_", "")) not in TRIVIAL_VALUES:
                yield flag(index, "tuning-constant", f"literal {number} assigned to {name}")


def script_flags(path, code):
    found = {}
    for index, line in enumerate(code):
        for kind, pattern in TOOLING:
            if kind not in found and pattern.search(line):
                found[kind] = index
    if found:
        first = min(found.values())
        kinds = ", ".join(sorted(found, key=found.get))
        yield Flag(path, first + 1, "external-tooling",
                   f"Script produces content outside Steelgum: {kinds}", False)


def counted(code, selected):
    return sum(1 for index, line in enumerate(code) if index in selected and line.strip())


def scan(game):
    """Inventory and flag every code file under the game root."""
    game = Path(game)
    files = {}
    test_modules = set()
    sources = {}
    for name in code_paths(game):
        text = (game / name).read_text(encoding="utf-8")
        suffix = Path(name).suffix
        if suffix == ".rs":
            code, bare = rust_code_lines(text)
            tests, modules = test_regions(name, bare)
            test_modules.update(modules)
        else:
            code, bare = script_code_lines(text, suffix)
            tests = set()
        sources[name] = (suffix, code, bare, tests)

    for name, (suffix, code, bare, tests) in sources.items():
        if is_test_file(name) or name in test_modules:
            tests = set(range(len(code)))
        everything = set(range(len(code)))
        kind = "rust" if suffix == ".rs" else "script"
        item = CodeFile(name, kind, counted(code, everything), counted(code, tests))
        if kind == "rust":
            item.flags = list(rust_flags(name, code, bare, tests))
        else:
            item.flags = list(script_flags(name, code))
        files[name] = item
    return Inventory(files)
