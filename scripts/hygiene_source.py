"""Read repository sources for the hygiene rules.

Rust rules look at code, not at what code says about itself, so `RustSource`
splits a file into code with comments and string contents blanked, and the
comment text on each line. It also marks the lines that only build for tests:
`#[cfg(test)]`, `#[cfg(all(test, ...))]` and `#[test]` items, and files
that a `#[cfg(test)] mod x;` declaration or a test file name puts under test.
"""

from dataclasses import dataclass, field
import io
import os
from pathlib import Path
import re
import subprocess
import tokenize


ROOT = Path(__file__).resolve().parent.parent
SOURCE_EXTENSIONS = {".rs", ".py", ".sh", ".ps1", ".mjs"}


@dataclass(frozen=True)
class Finding:
    """One rule violation at a place in the repository."""

    rule: str
    path: str
    line: int
    message: str

    def __str__(self):
        place = f"{self.path}:{self.line}" if self.line else self.path
        return f"{self.rule}: {place}: {self.message}"


def tracked_sources(root=ROOT):
    """Relative paths of tracked and new, unignored source files, sorted."""
    listing = subprocess.check_output(
        ["git", "ls-files", "--cached", "--others", "--exclude-standard", "-z"],
        cwd=root,
    )
    names = sorted({os.fsdecode(name) for name in listing.split(b"\0") if name})
    return [name for name in names
            if Path(name).suffix in SOURCE_EXTENSIONS and (root / name).is_file()]


def line_of(text, offset):
    return text.count("\n", 0, offset) + 1


def _skip_string(text, start, out):
    """Copy a "..." literal at `start`, blanking its contents. Return its end."""
    out.append('"')
    index = start + 1
    while index < len(text):
        char = text[index]
        if char == "\\" and index + 1 < len(text):
            out.append(" ")
            out.append("\n" if text[index + 1] == "\n" else " ")
            index += 2
            continue
        if char == '"':
            out.append('"')
            return index + 1
        out.append("\n" if char == "\n" else " ")
        index += 1
    return index


RAW_STRING = re.compile(r'b?r(#*)"')


def _skip_raw_string(text, match, out):
    closing = '"' + match.group(1)
    end = text.find(closing, match.end())
    body_end = len(text) if end < 0 else end
    out.append(match.group(0))
    out.append(re.sub(r"[^\n]", " ", text[match.end():body_end]))
    if end < 0:
        return len(text)
    out.append(closing)
    return end + len(closing)


def strip_rust(text):
    """Return (code, comments): code with comments and literal contents blanked,
    and per-line comment text. Both keep the source's line breaks."""
    out = []
    comments = {}
    index = 0
    length = len(text)
    while index < length:
        char = text[index]
        pair = text[index:index + 2]
        if pair == "//":
            end = text.find("\n", index)
            end = length if end < 0 else end
            comments.setdefault(line_of(text, index), []).append(text[index + 2:end])
            out.append(" " * (end - index))
            index = end
        elif pair == "/*":
            depth, cursor = 1, index + 2
            while cursor < length and depth:
                if text.startswith("/*", cursor):
                    depth, cursor = depth + 1, cursor + 2
                elif text.startswith("*/", cursor):
                    depth, cursor = depth - 1, cursor + 2
                else:
                    cursor += 1
            body = text[index:cursor]
            first = line_of(text, index)
            for offset, part in enumerate(body.split("\n")):
                comments.setdefault(first + offset, []).append(part)
            out.append(re.sub(r"[^\n]", " ", body))
            index = cursor
        elif char in "rb" and (raw := RAW_STRING.match(text, index)) and (
                index == 0 or not (text[index - 1].isalnum() or text[index - 1] == "_")):
            index = _skip_raw_string(text, raw, out)
        elif char == '"':
            index = _skip_string(text, index, out)
        elif char == "'":
            index = _skip_char(text, index, out)
        else:
            out.append(char)
            index += 1
    code = "".join(out)
    return code, {line: " ".join(parts) for line, parts in comments.items()}


CHAR_LITERAL = re.compile(r"'(?:\\(?:x[0-9a-fA-F]{2}|u\{[0-9a-fA-F_]+\}|.)|[^\\'\n])'")


def _skip_char(text, index, out):
    """Blank a char literal; leave a lifetime such as 'a as it is."""
    if match := CHAR_LITERAL.match(text, index):
        out.append("'" + " " * (match.end() - index - 2) + "'")
        return match.end()
    out.append("'")
    return index + 1


def matching_brace(code, open_index):
    """Index just past the brace that closes the one at `open_index`."""
    depth = 0
    for index in range(open_index, len(code)):
        if code[index] == "{":
            depth += 1
        elif code[index] == "}":
            depth -= 1
            if depth == 0:
                return index + 1
    return len(code)


def item_end(code, start):
    """End of the item that starts at `start`: its `;` or its closing brace."""
    depth = 0
    for index in range(start, len(code)):
        char = code[index]
        if char in "([":
            depth += 1
        elif char in ")]":
            depth -= 1
        elif char == ";" and depth == 0:
            return index + 1
        elif char == "{" and depth == 0:
            return matching_brace(code, index)
    return len(code)


# `#[cfg(test)]`, `#[test]`, and `#[cfg(all(...))]` with `test` among its
# flat conditions, such as `all(test, target_os = "linux")`. A nested
# condition such as `all(not(test), ...)` does not make an item test-only.
TEST_ATTRIBUTE = re.compile(
    r"#\[\s*(?:cfg\s*\(\s*(?:test|all\s*\([^()\]]*\btest\b[^()\]]*\))\s*\)|test)\s*\]")
ATTRIBUTE = re.compile(r"\s*#!?\[")
TEST_MOD_DECLARATION = re.compile(
    r"#\[\s*cfg\s*\(\s*test\s*\)\s*\]\s*(?:#\[\s*path\s*=\s*\"([^\"]+)\"\s*\]\s*)?"
    r"(?:pub(?:\([^)]*\))?\s+)?mod\s+(\w+)\s*;")


def _attributes_end(code, start):
    """Skip the attributes that follow `start` and return where the item begins."""
    index = start
    while match := ATTRIBUTE.match(code, index):
        depth = 0
        cursor = match.end() - 1
        while cursor < len(code):
            if code[cursor] == "[":
                depth += 1
            elif code[cursor] == "]":
                depth -= 1
                if depth == 0:
                    break
            cursor += 1
        index = cursor + 1
    return index


@dataclass
class RustSource:
    """One Rust file split into code, comments and test-only lines."""

    path: str
    text: str
    test_file: bool = False
    code: str = field(init=False)
    comments: dict = field(init=False)
    test_lines: set = field(init=False)

    def __post_init__(self):
        self.code, self.comments = strip_rust(self.text)
        self.test_lines = set()
        for match in TEST_ATTRIBUTE.finditer(self.code):
            start = _attributes_end(self.code, match.end())
            end = item_end(self.code, start)
            self.test_lines.update(range(line_of(self.code, match.start()),
                                         line_of(self.code, end) + 1))

    def is_test(self, line):
        return self.test_file or line in self.test_lines

    def code_lines(self):
        """(line number, code) for each line, test lines included."""
        return enumerate(self.code.split("\n"), start=1)

    def test_module_files(self):
        """Paths, relative to the repository, of `#[cfg(test)] mod x;` files."""
        here = Path(self.path)
        owns_directory = here.name in {"lib.rs", "main.rs", "mod.rs"}
        directory = here.parent if owns_directory else here.parent / here.stem
        for match in TEST_MOD_DECLARATION.finditer(self.code):
            name = match.group(2)
            # The path's string contents are blanked in code; read them from the text.
            custom = match.group(1) and self.text[match.start(1):match.end(1)]
            if custom:
                yield (here.parent / custom).as_posix()
            else:
                yield (directory / f"{name}.rs").as_posix()
                yield (directory / name / "mod.rs").as_posix()


def is_test_path(path):
    """Test files by name: integration tests, benches and `*_tests.rs` modules."""
    parts = Path(path).parts
    name = Path(path).name
    return (any(part in {"tests", "benches"} for part in parts[:-1])
            or name == "tests.rs" or name.endswith("_tests.rs"))


def read_rust_sources(paths, root=ROOT):
    """Load Rust files and mark the ones that only build for tests."""
    sources = {path: RustSource(path, (root / path).read_text(encoding="utf-8"))
               for path in paths if path.endswith(".rs")}
    test_files = {path for path in sources if is_test_path(path)}
    for source in sources.values():
        test_files.update(source.test_module_files())
    # A test module's own submodules are test code too.
    for path, source in sources.items():
        parent = Path(path).parent
        while parent != Path("."):
            if (parent.as_posix() + ".rs") in test_files:
                test_files.add(path)
                break
            parent = parent.parent
        source.test_file = path in test_files
    return sources


def python_comments(text):
    """(line, comment) for each comment token in Python source."""
    tokens = tokenize.generate_tokens(io.StringIO(text).readline)
    return [(token.start[0], token.string) for token in tokens
            if token.type == tokenize.COMMENT]


def hash_comments(text):
    """(line, comment) for shell and PowerShell lines with a `#` comment."""
    found = []
    for number, line in enumerate(text.splitlines(), start=1):
        match = re.search(r"(?:^|\s)(#.*)$", line)
        if match and not line.lstrip().startswith("#!"):
            found.append((number, match.group(1)))
    return found


def slash_comments(text):
    """(line, comment) for JavaScript `//` comments outside string literals."""
    found = []
    for number, line in enumerate(text.splitlines(), start=1):
        code = re.sub(r"'(?:\\.|[^'\\])*'|\"(?:\\.|[^\"\\])*\"|`(?:\\.|[^`\\])*`", "''", line)
        if (at := code.find("//")) >= 0:
            found.append((number, code[at:]))
    return found
