"""Inventory a game's code and flag the parts Steelgum should own.

This module finds the code files, counts their lines, marks test code and
applies the rules in game_audit_rules.py, which documents each rule and the
reason it counts. Lines of code are non-blank lines that are not only a
comment.
"""

from dataclasses import dataclass, field
import os
from pathlib import Path
import re

from game_audit_rules import (
    ARRAY_LENGTH, CATEGORIES, CONST_ITEM, FILE_DOMAINS, INCLUDE, JSON_MACRO,
    LARGE_JSON_LINES, NAME_SIGNALS, PHYSICS, NON_NUMERIC_TYPE, NUMBER, PATH_CALL, PATH_LIKE,
    RAW_INPUT, RULES_VERSION, RUST_NUMBER, SIGNALS, TEST_SIGNATURE, TOOLING,
    TRIVIAL_VALUES, TUNABLE_ASSIGNMENT, FIXED_NAME_WORDS, is_fixed_constant,
    is_style_constant, name_words,
)
from game_audit_engine_names import engine_names

__all__ = ["CATEGORIES", "RULES_VERSION", "Flag", "CodeFile", "Inventory", "scan",
           "reclassify_engine_input"]


SKIPPED_DIRECTORIES = {
    "target", ".git", "node_modules", "__pycache__", ".venv", "venv", ".claude",
}
SCRIPT_SUFFIXES = {".py", ".sh", ".ps1", ".js", ".mjs", ".cjs", ".ts"}
RUST_ROOTS = ("src", "tests", "benches", "examples")
TEST_ROOTS = ("tests", "benches")

# Lexing Rust: char literals, raw strings, test attributes and module files.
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
    # The code a flag weighs: a script's lines of code for external-tooling.
    lines: int = 0
    # The key or button a raw-input flag names.
    subject: str = ""

    def as_dict(self):
        value = {
            "path": self.path, "line": self.line, "category": self.category,
            "reason": self.reason, "test": self.test,
        }
        if self.lines:
            value["lines"] = self.lines
        return value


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

    def flag_lines(self):
        """Return the lines of code that weighted flags cover, per category."""
        weights = dict.fromkeys(CATEGORIES, 0)
        for flag in self.flags():
            weights[flag.category] += flag.lines
        return weights


def reclassify_engine_input(inventory, owners):
    """Count raw input as engine work in files that implement engine-owned input.

    `owners` maps a file path to the reason it owns input, which the ledger
    derives from the file's porting items.
    """
    for path, owner in owners.items():
        item = inventory.files.get(path)
        for flag in item.flags if item else ():
            if flag.category == "raw-input":
                flag.category = "engine-domain"
                flag.reason = f"{flag.subject} implements engine-owned input: {owner}"

def code_paths(game):
    """Yield every code file in the game, relative to its root, in sorted order.

    The reference search in crates/steelgum/src/references/code.rs walks the
    same files for ID string literals. Change both together.
    """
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
    for call in PATH_CALL.finditer(text):
        literal = call.group("literal")
        if not call.group("join") or PATH_LIKE.search(literal):
            return f'hard-coded asset path "{literal}"'
    return None


def constant_flag(name, kind, type_name, value, array_lengths):
    """Return the category and reason for a const or static item, or None."""
    if NON_NUMERIC_TYPE.search(type_name):
        return None
    if is_style_constant(name, type_name, value):
        return "style", f"colour {kind} {name} belongs in an authored theme"
    if NUMBER.search(value) and not is_fixed_constant(name, type_name, array_lengths):
        return "tuning-constant", f"numeric {kind} {name}"
    return None


def assignment_flag(text):
    """Return the reason a literal assigned to a tunable name is tuning, or None."""
    assignment = TUNABLE_ASSIGNMENT.search(text)
    if not assignment:
        return None
    name, number = assignment.groups()
    value = RUST_NUMBER.fullmatch(number)
    if (not value or float(value.group(1).replace("_", "")) in TRIVIAL_VALUES
            or name_words(name) & FIXED_NAME_WORDS):
        return None
    return f"literal {number} assigned to {name}"


def file_domain_flags(path, uses, tests):
    """Yield one engine-domain flag per engine domain the file touches."""
    for name, lines in uses.items():
        first, found = lines[0]
        count = len(lines)
        plural = "line" if count == 1 else "lines"
        yield Flag(path, first + 1, "engine-domain",
                   f"Touches the engine's {name} domain on {count} {plural}, first {found}",
                   all(index in tests for index, _ in lines))


def physics_signal(plain, engine):
    """Return the first physics word that is not engine collision plumbing."""
    if "steelgum_physics" in plain:
        return None
    for found in PHYSICS.finditer(plain):
        if not engine.is_plumbing(plain, found):
            return found
    return None


def rust_flags(path, code, bare, tests, engine):
    def flag(index, category, reason, subject=""):
        return Flag(path, index + 1, category, reason, index in tests, subject=subject)

    uses = {}
    array_lengths = set(ARRAY_LENGTH.findall("\n".join(bare)))
    for index, (text, plain) in enumerate(zip(code, bare)):
        for name, pattern in FILE_DOMAINS:
            found = pattern.search(plain)
            if found:
                uses.setdefault(name, []).append((index, found.group(0).strip()))

        test = index in tests
        signature = test and TEST_SIGNATURE.match(plain)
        signals = []
        for name, pattern in SIGNALS:
            if signature and name in NAME_SIGNALS:
                continue
            found = physics_signal(plain, engine) if name == "physics" else pattern.search(plain)
            if found:
                signals.append(f"{name} ({found.group(0).strip()})")
        if signals:
            yield flag(index, "engine-domain", "Engine-owned " + ", ".join(signals))

        # Tests press keys, load fixtures and pick values on purpose.
        if test:
            continue
        found = RAW_INPUT.search(plain)
        if found:
            yield flag(index, "raw-input",
                       f"{found.group(0)} instead of an authored input action", found.group(0))

        embedded = embedded_data(text, plain, bare, index)
        if embedded:
            yield flag(index, "embedded-data", embedded)

        constant = CONST_ITEM.match(plain)
        if constant and not plain.lstrip().startswith(("const fn", "pub const fn")):
            kind, name, type_name, _ = constant.groups()
            value = const_value(bare, index).split("=", 1)[1]
            found = constant_flag(name, kind, type_name, value, array_lengths)
            if found:
                yield flag(index, *found)
            continue
        reason = assignment_flag(text)
        if reason:
            yield flag(index, "tuning-constant", reason)
    yield from file_domain_flags(path, uses, tests)


def script_flags(path, code):
    found = {}
    for index, line in enumerate(code):
        for kind, pattern in TOOLING:
            if kind not in found and pattern.search(line):
                found[kind] = index
    if found:
        first = min(found.values())
        kinds = ", ".join(sorted(found, key=found.get))
        lines = sum(1 for line in code if line.strip())
        yield Flag(path, first + 1, "external-tooling",
                   f"Script of {lines} lines produces content outside Steelgum: {kinds}",
                   False, lines=lines)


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

    engine = engine_names(["\n".join(bare) for suffix, _, bare, _ in sources.values()
                           if suffix == ".rs"])
    for name, (suffix, code, bare, tests) in sources.items():
        if is_test_file(name) or name in test_modules:
            tests = set(range(len(code)))
        everything = set(range(len(code)))
        kind = "rust" if suffix == ".rs" else "script"
        item = CodeFile(name, kind, counted(code, everything), counted(code, tests))
        if kind == "rust":
            item.flags = list(rust_flags(name, code, bare, tests, engine))
        else:
            item.flags = list(script_flags(name, code))
        files[name] = item
    return Inventory(files)
