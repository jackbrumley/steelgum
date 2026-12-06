"""The owner concern registry, `docs/registry/ownership.json`, read strictly.

The file is the one source of the [Ownership](../docs/ownership.md) register:
`scripts/registry_docs.py` writes that page's tables from it, and hygiene
rules read owner paths from it. `parse` checks the shape and every value and
reports every problem at once; `load` also requires each named path to exist.
Nothing is filled in: a missing required field, an unknown field, a repeated
UUID or name and a UUID that is not a canonical UUIDv7 are all errors.
"""

from dataclasses import dataclass
import json
import re
from pathlib import Path


REGISTRY_PATH = "docs/registry/ownership.json"
REGISTRY_VERSION = 1

NAME = re.compile(r"[a-z][a-z0-9]*(?:-[a-z0-9]+)*")
UUID_V7 = re.compile(r"[0-9a-f]{8}-[0-9a-f]{4}-7[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}")
DATE = re.compile(r"\d{4}-\d{2}-\d{2}")
# Entry points are code paths: `Type::function`, `module.function` in Python,
# or a call shape such as `SceneLighting::from(Lighting)`.
SYMBOL = re.compile(
    r"[A-Za-z_][A-Za-z0-9_]*(?:(?:::|\.)[A-Za-z_][A-Za-z0-9_]*)*(?:\([A-Za-z0-9_:, ]*\))?")
NAMED_USE_PATTERNS = {
    "symbol": SYMBOL,
    "command-line": re.compile(r"\S.*"),
    "mcp-tool": re.compile(r"steelgum_[a-z]+(?:_[a-z]+)*"),
    "editor-command": re.compile(r"[a-z_]+\.(?:[a-z_]+|\*)"),
    "kind-id": re.compile(r"steelgum\.[a-z]+(?:-[a-z]+)*"),
}
TEXT_USE = "text"

TOP_FIELDS = {"version", "groups", "concerns", "retired"}
GROUP_FIELDS = {"key", "title"}
CONCERN_REQUIRED = {"uuid", "name", "group", "concern", "owners", "use", "never", "tests"}
CONCERN_OPTIONAL = {"review_only", "split_fix"}
OWNER_REQUIRED, OWNER_OPTIONAL = {"files"}, {"note"}
FILE_REQUIRED, FILE_OPTIONAL = {"path"}, {"detail"}
NAMED_USE_REQUIRED, NAMED_USE_OPTIONAL = {"kind", "name"}, {"detail", "defined_in"}
TEXT_USE_FIELDS = {"kind", "text"}
RETIRED_FIELDS = {"uuid", "name", "on", "reason"}


class RegistryError(ValueError):
    """The registry file is malformed or names something that does not exist."""

    def __init__(self, problems):
        self.problems = list(problems)
        listing = "\n".join(f"  {problem}" for problem in self.problems)
        super().__init__(f"{REGISTRY_PATH} has {len(self.problems)} problems:\n{listing}")


@dataclass(frozen=True)
class Group:
    key: str
    title: str


@dataclass(frozen=True)
class OwnerFile:
    path: str
    detail: str | None


@dataclass(frozen=True)
class Owner:
    files: tuple
    note: str | None


@dataclass(frozen=True)
class Use:
    """An entry point. `kind` is `text` for prose, with `name` holding it."""

    kind: str
    name: str
    detail: str | None
    defined_in: str | None


@dataclass(frozen=True)
class Concern:
    uuid: str
    name: str
    group: str
    concern: str
    owners: tuple
    use: tuple
    never: str
    tests: tuple
    review_only: str | None
    split_fix: str | None
    line: int

    @property
    def is_split(self):
        return len(self.owners) > 1

    def owner_paths(self):
        """Every owner path, the first owner's first."""
        return [file.path for owner in self.owners for file in owner.files]

    def named_paths(self):
        """Every path the concern names: owners, `defined_in` entries and tests."""
        paths = self.owner_paths()
        paths.extend(entry.defined_in for entry in self.use if entry.defined_in)
        paths.extend(self.tests)
        return paths


@dataclass(frozen=True)
class Retired:
    uuid: str
    name: str
    on: str
    reason: str


@dataclass(frozen=True)
class Registry:
    groups: tuple
    concerns: tuple
    retired: tuple

    def concern(self, uuid):
        for concern in self.concerns:
            if concern.uuid == uuid:
                return concern
        raise KeyError(f"{REGISTRY_PATH} has no concern {uuid}")


class _Checker:
    """Collects problems while reading, so one run reports all of them."""

    def __init__(self):
        self.problems = []

    def fail(self, where, message):
        self.problems.append(f"{where}: {message}")

    def fields(self, where, value, required, optional=frozenset()):
        if not isinstance(value, dict):
            self.fail(where, "must be an object.")
            return False
        missing = sorted(required - set(value))
        unknown = sorted(set(value) - required - optional)
        if missing:
            self.fail(where, f"is missing {', '.join(missing)}.")
        if unknown:
            self.fail(where, f"has unknown fields {', '.join(unknown)}.")
        return not missing

    def text(self, where, value, single_line=True):
        """Non-empty text; table cells also refuse a line break and `|`."""
        if not isinstance(value, str) or not value.strip() or value != value.strip():
            self.fail(where, "must be non-empty text without surrounding spaces.")
            return None
        if single_line and ("\n" in value or "|" in value):
            self.fail(where, "must stay on one line and hold no `|`, because it fills a table cell.")
        return value

    def optional_text(self, where, data, key):
        return self.text(f"{where}.{key}", data[key]) if key in data else None

    def path(self, where, value):
        text = self.text(where, value)
        if text is not None and (text.startswith("/") or text.endswith("/") or "\\" in text
                                 or any(part in ("", ".", "..") for part in text.split("/"))):
            self.fail(where, f"{text!r} must be a relative path from the repository root.")
        return text

    def items(self, where, value, allow_empty):
        if not isinstance(value, list):
            self.fail(where, "must be a list.")
            return []
        if not value and not allow_empty:
            self.fail(where, "must not be empty.")
        return value


def _line_of_uuid(text, uuid):
    needle = f'"{uuid}"'
    for number, line in enumerate(text.splitlines(), start=1):
        if needle in line:
            return number
    return 0


def _read_owner(checker, where, data):
    if not checker.fields(where, data, OWNER_REQUIRED, OWNER_OPTIONAL):
        return Owner((), None)
    files = []
    for index, item in enumerate(checker.items(f"{where}.files", data["files"], False)):
        place = f"{where}.files[{index}]"
        if checker.fields(place, item, FILE_REQUIRED, FILE_OPTIONAL):
            files.append(OwnerFile(checker.path(f"{place}.path", item["path"]),
                                   checker.optional_text(place, item, "detail")))
    return Owner(tuple(files), checker.optional_text(where, data, "note"))


def _read_use(checker, where, data):
    if not isinstance(data, dict) or data.get("kind") not in (*NAMED_USE_PATTERNS, TEXT_USE):
        checker.fail(where, "must be an object whose kind is one of "
                     f"{', '.join((*NAMED_USE_PATTERNS, TEXT_USE))}.")
        return None
    if data["kind"] == TEXT_USE:
        if not checker.fields(where, data, TEXT_USE_FIELDS):
            return None
        return Use(TEXT_USE, checker.text(f"{where}.text", data["text"]), None, None)
    if not checker.fields(where, data, NAMED_USE_REQUIRED, NAMED_USE_OPTIONAL):
        return None
    name = checker.text(f"{where}.name", data["name"])
    if name is not None and not NAMED_USE_PATTERNS[data["kind"]].fullmatch(name):
        checker.fail(f"{where}.name", f"{name!r} is not a valid {data['kind']}.")
    defined_in = None
    if "defined_in" in data:
        if data["kind"] != "symbol":
            checker.fail(f"{where}.defined_in", "is only for a symbol.")
        defined_in = checker.path(f"{where}.defined_in", data["defined_in"])
    return Use(data["kind"], name, checker.optional_text(where, data, "detail"), defined_in)


def _read_concern(checker, where, data, text):
    if not checker.fields(where, data, CONCERN_REQUIRED, CONCERN_OPTIONAL):
        return None
    uuid = data["uuid"]
    if not isinstance(uuid, str) or not UUID_V7.fullmatch(uuid):
        checker.fail(f"{where}.uuid", f"{uuid!r} is not a lowercase canonical UUIDv7.")
    name = data["name"]
    if not isinstance(name, str) or not NAME.fullmatch(name):
        checker.fail(f"{where}.name", f"{name!r} must be lowercase words joined by hyphens.")
    owners = tuple(_read_owner(checker, f"{where}.owners[{index}]", item)
                   for index, item in enumerate(checker.items(f"{where}.owners", data["owners"],
                                                              False)))
    uses = tuple(_read_use(checker, f"{where}.use[{index}]", item)
                 for index, item in enumerate(checker.items(f"{where}.use", data["use"], False)))
    tests = tuple(checker.path(f"{where}.tests[{index}]", item)
                  for index, item in enumerate(checker.items(f"{where}.tests", data["tests"],
                                                             True)))
    concern = Concern(
        uuid=uuid, name=name, group=data["group"],
        concern=checker.text(f"{where}.concern", data["concern"]),
        owners=owners, use=tuple(item for item in uses if item is not None),
        never=checker.text(f"{where}.never", data["never"]), tests=tests,
        review_only=checker.optional_text(where, data, "review_only"),
        split_fix=checker.optional_text(where, data, "split_fix"),
        line=_line_of_uuid(text, uuid) if isinstance(uuid, str) else 0)
    if concern.is_split and concern.split_fix is None:
        checker.fail(where, "has more than one owner, so it needs split_fix: how the split ends.")
    if not concern.is_split and concern.split_fix is not None:
        checker.fail(f"{where}.split_fix", "is only for a concern with more than one owner.")
    paths = concern.owner_paths()
    repeated = sorted({path for path in paths if path is not None and paths.count(path) > 1})
    if repeated:
        checker.fail(f"{where}.owners", f"names {', '.join(repeated)} more than once.")
    return concern


def _read_groups(checker, data):
    groups = []
    for index, item in enumerate(checker.items("groups", data, False)):
        where = f"groups[{index}]"
        if not checker.fields(where, item, GROUP_FIELDS):
            continue
        if not isinstance(item["key"], str) or not NAME.fullmatch(item["key"]):
            checker.fail(f"{where}.key", f"{item['key']!r} must be lowercase words joined by "
                         "hyphens.")
        groups.append(Group(item["key"], checker.text(f"{where}.title", item["title"])))
    return tuple(groups)


def _read_retired(checker, data):
    retired = []
    for index, item in enumerate(checker.items("retired", data, True)):
        where = f"retired[{index}]"
        if not checker.fields(where, item, RETIRED_FIELDS):
            continue
        if not isinstance(item["uuid"], str) or not UUID_V7.fullmatch(item["uuid"]):
            checker.fail(f"{where}.uuid", f"{item['uuid']!r} is not a lowercase canonical UUIDv7.")
        if not isinstance(item["on"], str) or not DATE.fullmatch(item["on"]):
            checker.fail(f"{where}.on", "must be a date written YYYY-MM-DD.")
        retired.append(Retired(item["uuid"], checker.text(f"{where}.name", item["name"]),
                               item["on"], checker.text(f"{where}.reason", item["reason"])))
    return tuple(retired)


def _repeats(values):
    return sorted({value for value in values if isinstance(value, str) and values.count(value) > 1})


def _check_relations(checker, registry):
    group_keys = [group.key for group in registry.groups]
    for label, values in (("group key", group_keys),
                          ("group title", [group.title for group in registry.groups]),
                          ("concern name", [concern.name for concern in registry.concerns]),
                          ("UUID", [item.uuid for item in (*registry.concerns, *registry.retired)])):
        for value in _repeats(values):
            checker.fail("registry", f"{label} {value!r} is used more than once.")
    for concern in registry.concerns:
        if concern.group not in group_keys:
            checker.fail(f"concern {concern.name}", f"names unknown group {concern.group!r}.")
    for group in registry.groups:
        if not any(concern.group == group.key and not concern.is_split
                   for concern in registry.concerns):
            checker.fail(f"group {group.key}", "has no concern with a single owner, so its "
                         "table would be empty.")


def parse(text):
    """The registry in `text`, or a `RegistryError` naming every problem."""
    try:
        data = json.loads(text)
    except json.JSONDecodeError as error:
        raise RegistryError([f"invalid JSON: {error}"]) from None
    checker = _Checker()
    if not checker.fields("registry", data, TOP_FIELDS):
        raise RegistryError(checker.problems)
    if data["version"] != REGISTRY_VERSION:
        checker.fail("version", f"must be {REGISTRY_VERSION}, found {data['version']!r}.")
    groups = _read_groups(checker, data["groups"])
    concerns = tuple(concern for concern in (
        _read_concern(checker, f"concerns[{index}]", item, text)
        for index, item in enumerate(checker.items("concerns", data["concerns"], False)))
        if concern is not None)
    registry = Registry(groups, concerns, _read_retired(checker, data["retired"]))
    _check_relations(checker, registry)
    if checker.problems:
        raise RegistryError(checker.problems)
    return registry


def missing_paths(registry, root):
    """(concern, path) for each named path that does not exist under `root`."""
    return [(concern, path) for concern in registry.concerns
            for path in concern.named_paths() if not (Path(root) / path).exists()]


def read(root):
    """The registry's text and its parsed form, without the path check."""
    text = (Path(root) / REGISTRY_PATH).read_text(encoding="utf-8")
    return text, parse(text)


def load(root):
    """The registry, refusing one that names a path that does not exist."""
    _, registry = read(root)
    missing = missing_paths(registry, root)
    if missing:
        raise RegistryError([f"concern {concern.name}: {path} does not exist."
                             for concern, path in missing])
    return registry
