"""Rules over Rust code: lint bypasses, compatibility leftovers, silent
fallbacks, panicking unwraps, the per-user folder owner and test executables.

Each check takes a `RustSource` and returns `Finding`s. Comments and string
contents are already blanked from `source.code`, so a pattern in a message or
a doc comment does not count as code.
"""

import re

from hygiene_source import Finding, RustSource, item_end, line_of


LINT_BYPASS = "lint-bypass-reason"
BACKWARD_COMPATIBILITY = "backward-compatibility-forbidden"
SILENT_FALLBACK = "silent-fallback"
UNWRAP = "unwrap-ledger"

LINT_ATTRIBUTE = re.compile(r"#!?\[\s*(?:cfg_attr\s*\([^\]]*?)?\b(allow|expect)\s*\(")
RUSTFMT_SKIP = re.compile(r"#!?\[\s*rustfmt::skip\b")


def _attribute_text(code, start):
    """The full `#[...]` attribute starting at `start`, across lines."""
    depth = 0
    for index in range(start, len(code)):
        if code[index] == "[":
            depth += 1
        elif code[index] == "]":
            depth -= 1
            if depth == 0:
                return code[start:index + 1]
    return code[start:]


def lint_bypasses(source: RustSource):
    """`#[allow]`/`#[expect]` need `reason = "..."`; `rustfmt::skip` is forbidden."""
    for match in LINT_ATTRIBUTE.finditer(source.code):
        attribute = _attribute_text(source.code, match.start())
        if not re.search(r"\breason\s*=\s*\"", attribute):
            yield Finding(LINT_BYPASS, source.path, line_of(source.code, match.start()),
                          f"#[{match.group(1)}(...)] needs reason = \"...\" saying why the "
                          "lint does not apply here.")
    for match in RUSTFMT_SKIP.finditer(source.code):
        yield Finding(LINT_BYPASS, source.path, line_of(source.code, match.start()),
                      "rustfmt::skip is forbidden; let rustfmt format the code.")
    for line, comment in source.comments.items():
        if "rustfmt::skip" in comment:
            yield Finding(LINT_BYPASS, source.path, line,
                          "rustfmt::skip is forbidden; let rustfmt format the code.")


# Words that mark code kept alive for an older shape of the code or data.
COMPATIBILITY_WORDS = {"legacy", "compat", "shim", "shims", "deprecated"}
COMPATIBILITY_COMMENT = re.compile(
    r"\b(?:legacy|shims?|compat|deprecated)\b|\bbackwards?[- ]compatib", re.IGNORECASE)
IDENTIFIER = re.compile(r"\b[A-Za-z_][A-Za-z0-9_]*\b")
ITEM_NAME = re.compile(r"\b(?:fn|struct|enum|mod|const|static|type|trait|union)\s+(\w+)")
# `pub`, `pub(crate)`, `pub(super)` and `pub(in path)` re-exports that rename.
PUB_USE_ALIAS = re.compile(
    r"(?<![\w)])(pub(?:\s*\(\s*(?:crate|super|self|in\s+[\w:]+)\s*\))?)\s+use\b"
    r"[^;]*?\bas\s+(?!_\b)(\w+)")
HIDDEN_PUB_USE = re.compile(r"#\[\s*doc\s*\(\s*hidden\s*\)\s*\]\s*pub\s+use\b")
DEPRECATED_ATTRIBUTE = re.compile(r"#\[\s*deprecated\b")
# Versioned migrations of shipped project data are supported (AGENTS.md):
# a kind's `fn migrations()` and `fn migrate_*` bodies, and migration files.
MIGRATION_FUNCTION = re.compile(r"\bfn\s+(?:migrations|migrate\w*)\s*[<(]")


def identifier_segments(name):
    """Lower-case words of a snake_case or CamelCase identifier."""
    spaced = re.sub(r"(?<=[a-z0-9])(?=[A-Z])", "_", name)
    return [part.lower() for part in spaced.split("_") if part]


def migration_lines(source: RustSource):
    if "migration" in source.path.rsplit("/", 1)[-1]:
        return set(range(1, source.code.count("\n") + 2))
    lines = set()
    for match in MIGRATION_FUNCTION.finditer(source.code):
        end = item_end(source.code, match.start())
        lines.update(range(line_of(source.code, match.start()),
                           line_of(source.code, end) + 1))
    return lines


def backward_compatibility(source: RustSource):
    """Re-export aliases, deprecations and names or comments that keep old code."""
    exempt = migration_lines(source)

    def finding(line, message):
        if not source.is_test(line) and line not in exempt:
            return Finding(BACKWARD_COMPATIBILITY, source.path, line, message)
        return None

    found = []
    for pattern, message in (
        (PUB_USE_ALIAS, "{0} use ... as {1} gives an item a second name; "
                        "rename the item and update its callers."),
        (HIDDEN_PUB_USE, "#[doc(hidden)] pub use keeps an old path alive; "
                         "update the callers and remove it."),
        (DEPRECATED_ATTRIBUTE, "#[deprecated] keeps an old API alive; "
                               "update the callers and remove it."),
    ):
        for match in pattern.finditer(source.code):
            text = message.format(*match.groups())
            found.append(finding(line_of(source.code, match.start()), text))
    for line, code in source.code_lines():
        for match in IDENTIFIER.finditer(code):
            words = identifier_segments(match.group(0))
            hit = COMPATIBILITY_WORDS.intersection(words)
            if hit:
                found.append(finding(line, f"{match.group(0)} names {sorted(hit)[0]} code; "
                                           "describe the code as it is and remove old paths."))
        for match in ITEM_NAME.finditer(code):
            words = identifier_segments(match.group(1))
            if words and (words[0] == "old" or words[-1] == "old"):
                found.append(finding(line, f"{match.group(1)} keeps an old version of an "
                                           "item; replace the item and update its callers."))
    for line, comment in source.comments.items():
        if match := COMPATIBILITY_COMMENT.search(comment):
            found.append(finding(line, f"comment mentions \"{match.group(0)}\"; describe the "
                                       "code as it is and remove compatibility paths."))
    # One finding per line keeps the ledger counts readable.
    unique = {}
    for item in found:
        if item and item.line not in unique:
            unique[item.line] = item
    return sorted(unique.values(), key=lambda item: item.line)


UNWRAP_OR_DEFAULT = re.compile(r"\.unwrap_or_default\s*\(\s*\)")
DISCARDED_OK = re.compile(r"\.ok\s*\(\s*\)\s*;")
IGNORED_BINDING = re.compile(r"\blet\s+_\s*=")
IO_CALL = re.compile(
    r"\bfs::|\bwrite(?:ln)?!\s*\(|\.write(?:_all)?\s*\(|\.flush\s*\(|\.sync_all\s*\("
    r"|\bremove_(?:file|dir(?:_all)?)\s*\(|\bcreate_dir(?:_all)?\s*\(|\brename\s*\("
    r"|\bcopy\s*\(|\bset_permissions\s*\(")
# A statement that keeps the value: a binding, an assignment or a return.
BINDS_VALUE = re.compile(r"^\s*(?:let|return|break)\b|(?<![=!<>])=(?![=>])")
UNWRAP_OR = re.compile(r"\.unwrap_or\s*\(")
PARSE_OR_READ = re.compile(
    r"\b(?:parse(?:\s*::\s*<[^>]*>)?|from_str|from_slice|from_reader|from_value"
    r"|read(?:_to_string|_to_end|_dir|_line)?|var)\s*\(")


def _statement_start(code, index):
    """Start of the statement or block-level expression containing `index`."""
    return max(code.rfind(";", 0, index), code.rfind("{", 0, index),
               code.rfind("}", 0, index)) + 1


# Writing into a String cannot fail, so `let _ = writeln!(text, ...)` is fine.
FORMAT_MACRO = re.compile(r"^\s*write(?:ln)?!\s*\(\s*(?:&\s*mut\s+)?(\w+)\s*,")
STRING_INIT = re.compile(r"^\s*(?:String::(?:new|with_capacity|from)\s*\(|format!\s*\()")
FUNCTION_START = re.compile(r"\bfn\s+\w+")


def _function_start(code, index):
    starts = [match.start() for match in FUNCTION_START.finditer(code, 0, index)]
    return starts[-1] if starts else 0


def _string_functions(code):
    """Functions in the file declared to return String."""
    return set(re.findall(r"\bfn\s+(\w+)\s*(?:<[^>{]*>)?\s*\([^{;]*?\)\s*->\s*String\b",
                          code))


def _final_call(init):
    """The function called last in an initializer such as `a.b().name(x)`."""
    init = init.rstrip()
    if not init.endswith(")"):
        return None
    depth = 0
    for index in range(len(init) - 1, -1, -1):
        depth += {")": 1, "(": -1}.get(init[index], 0)
        if depth == 0:
            name = re.search(r"(\w+)\s*$", init[:index])
            return name.group(1) if name else None
    return None


def _is_string_local(code, start, index, name, hops=3):
    """Whether `name` is a String in the function code[start:index].

    Conservative: a `String` or `&mut String` parameter or annotation, a
    String constructor or format!, a rebinding of such a local, or a call to
    a function in this file declared to return String."""
    scope = code[start:index]
    if re.search(rf"\b{name}\s*:\s*(?:&\s*mut\s+)?String\b", scope):
        return True
    bindings = list(re.finditer(rf"\blet\s+(?:mut\s+)?{name}\s*=", scope))
    if not bindings:
        return False
    binding = bindings[-1]
    init_end = item_end(code, start + binding.end())
    init = code[start + binding.end():init_end].rstrip().rstrip(";")
    if STRING_INIT.match(init):
        return True
    alias = re.fullmatch(r"\s*(\w+)\s*", init)
    if alias and hops:
        return _is_string_local(code, start, start + binding.start(), alias.group(1), hops - 1)
    return _final_call(init) in _string_functions(code)


def writes_to_string(code, index, head):
    """`head` is only a write!/writeln! into a local String."""
    macro = FORMAT_MACRO.match(head)
    if not macro or IO_CALL.search(head[macro.end():]):
        return False
    return _is_string_local(code, _function_start(code, index), index, macro.group(1))


def _receiver(code, index):
    """The method chain that ends at `index`, as in `text.trim().parse::<u8>()`."""
    closers = {")": "(", "]": "[", ">": "<"}
    depth = []
    cursor = index
    while cursor > 0:
        char = code[cursor - 1]
        # `>` closes generics only before a call or path, as in `parse::<u8>()`.
        closes = char in ")]" or (char == ">" and code[cursor:cursor + 1] in ("(", ":"))
        if closes:
            depth.append(closers[char])
        elif depth:
            if char == depth[-1]:
                depth.pop()
        elif char.isspace():
            # A chain may continue on the next line: `value\n    .method()`.
            ahead = code[cursor:].lstrip()
            if not ahead.startswith((".", "?")):
                break
        elif not (char.isalnum() or char in "_.:?&*"):
            break
        cursor -= 1
    return code[cursor:index]


def silent_fallbacks(source: RustSource):
    """Errors and missing values that turn into defaults nobody chose."""
    code = source.code
    hits = []
    for match in UNWRAP_OR_DEFAULT.finditer(code):
        hits.append((match.start(), "unwrap_or_default() turns a failure into a default; "
                                    "handle or report the error."))
    for match in DISCARDED_OK.finditer(code):
        head = code[_statement_start(code, match.start()):match.start()]
        if BINDS_VALUE.search(head):
            continue
        hits.append((match.start(), ".ok(); discards an error; handle or report it."))
    for match in IGNORED_BINDING.finditer(code):
        end = item_end(code, match.end())
        head = re.split(r"[|{]", code[match.end():end], maxsplit=1)[0]
        if IO_CALL.search(head) and not writes_to_string(code, match.end(), head):
            hits.append((match.start(), "let _ = discards the result of an I/O call; "
                                        "handle or report the error."))
    for match in UNWRAP_OR.finditer(code):
        if PARSE_OR_READ.search(_receiver(code, match.start())):
            hits.append((match.start(), ".unwrap_or( replaces a failed parse or read with a "
                                        "default; report the error."))
    for offset, message in hits:
        line = line_of(code, offset)
        if not source.is_test(line):
            yield Finding(SILENT_FALLBACK, source.path, line, message)


PANICKING_UNWRAP = re.compile(r"\.(unwrap)\s*\(\s*\)|\.(expect)\s*\(")


def unwraps(source: RustSource):
    """`.unwrap()` and `.expect(` outside test code."""
    for match in PANICKING_UNWRAP.finditer(source.code):
        line = line_of(source.code, match.start())
        if not source.is_test(line):
            name = match.group(1) or match.group(2)
            yield Finding(UNWRAP, source.path, line,
                          f".{name}() panics on failure; return or report the error.")


USER_FOLDER_OWNER = "user-folder-owner"
USER_FOLDER_CRATE = "crates/steelgum-platform/src/user_folders.rs"
# The variables that name per-user folders, as whole string literals. Other
# XDG variables, such as XDG_SESSION_TYPE, name no folder.
USER_FOLDER_VARIABLE = re.compile(
    r'"(XDG_[A-Z_]*(?:HOME|DIRS?)|APPDATA|LOCALAPPDATA|HOME|USERPROFILE|STEELGUM_STATE_DIR)"')
USER_FOLDER_CALL = re.compile(r"\b(?:dirs(?:_next|_sys)?\s*::|home_dir\s*\()")


def user_folder_owner(source: RustSource):
    """Only `steelgum_platform::user_folders` reads the variables that name per-user folders."""
    if source.path == USER_FOLDER_CRATE:
        return
    for match in USER_FOLDER_VARIABLE.finditer(source.text):
        # String contents are blanked in code, so a literal keeps only its
        # opening quote there. Anything else is a comment or a longer string.
        if source.code[match.start()] == '"' and source.code[match.end() - 1] == '"':
            yield Finding(USER_FOLDER_OWNER, source.path, line_of(source.text, match.start()),
                          f"{match.group(1)} names a per-user folder; use "
                          "steelgum_platform::user_folders instead.")
    for match in USER_FOLDER_CALL.finditer(source.code):
        yield Finding(USER_FOLDER_OWNER, source.path, line_of(source.code, match.start()),
                      "Resolve per-user folders through steelgum_platform::user_folders, not "
                      f"{match.group(0).strip()}.")


TEST_EXECUTABLE_WRITE = "test-executable-write"
TEST_EXECUTABLE_HELPER = "steelgum_platform::test_support::write_executable"
# `Permissions::from_mode(..)`, `PermissionsExt::set_mode(..)` and the
# `OpenOptionsExt`/`DirBuilderExt` `.mode(..)` builders. A bare `.mode()`
# reads a mode and is fine.
MODE_CALL = re.compile(r"(?:\bfrom_mode|\bset_mode|\.\s*mode)\s*\(")
CHMOD_COMMAND = re.compile(r'\bCommand\s*::\s*new\s*\(\s*"(?:/(?:usr/)?bin/)?chmod"\s*\)')
INTEGER_LITERAL = re.compile(
    r"(0o[0-7_]+|0x[0-9a-fA-F_]+|0b[01_]+|[0-9][0-9_]*)(?:[iu](?:8|16|32|64|128|size))?")
EXECUTE_BITS = 0o111


def _call_argument(code, open_index):
    """The text between the parenthesis at `open_index` and its match."""
    depth = 0
    for index in range(open_index, len(code)):
        if code[index] == "(":
            depth += 1
        elif code[index] == ")":
            depth -= 1
            if depth == 0:
                return code[open_index + 1:index]
    return code[open_index + 1:]


def _mode_value(argument):
    """The mode an integer literal names, or None for any other expression."""
    match = INTEGER_LITERAL.fullmatch(argument.strip())
    if match is None:
        return None
    digits = match.group(1).replace("_", "")
    return int(digits, 0) if digits[:2] in {"0o", "0x", "0b"} else int(digits, 10)


def test_executable_writes(source: RustSource):
    """Test code makes a program it runs only through the shared helper.

    A test thread that holds a file open for writing while another thread
    forks hands that handle to the child, and running the file then fails
    with "text file busy" (ETXTBSY). The helper writes from a child shell.
    """
    for match in MODE_CALL.finditer(source.code):
        line = line_of(source.code, match.start())
        if not source.is_test(line):
            continue
        argument = _call_argument(source.code, match.end() - 1)
        if not argument.strip():
            continue
        mode = _mode_value(argument)
        if mode is None:
            yield Finding(TEST_EXECUTABLE_WRITE, source.path, line,
                          "Test code sets a file mode from an expression; write a mode "
                          f"literal, or write a program with {TEST_EXECUTABLE_HELPER}.")
        elif mode & EXECUTE_BITS:
            yield Finding(TEST_EXECUTABLE_WRITE, source.path, line,
                          f"Test code marks a file executable ({oct(mode)}); write it with "
                          f"{TEST_EXECUTABLE_HELPER} so running it cannot fail with ETXTBSY.")
    for match in CHMOD_COMMAND.finditer(source.text):
        line = line_of(source.text, match.start())
        # Comments and string contents are blanked in code, so a match that
        # starts in code is a call, not text inside a comment or a string.
        if source.code[match.start()] == "C" and source.is_test(line):
            yield Finding(TEST_EXECUTABLE_WRITE, source.path, line,
                          f"Test code runs chmod; write the program with "
                          f"{TEST_EXECUTABLE_HELPER} so running it cannot fail with ETXTBSY.")
