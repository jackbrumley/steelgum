"""Diagnostic output has one owner: `steelgum_platform::log` (crates/steelgum-platform/src/log.rs).

Printing macros and the Bevy/`log`/`tracing` logging macros are allowed only
in the logging owner and in the modules below, whose printing is a
command's own output rather than a diagnostic. Each entry lists the macros
the module may use and why, exactly: a listed macro the module no longer
uses is a finding too, so the list shrinks with the code. Test code is
exempt.
"""

import re

from hygiene_source import Finding, RustSource, line_of


DIAGNOSTIC_OUTPUT = "diagnostic-output"

PRINT_MACRO = re.compile(r"(?<![\w:])(eprintln|eprint|println|print)!\s*[(\[{]")
# Bevy's prelude, `log` and `tracing` all name their macros this way.
LOGGING_MACRO = re.compile(r"\b(error|warn|info|debug|trace)!\s*[(\[{]")

STDOUT = {"println", "print"}
STDERR = {"eprintln", "eprint"}

# path: (macros allowed, why its printing is output and not a diagnostic)
OUTPUT_MODULES = {
    "crates/steelgum-platform/src/log.rs": (
        STDERR, "the logging owner mirrors each entry to standard error"),
    "crates/steelgum/src/job.rs": (
        STDERR, "relays Cargo's diagnostics while a build runs"),
    "crates/steelgum/src/verify_game.rs": (
        {"eprintln"}, "relays Cargo's output while verification runs"),
    "crates/steelgum-bevy/src/runner.rs": (
        STDOUT | {"eprintln"},
        "the game command line: --help, --version, JSON results and the playtest summary"),
    "crates/steelgum-bevy/src/runner/capture.rs": (
        {"println"}, "capture mode prints each saved screenshot path as its result"),
    "crates/steelgum-bevy/src/runner/events.rs": (
        {"eprintln"}, "telemetry packets to the editor travel on standard error"),
    "apps/steelgum-gpui/src/editor/runner/telemetry.rs": (
        {"eprintln"}, "relays the running game's standard error"),
    "apps/steelgum-gpui/src/cli.rs": ({"println"}, "steelgum --help"),
    "apps/steelgum-gpui/src/setup.rs": (
        {"println", "print"}, "steelgum --check-setup's report, as text or JSON"),
    "apps/steelgum-gpui/src/updates.rs": (
        {"println"}, "steelgum --version and --check-updates"),
    "apps/steelgum-gpui/src/references_cli.rs": (
        {"println"}, "steelgum --find-references and --rename-id results"),
    "apps/steelgum-gpui/src/documents_cli.rs": ({"println"}, "steelgum --edit-document results"),
    "apps/steelgum-gpui/src/files_cli.rs": ({"println"}, "steelgum --adopt-files results"),
    "apps/steelgum-gpui/src/live_bridge/cli.rs": ({"println"}, "steelgum --live results and help"),
    "apps/steelgum-gpui/src/editor/agent.rs": ({"println"}, "the agent command's results and help"),
    "apps/steelgum-gpui/src/studio/inspect.rs": ({"println"}, "asset inspection results and help"),
    "apps/steelgum-gpui/src/asset_import.rs": (
        {"println"}, "steelgum --import-asset results and help"),
    "apps/steelgum-gpui/src/capabilities.rs": (
        {"println"}, "steelgum --list-capabilities results and help"),
    "apps/steelgum-gpui/src/studio/animation.rs": ({"println"}, "animation strip results and help"),
    "apps/steelgum-gpui/src/studio/rebuild_skeleton.rs": (
        {"println"}, "skeleton rebuild results and help"),
    "apps/steelgum-gpui/src/recipes.rs": ({"println"}, "steelgum --run-recipe results and help"),
    "apps/steelgum-gpui/build.rs": ({"println"}, "Cargo build-script directives"),
    "apps/door-game-bevy/build.rs": ({"println"}, "Cargo build-script directives"),
    "apps/door-game-bevy/src/game.rs": ({"println"}, "the game's --check-updates JSON"),
    "examples/door-game/src/main.rs": ({"println"}, "the example's command-line results and help"),
    "tools/steelgum-dev/src/main.rs": (
        {"println"} | STDERR, "cargo dev's progress and relayed Cargo diagnostics"),
    "tools/steelgum-dev/src/verify_game.rs": (
        {"println", "eprintln"}, "cargo dev verify-game's progress and report"),
    "tools/steelgum-dev/src/land/mod.rs": ({"println"}, "cargo dev land's summary"),
    "tools/steelgum-dev/src/clean/mod.rs": ({"println"}, "cargo dev clean's report"),
    "tools/steelgum-dev/src/playtest.rs": ({"println"}, "cargo dev --playtest's JSON result"),
    "tools/steelgum-dev/src/write_fixture.rs": (
        {"println"}, "cargo dev write-fixture names the fixture it wrote"),
    "tools/steelgum-dev/src/mint_uuid.rs": ({"println"}, "cargo dev mint-uuid's UUID"),
    "apps/steelgum-gpui/src/upgrade_cli.rs": (
        {"println"}, "steelgum --upgrade-project results"),
}


def diagnostic_output(source: RustSource):
    """Diagnostics go through `steelgum_platform::log`; only listed modules print."""
    allowed, _reason = OUTPUT_MODULES.get(source.path, (set(), ""))
    used = set()
    for pattern, kind in ((PRINT_MACRO, "print"), (LOGGING_MACRO, "logging")):
        for match in pattern.finditer(source.code):
            name = match.group(1)
            line = line_of(source.code, match.start())
            if source.is_test(line):
                continue
            if kind == "print" and name in allowed:
                used.add(name)
                continue
            yield Finding(DIAGNOSTIC_OUTPUT, source.path, line,
                          f"{name}! writes a diagnostic outside steelgum_platform::log; call "
                          "steelgum_platform::log::error, warn or info. A command's own output "
                          "belongs in a module listed in scripts/hygiene_output.py.")
    for name in sorted(allowed - used):
        yield Finding(DIAGNOSTIC_OUTPUT, source.path, 0,
                      f"{name}! is allowed here in scripts/hygiene_output.py but no longer "
                      "used; remove it from the entry.")


def stale_output_modules(paths):
    """An entry for a file that no longer exists would allow printing nobody reviews."""
    present = set(paths)
    for path in sorted(OUTPUT_MODULES):
        if path not in present:
            yield Finding(DIAGNOSTIC_OUTPUT, "scripts/hygiene_output.py", 0,
                          f"{path} is listed in OUTPUT_MODULES but does not exist; "
                          "remove or rename its entry.")
