"""Errors shown to people go through `ErrorChain`, which prints every cause.

An error's `Display` describes its own level only (`error-source-repeated`),
so `{error}` or `error.to_string()` shows a person or an agent the outer
message and drops the cause. `errors_shown_without_chain` flags, outside test
code and outside `ErrorChain` itself:

- a format macro (logs, CLI output, status text, MCP error text, panics)
  whose format string shows a value named `error`, `err` or `e` with `{}`;
- `.to_string()` on such a name, and `map_err(ToString::to_string)`.

The rule cannot see types, so it goes by name: a value that is already text
is named `message`, `problem` or `reason`, never `error`. `{:?}` and anyhow's
chain form `{:#}` pass.
"""

import re

from hygiene_errors import _closing, _split_top_level
from hygiene_source import Finding, RustSource, line_of


ERROR_SHOWN_WITHOUT_CHAIN = "error-shown-without-chain"

# `ErrorChain` is the one place that prints an error with `{}`.
ERROR_CHAIN_OWNER = "crates/steelgum-platform/src/error_chain.rs"
ERROR_NAMES = ("e", "err", "error")
# The format macros, each with the index of its format string argument.
FORMAT_MACROS = {
    "format": 0, "format_args": 0, "print": 0, "println": 0, "eprint": 0,
    "eprintln": 0, "panic": 0, "unreachable": 0, "anyhow": 0, "bail": 0,
    "write": 1, "writeln": 1, "ensure": 1,
}
FORMAT_MACRO = re.compile(r"(?<![\w])(" + "|".join(FORMAT_MACROS) + r")!\s*\(")
STRING_LITERAL = re.compile(r'r(#*)"(.*?)"\1|"((?:\\.|[^"\\])*)"', re.DOTALL)
PLACEHOLDER = re.compile(r"\{(?!\{)([^{}:]*)(?::([^{}]*))?\}")
NAMED_ARGUMENT = re.compile(r"(\w+)\s*=(?!=)\s*(.*)", re.DOTALL)
ERROR_TO_STRING = re.compile(
    r"(?<![\w.])(?:" + "|".join(ERROR_NAMES) + r")\s*\.\s*to_string\s*\(\s*\)"
    r"|\bmap_err\s*\(\s*ToString::to_string\s*\)")
MESSAGE = ("an error shown with {} or .to_string() drops its causes; format it with "
           "steelgum_platform::error_chain::ErrorChain. Name a value that is already text "
           "message, problem or reason.")


def _is_error_name(argument):
    """A bare error name, such as `error`, `&err` or `*e`."""
    return argument.strip().lstrip("&*").strip() in ERROR_NAMES


def displayed_errors(message, arguments):
    """How many placeholders in `message` show an error name with `{}`."""
    positional = []
    named = {}
    for argument in arguments:
        if match := NAMED_ARGUMENT.fullmatch(argument.strip()):
            named[match.group(1)] = match.group(2)
        else:
            positional.append(argument)
    shown = 0
    implicit = 0
    for placeholder in PLACEHOLDER.finditer(message.replace("{{", "")):
        key = placeholder.group(1).strip()
        spec = placeholder.group(2) or ""
        if key == "":
            value = positional[implicit] if implicit < len(positional) else ""
            implicit += 1
        elif key.isdigit():
            value = positional[int(key)] if int(key) < len(positional) else ""
        else:
            value = named.get(key, key)
        if _is_error_name(value) and "?" not in spec and "#" not in spec:
            shown += 1
    return shown


def _format_string(source, start, end):
    """The format string when code[start:end] is exactly one string literal."""
    literal = STRING_LITERAL.match(source.text, start)
    if not literal or literal.end() != end:
        return None
    return literal.group(2) if literal.group(2) is not None else literal.group(3)


def errors_shown_without_chain(source: RustSource):
    """Errors formatted with `{}` or `.to_string()` outside `ErrorChain`."""
    if source.path == ERROR_CHAIN_OWNER:
        return
    code = source.code
    for match in FORMAT_MACRO.finditer(code):
        line = line_of(code, match.start())
        if source.is_test(line):
            continue
        parts = _split_top_level(code, match.end(), _closing(code, match.end() - 1))
        index = FORMAT_MACROS[match.group(1)]
        if index >= len(parts):
            continue
        start, end = parts[index]
        part = code[start:end]
        start += len(part) - len(part.lstrip())
        end -= len(part) - len(part.rstrip())
        message = _format_string(source, start, end)
        if message is None:
            continue
        arguments = [source.text[a:b] for a, b in parts[index + 1:]]
        for _ in range(displayed_errors(message, arguments)):
            yield Finding(ERROR_SHOWN_WITHOUT_CHAIN, source.path, line, MESSAGE)
    for match in ERROR_TO_STRING.finditer(code):
        line = line_of(code, match.start())
        if not source.is_test(line):
            yield Finding(ERROR_SHOWN_WITHOUT_CHAIN, source.path, line, MESSAGE)
