"""Rules that keep the owner concern registry true (docs/registry/ownership.json).

- `owner-path`: every path a concern names exists, and every symbol entry
  point is defined in an owner file (or in the file its `defined_in` names).
- `split-ownership`: each concern with more than one owner. Ledgered against
  the registry file, so the split list only shrinks.
- `generated-out-of-date`: a generated file or section that differs from what
  `scripts/registry_docs.py --write` produces.
"""

import re
from pathlib import Path

import registry_data
import registry_docs
from hygiene_source import Finding


OWNER_PATH = "owner-path"
SPLIT_OWNERSHIP = "split-ownership"
GENERATED_OUT_OF_DATE = "generated-out-of-date"

SOURCE_SUFFIXES = (".rs", ".py")
# A Rust file that is a crate root or a `mod.rs` owns its folder's other
# files only through their own entries, so it searches just itself.
CRATE_ROOTS = ("lib.rs", "main.rs")
RUST_ITEM = r"\b(?:fn|struct|enum|trait|const|static|type|mod)\s+{name}\b"
PYTHON_ITEM = r"^[ \t]*(?:def|class)\s+{name}\b|^{name}\s*(?::[^=\n]*)?="
CAMEL_CASE = re.compile(r"[A-Z][A-Za-z0-9]*")


def module_files(root, path):
    """The source files an owner path stands for.

    A folder stands for every source file in it. `name.rs` also stands for
    its submodules in `name/`, because a Rust module owns its children; a
    `mod.rs` stands for its folder. `lib.rs` and `main.rs` stand for
    themselves alone, since every module of the crate sits beside them.
    """
    full = Path(root) / path
    if full.is_dir():
        return sorted(item for item in full.rglob("*") if item.suffix in SOURCE_SUFFIXES)
    if full.name == "mod.rs":
        return module_files(root, str(Path(path).parent))
    files = [full]
    if full.suffix == ".rs" and full.name not in CRATE_ROOTS and full.with_suffix("").is_dir():
        files.extend(module_files(root, str(Path(path).with_suffix(""))))
    return files


def symbol_candidates(name):
    """Names to look for: the last segment, then its type for an enum variant.

    `SceneLighting::from(Lighting)` looks for `from`; `RunMode::Playtest`
    finds no item named `Playtest`, so it looks for the type `RunMode`.
    """
    segments = re.split(r"::|\.", name.split("(", 1)[0])
    candidates = [segments[-1]]
    if len(segments) > 1 and CAMEL_CASE.fullmatch(segments[-2]) \
            and CAMEL_CASE.fullmatch(segments[-1]):
        candidates.append(segments[-2])
    return candidates


def defines(text, suffix, name):
    pattern = (RUST_ITEM if suffix == ".rs" else PYTHON_ITEM).format(name=re.escape(name))
    return re.search(pattern, text, re.MULTILINE) is not None


def undefined_symbols(registry, root):
    """(concern, entry) for each symbol no owner file, or `defined_in`, defines."""
    texts = {}

    def text_of(file):
        if file not in texts:
            texts[file] = file.read_text(encoding="utf-8")
        return texts[file]

    missing = []
    for concern in registry.concerns:
        owner_files = [file for path in concern.owner_paths()
                       for file in module_files(root, path)]
        for entry in concern.use:
            if entry.kind != "symbol":
                continue
            files = module_files(root, entry.defined_in) if entry.defined_in else owner_files
            if not any(defines(text_of(file), file.suffix, candidate)
                       for candidate in symbol_candidates(entry.name) for file in files):
                missing.append((concern, entry))
    return missing


def owner_paths(registry, root):
    path = registry_data.REGISTRY_PATH
    for concern, missing in registry_data.missing_paths(registry, root):
        yield Finding(OWNER_PATH, path, concern.line,
                      f"concern {concern.name} names {missing}, which does not exist. Fix the "
                      "path, or move the concern with its owner.")
    for concern, entry in undefined_symbols(registry, root):
        where = entry.defined_in or "its owner files"
        yield Finding(OWNER_PATH, path, concern.line,
                      f"concern {concern.name} lists entry point `{entry.name}`, which {where} "
                      "does not define. Fix the name, or set defined_in to the file that "
                      "defines it.")


def split_ownership(registry):
    for concern in registry.concerns:
        if concern.is_split:
            yield Finding(SPLIT_OWNERSHIP, registry_data.REGISTRY_PATH, concern.line,
                          f"concern {concern.name} has {len(concern.owners)} owners. Move every "
                          "caller to the first owner and delete the other copies.")


def generated_out_of_date(registry, root):
    for path, line, message in registry_docs.stale_outputs(registry, root):
        yield Finding(GENERATED_OUT_OF_DATE, path, line, message)


def check(root):
    """Every finding of the three registry rules."""
    _, registry = registry_data.read(root)
    findings = list(owner_paths(registry, root))
    findings.extend(split_ownership(registry))
    findings.extend(generated_out_of_date(registry, root))
    return findings
