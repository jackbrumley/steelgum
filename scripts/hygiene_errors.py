"""Rules over error types: a Display message describes its own level only.

An error that both prints its cause and returns it from `source()` repeats
the cause in every printer that walks the chain, such as anyhow's `{:#}`.
`repeated_sources` flags a thiserror `#[error(...)]` message that
interpolates the field thiserror uses as the source: one marked `#[source]`
or `#[from]`, or one named `source`.
"""

import re

from hygiene_source import Finding, RustSource, line_of


ERROR_SOURCE_REPEATED = "error-source-repeated"

ERROR_ATTRIBUTE = re.compile(r"#\[\s*error\s*\(")
ATTRIBUTE = re.compile(r"\s*#\[")
SOURCE_ATTRIBUTE = re.compile(r"#\[\s*(?:source|from)\s*\]")
# The start of the item an `#[error]` attribute decorates: a struct or a variant.
ITEM_HEAD = re.compile(
    r"\s*(?:pub(?:\s*\([^)]*\))?\s+)?(?:struct\s+)?(\w+)\s*(?:<[^>{(]*>)?\s*")
PLACEHOLDER = re.compile(r"\{(?!\{)([^{}:]*)(?::[^{}]*)?\}")
FIELD_ACCESS = re.compile(r"(?<![\w.])\.(\w+)")
NAMED_ARGUMENT = re.compile(r"(?:^|,)\s*(\w+)\s*=(?!=)")
CLOSERS = {"(": ")", "[": "]", "{": "}", "<": ">"}


def _closing(code, open_index):
    """Index of the bracket that closes the one at `open_index`."""
    opener = code[open_index]
    closer = CLOSERS[opener]
    depth = 0
    for index in range(open_index, len(code)):
        if code[index] == opener:
            depth += 1
        elif code[index] == closer:
            depth -= 1
            if depth == 0:
                return index
    return len(code)


def _attributes_end(code, index):
    """Skip the attributes at `index`; return where the next one would start."""
    while match := ATTRIBUTE.match(code, index):
        index = _closing(code, match.end() - 1) + 1
    return index


def _split_top_level(code, start, end):
    """(start, end) spans of the comma-separated parts of code[start:end]."""
    parts = []
    depth = 0
    part_start = start
    for index in range(start, end):
        char = code[index]
        if char in "([{<":
            depth += 1
        elif char in ")]}>" and not (char == ">" and code[index - 1] == "-"):
            depth -= 1
        elif char == "," and depth == 0:
            parts.append((part_start, index))
            part_start = index + 1
    if code[part_start:end].strip():
        parts.append((part_start, end))
    return parts


def _source_fields(code, body_open):
    """Names of the fields thiserror treats as the source; tuple fields by index."""
    body_close = _closing(code, body_open)
    tuple_fields = code[body_open] == "("
    fields = set()
    for position, (start, end) in enumerate(_split_top_level(code, body_open + 1, body_close)):
        field = code[start:end]
        declaration = field[_attributes_end(field, 0):]
        name = str(position) if tuple_fields else re.match(
            r"\s*(?:pub(?:\s*\([^)]*\))?\s+)?(\w+)", declaration).group(1)
        if SOURCE_ATTRIBUTE.search(field[:len(field) - len(declaration)]) or name == "source":
            fields.add(name)
    return fields


def _format_arguments(text, start, end):
    """The format string and the argument text of `#[error(...)]` in text[start:end]."""
    literal = re.compile(r'\s*r(#*)"(.*?)"\1|\s*"((?:\\.|[^"\\])*)"', re.DOTALL)
    match = literal.match(text, start)
    if not match:
        return None, ""
    message = match.group(2) if match.group(2) is not None else match.group(3)
    return message, text[match.end():end]


def _interpolated_fields(message, arguments):
    """Fields a thiserror message prints, by name or tuple index."""
    named = {}
    positional = []
    for start, end in _split_top_level(arguments, 0, len(arguments)):
        part = arguments[start:end]
        if not part.strip():
            continue
        fields = set(FIELD_ACCESS.findall(part))
        if name := NAMED_ARGUMENT.match(part):
            named[name.group(1)] = fields
        else:
            positional.append(fields)
    printed = set()
    implicit = 0
    for placeholder in PLACEHOLDER.findall(message.replace("{{", "")):
        key = placeholder.strip()
        if key in named:
            printed |= named[key]
        elif key == "":
            if implicit < len(positional):
                printed |= positional[implicit]
            implicit += 1
        else:
            printed.add(key)
    return printed


def repeated_sources(source: RustSource):
    """`#[error]` messages that print the field thiserror returns from `source()`."""
    code = source.code
    for match in ERROR_ATTRIBUTE.finditer(code):
        attribute_close = _closing(code, match.end() - 1)
        message, arguments = _format_arguments(source.text, match.end(), attribute_close)
        if message is None:
            continue
        item = ITEM_HEAD.match(code, _attributes_end(code, attribute_close + 2))
        body_open = item.end() if item else -1
        if body_open < 0 or body_open >= len(code) or code[body_open] not in "({":
            continue
        fields = _source_fields(code, body_open)
        for field in sorted(_interpolated_fields(message, arguments) & fields):
            line = line_of(code, match.start())
            label = f"field {field}" if field.isdigit() else field
            yield Finding(ERROR_SOURCE_REPEATED, source.path, line,
                          f"#[error] prints its source ({label}), so chain printers repeat "
                          "it; describe this level only and let source() carry the cause.")
