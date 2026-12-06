"""The JSON parse owner: Steelgum file text becomes JSON through `json_text`.

`serde_json` keeps the last of two object members with one name, so a file
read with `serde_json::from_str`, `from_slice` or `from_reader` can pass
where a typed load refuses it, and validation and play then disagree.
`steelgum::json_text` owns turning file text into JSON: `parse_value` and
`Node::parse` refuse a member named twice. In the engine crates (`crates/`)
those three calls are allowed only in `json_text` itself and in the modules
listed in `NOT_KIND_FILES`, which parse text that is not a Steelgum file:
another tool's output, a third-party format or a wire message. Each entry
says why. Calls that do parse a Steelgum file and have not moved to
`json_text` yet are counted in `scripts/hygiene_ledger.json`, whose counts
only fall.
"""

import re

from hygiene_source import Finding, RustSource, line_of


JSON_PARSE_OWNER = "json-parse-owner"

OWNER_PREFIX = "crates/steelgum/src/json_text"
ENGINE_CRATES = "crates/"

# Modules whose parse calls never read a Steelgum file, with the reason.
NOT_KIND_FILES = {
    "crates/steelgum/src/job.rs":
        "reads Cargo's --message-format=json lines from a child process.",
    "crates/steelgum/src/verify_game/cargo_output.rs":
        "reads Cargo's --message-format=json lines from a child process.",
    "crates/steelgum/src/verify_game/dependency.rs":
        "reads the output of cargo metadata.",
    "crates/steelgum/src/kinds/upgrade/ledger.rs":
        "reads the JSON report the built-in ledger versions module prints on stdout.",
    "crates/steelgum/src/playtest.rs":
        "reads the JSON report a playtest child process prints on stdout.",
    "crates/steelgum/src/capture.rs":
        "reads the capture interface a runner prints on stdout for --capture-interface.",
    "crates/steelgum/src/declaration.rs":
        "reads the game declaration a runner prints on stdout for --describe.",
    "crates/steelgum/src/telemetry.rs":
        "reads a telemetry packet from the running game over a socket.",
    "crates/steelgum-model/src/glb.rs":
        "reads the glTF JSON chunk of a GLB file, a third-party format.",
    "crates/steelgum-model/src/load.rs":
        "reads the extras of a glTF node, a third-party format.",
    "crates/steelgum-model/src/mesh.rs":
        "reads the extras of a glTF mesh, a third-party format.",
}

# A call by path, or an import that brings one of the calls into scope.
PARSE_CALL = re.compile(
    r"\bserde_json\s*::\s*(?:\{[^}]*?\b)?(from_str|from_slice|from_reader)\b")


def json_parses(source: RustSource):
    """`serde_json::from_str`, `from_slice` or `from_reader` outside the owner."""
    if not source.path.startswith(ENGINE_CRATES) or source.path.startswith(OWNER_PREFIX):
        return
    if source.path in NOT_KIND_FILES:
        return
    for match in PARSE_CALL.finditer(source.code):
        line = line_of(source.code, match.start())
        if not source.is_test(line):
            yield Finding(
                JSON_PARSE_OWNER, source.path, line,
                f"serde_json::{match.group(1)} keeps the last of two members with one "
                "name; parse Steelgum file text with steelgum::json_text::parse_value "
                "or Node::parse. If this text is not a Steelgum file, add the module "
                "to NOT_KIND_FILES in scripts/hygiene_json_parse.py with the reason.")
