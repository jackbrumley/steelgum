# Hygiene

`python3 scripts/hygiene.py` checks the repository's mechanical rules.
`python3 scripts/verify.py` runs it first, together with the rules' unit tests
(`scripts/test_hygiene_*.py` and `scripts/test_registry_*.py`), the
dependency checks below, and the format,
Clippy and test checks of every Cargo workspace. `verify.py --coverage` also
checks [coverage](#coverage).

Each finding prints as `rule-id: path:line: message`. The rule ID is stable,
so search this page for it.

## Rules

| Rule ID | Catches | Fix |
|---|---|---|
| `file-size` | A source file (`.rs`, `.py`, `.sh`, `.ps1`, `.mjs`) of 1,000 lines or more. | Split the file by responsibility. |
| `file-size-soft` | A warning, not a failure: a source file past 600 lines. | Plan the split before the file reaches 1,000. |
| `headless-boundary` | The root workspace without the `steelgum` and `door-game` packages, `door-game` not depending on the workspace's `steelgum`, or any crate named `bevy` or `bevy_*` anywhere in the headless workspace's resolved dependency graph, direct or transitive, with no exceptions. The Bevy-free crates (`steelgum`, `steelgum-model`, `steelgum-physics`, `steelgum-update`, `steelgum-platform`) all live in that workspace. | Keep graphics in the Bevy workspaces. For an algorithm only a Bevy crate offers, carry a safe copy outside Bevy (as `steelgum-model` does for MikkTSpace tangents in `src/tangents/mikktspace/`). |
| `editor-colour-token` | `rgb(...)`/`rgba(...)` colour literals in the desktop editor's `editor/`, `ui/` and viewport sources, outside `ui/tokens.rs`. | Use a colour token from `ui/tokens.rs`. |
| `editor-icon-component` | `svg(...)` in those sources outside `ui/icon.rs`. | Render icons through `ui::Icon`. |
| `diagnostic-output` | `eprintln!`, `eprint!`, `println!` or `print!` outside the modules listed in `scripts/hygiene_output.py`, or a listed macro one of them no longer uses; any `error!`, `warn!`, `info!`, `debug!` or `trace!` (Bevy, `log` or `tracing`); a listed file that no longer exists. Test code is exempt. | Report diagnostics with `steelgum_platform::log::error`, `warn` or `info`. If the printing is a command's own output (results, `--help`, a protocol), list the module and the macro with the reason, and keep the list exact. |
| `lint-bypass-reason` | Rust `#[allow(...)]`, `#[expect(...)]`, `#![allow(...)]` and `cfg_attr` forms without `reason = "..."`; any `rustfmt::skip`; Python `# noqa`, `# type: ignore` and `# pylint: disable`; JavaScript `eslint-disable` and `@ts-ignore`/`@ts-expect-error`/`@ts-nocheck`. | Change the code so the check passes. If a Rust lint truly does not apply, add `reason = "..."` saying why. |
| `todo-comment` | `TODO`, `FIXME`, `XXX` or `HACK` in a comment in any source language. | Do the work now, or record it in [Engine porting plan](engine-porting.md) or **Tool requests** in [Agent interface](agent-interface.md), then remove the comment. |
| `backward-compatibility-forbidden` | Ledgered. Code kept for an older shape of the code or data: `use ... as Name` aliases with any `pub` visibility (`pub`, `pub(crate)`, `pub(super)`, `pub(in path)`; `as _` is fine), `#[doc(hidden)] pub use`, `#[deprecated]`, identifiers with a `legacy`, `compat`, `shim` or `deprecated` word, items named `old_*` or `*_old`, and comments saying legacy, shim, compat, deprecated or backward(s) compatibility. | Update the callers and remove the old path. Name code for what it does now. |
| `silent-fallback` | Ledgered. Errors or missing values turned into defaults nobody chose: `.unwrap_or_default()`, a discarded `.ok();`, `let _ =` on an I/O call (`fs::`, `write!`/`writeln!` except into a local String, `.write(`, `remove_*`, `create_dir*`, `rename`, `copy`, `flush`, `sync_all`, `set_permissions`), and `.unwrap_or(` on a parse, read or environment-variable result. | Return or report the error with context. Keep a fallback only where the default is the specified behaviour, and record why in the ledger. |
| `unwrap-ledger` | Ledgered. `.unwrap()` and `.expect(` outside test code. | Return the error, or report it to the user. |
| `kind-history` | A folder in `schemas/` that is not named `steelgum.NAME`, skips a snapshot version, lacks a before or after fixture for a migration step or `example.json`, or holds any other file. See [Data formats](data-formats.md#kind-history). | Add the missing snapshot or fixture. The Rust test `kinds::history_tests` checks their contents. |
| `frozen-version` | A schema snapshot `schemas/KIND/vN.json` already on `dev`, or a step fixture whose target version is on `dev`, that differs from `dev`'s copy or is gone. `example.json` is exempt; an exchange kind may drop a snapshot a higher one replaced. Also fails when neither `dev` nor `origin/dev` exists. See [Data formats](data-formats.md#frozen-versions). | Restore the file from `dev` and make the change as a new version with a migration step. Fetch `dev` if the base is missing. |
| `user-folder-owner` | Rust outside `crates/steelgum-platform/src/user_folders.rs`, test code included, that names a per-user folder variable as a string literal (`"HOME"`, `"USERPROFILE"`, the XDG folder variables `"XDG_*_HOME"`, `"XDG_*_DIR"` and `"XDG_*_DIRS"`, `"APPDATA"`, `"LOCALAPPDATA"`, `"STEELGUM_STATE_DIR"`), or calls `dirs::`, `dirs_next::`, `dirs_sys::` or `home_dir(`. | Call `steelgum_platform::user_folders::state`, `config`, `home` or `local_app_data`. |
| `test-executable-write` | Test code that sets an execute bit: `from_mode(..)`, `set_mode(..)` or a `.mode(..)` builder whose integer literal has any of the bits `0o111`, any of them with an argument that is not an integer literal, or `Command::new("chmod")` (also `/bin/chmod` and `/usr/bin/chmod`). A bare `.mode()` read passes. No ledger. Writing a file in a test thread and then running it fails with "text file busy" (ETXTBSY) when another test thread forks while the file is still open for writing, because the child inherits the writable handle. | Write the program with `steelgum_platform::test_support::write_executable`, which has a child `sh` write and mark it. Another crate enables `steelgum-platform`'s `test-support` feature from its dev-dependencies. |
| `error-source-repeated` | A thiserror `#[error(...)]` message that prints the field the error returns from `source()`: one marked `#[source]` or `#[from]`, or one named `source`, inline (`{source}`, `{0}`) or as a format argument (`.source`). Anything that prints the error chain, such as `ErrorChain`, would show that cause twice. | Describe this level only, for example `could not read {path}`, and keep the cause as the source. Show errors with `steelgum_platform::error_chain::ErrorChain`, which prints every cause once. |
| `error-shown-without-chain` | Ledgered. An error shown without its causes, outside `crates/steelgum-platform/src/error_chain.rs` and test code: a format string in `format!`, `format_args!`, `print!`, `println!`, `eprint!`, `eprintln!`, `write!`, `writeln!`, `panic!`, `unreachable!`, `anyhow!`, `bail!` or `ensure!` that shows a value named `error`, `err` or `e` with `{}` (inline, positional or named), `.to_string()` on such a name, or `map_err(ToString::to_string)`. `{:?}` and anyhow's chain form `{:#}` pass. | Format the error with `steelgum_platform::error_chain::ErrorChain`, for example `format!("could not save {}: {}", path.display(), ErrorChain(&error))`. If the value is already text, name it `message`, `problem` or `reason`. |
| `staged-file-write` | A temporary file published with `.persist(` or `.persist_noclobber(` outside `crates/steelgum/src/file_edit.rs`. Test code is exempt. | Write an authored file through `steelgum::file_edit`, and per-user state (settings, recent projects, logs, history) through `file_edit::replace_local_state` or `file_edit::create_local_state`. |
| `name-character-rule` | A lowercase-letter test with a digit test in the same expression outside `crates/steelgum/src/identity.rs`: a second copy of the name character rule. | Call `identity::valid_label` for a record label or key, or `identity::valid_file_stem` for a file name a tool writes. |
| `json-parse-owner` | Ledgered. `serde_json::from_str`, `from_slice` or `from_reader`, called or imported, in the engine crates (`crates/`) outside `crates/steelgum/src/json_text` and the modules listed in `NOT_KIND_FILES` in `scripts/hygiene_json_parse.py`. Test code and `apps/` are exempt. `serde_json` keeps the last of two object members with one name, so such a read can accept a file the kind loader refuses. | Parse Steelgum file text with `steelgum::json_text::parse_value` (then `serde_json::from_value` for a typed read) or `json_text::Node::parse`. If the text is not a Steelgum file (another tool's output, a third-party format, a wire message), list the module in `NOT_KIND_FILES` with the reason. |
| `owner-path` | A concern in [`docs/registry/ownership.json`](registry/ownership.json) that names a path that does not exist (an owner file or folder, a `defined_in` file or a test), or a `symbol` entry point that no owner file defines as a `fn`, `struct`, `enum`, `trait`, `const`, `static`, `type` or `mod` (Python: `def`, `class` or a module-level assignment). The last name segment counts, so `Logic::step` looks for `step`; an enum variant such as `RunMode::Playtest` falls back to its type. An owner `name.rs` also searches its submodules in `name/`; `lib.rs` and `main.rs` search only themselves. | Fix the path or the name, or set the entry's `defined_in` to the file that defines it. |
| `split-ownership` | Ledgered, counted against `docs/registry/ownership.json`. A concern with more than one owner. The count started at 3 on 2026-12-06 and only falls. | Move every caller to the first owner and delete the other copies, then lower the ledger. |
| `generated-out-of-date` | A generated section of [Ownership](ownership.md), or `scripts/concerns.py`, that differs from what `scripts/registry_docs.py --write` produces from the registry, or generated-section markers that are missing, repeated or unbalanced. | Run `python3 scripts/registry_docs.py --write` and commit the result. Edit the registry, never a generated section. |
| `hygiene-ledger` | A ledger count above a file's findings, or a raised count that kept the old reason. | See [The ledger](#the-ledger). |

Rust rules read code with comments and string contents blanked, so a pattern
inside a string does not count. Only `todo-comment`, `rustfmt::skip` and the
comment part of `backward-compatibility-forbidden` read comments. Only
`user-folder-owner` and `test-executable-write` read string literals: a
literal that is exactly a folder variable's name, and the program name in
`Command::new("chmod")`. `error-source-repeated` and
`error-shown-without-chain` read format strings. Test code is exempt from the
ledgered rules, `staged-file-write` and `name-character-rule`: `#[cfg(test)]`,
`#[cfg(all(test, ...))]` and `#[test]` items, files a `#[cfg(test)] mod name;`
declaration brings in, `tests.rs` and `*_tests.rs`
modules, and files under `tests/` or `benches/`.

Writing into a String cannot fail, so `silent-fallback` accepts
`let _ = write!(text, ...)` and `writeln!` when `text` is a local String in
the same function: a `String` or `&mut String` parameter or annotation, a
`String::new`, `String::with_capacity`, `String::from` or `format!` value, a
rebinding of one, or the result of a function in the same file declared to
return `String`. Any other target counts.

An error's `Display` message describes its own level, and its cause is
reached through `source()`, as in the Rust API guidelines. Every place that
shows an error to a person or an agent (CLI output, MCP results, editor status
lines and logs) formats it with
[`ErrorChain`](../crates/steelgum-platform/src/error_chain.rs), which prints the
message and each cause once, joined by `: `. `error-source-repeated` reads the
`#[error]` format string from the source text, and the field attributes and
names from the code, so it applies to test code too.

`error-shown-without-chain` cannot see types, so it goes by name: `error`,
`err` and `e` hold error values. A value that already holds text, such as a
`Result<_, String>` error or a status line built earlier, is named
`message`, `problem` or `reason`. The rule covers every format macro, not
only logs and status lines, because formatted text ends up in front of a
person or an agent.

`backward-compatibility-forbidden` exempts versioned migrations of shipped
project data, which [Agent guidelines](../AGENTS.md) allows: the bodies of a
document kind's `fn migrations()` and of `fn migrate*` functions, and files
with `migration` in their name.

A `pub use` that re-exports a child module's items as a module's public
surface, such as `pub use report::Report;`, is a deliberate API and passes.
Hygiene cannot tell such a facade from a re-export left behind after a move,
so reviewers check new `pub use` lines for that.

## The ledger

Some rules catch code with rare legitimate uses, or debt older than the rule.
[`scripts/hygiene_ledger.json`](../scripts/hygiene_ledger.json) records, per
rule and file, how many findings may remain and why:

```json
"silent-fallback": {
  "crates/steelgum/src/capture.rs": { "count": 2, "reason": "..." }
}
```

The counts only fall.

- **More findings than recorded fails**, and the output lists each one.
  Fix the new findings. If one must stay, raise the count by hand and rewrite
  that entry's `reason` to say why. Hygiene compares the ledger with the
  committed one, and a raised count that keeps the old reason fails.
- **Fewer findings than recorded also fails**, so the ledger stays exact.
  Run `python3 scripts/hygiene.py --update-ledger` to lower the counts and
  remove entries that reach zero, then commit the ledger with the fix. The
  option never raises a count or adds an entry.

## Coverage

Line coverage per crate may only rise.
[`scripts/coverage.py`](../scripts/coverage.py) runs each workspace's tests
under [cargo-llvm-cov](https://github.com/taiki-e/cargo-llvm-cov), with the
flags `verify.py` tests that workspace with, and compares every crate with
[`scripts/coverage_ledger.json`](../scripts/coverage_ledger.json):

```json
"steelgum": { "workspace": ".", "lines": 81.23 }
```

A crate's coverage is the share of its own instrumented lines, the files
under its folder, that its workspace's tests run. Test files (`tests/` and
`benches/` folders, `tests.rs` and `*_tests.rs`) are not counted, and tests
that need Vulkan are ignored, so they run nothing.

- **A crate more than 0.1 percentage points below its ledger fails.** Add
  tests for the new or changed code. Nothing lowers a recorded number.
- **A crate more than 0.1 points above its ledger also fails**, so the ledger
  keeps up. Run `python3 scripts/coverage.py --update-ledger` and commit the
  ledger with the tests. The option only raises crates and adds new ones.
- **A new crate fails** until `--update-ledger` adds it. A recorded crate its
  workspace no longer has fails until you remove its entry by hand.

The 0.1-point tolerance absorbs run-to-run noise: tests that take
timing-dependent branches (thread scheduling, retries, timeouts) cover a few
lines more or less each run. It is 10 lines of a 10,000-line crate, so any
untested addition of real size still shows.

Coverage is slow: it builds and tests every workspace again with
instrumentation. `python3 scripts/verify.py --coverage` adds it to a full
run, and `--workspace FOLDER` (repeatable) measures one workspace, for
example `python3 scripts/coverage.py --workspace .`. With `--headless-only`,
`verify.py --coverage` measures the root workspace alone. CI runs it as its
own Linux job. Install the tools once:

```sh
rustup component add llvm-tools-preview --toolchain 1.99.1
cargo +1.99.1 install --locked cargo-llvm-cov
```

## Dependency checks

`verify.py` runs these for the root, `apps/door-game-bevy`,
`apps/steelgum-gpui` and `crates/steelgum-bevy` workspaces. Neither tool
builds anything, so they also run with `--headless-only`. With `--offline`,
cargo-deny uses its cached advisory database. If either tool is missing,
`verify.py` fails with the install command:

```sh
cargo install --locked cargo-deny cargo-machete
```

- `cargo deny check` applies [`deny.toml`](../deny.toml): advisories
  (vulnerable, unmaintained or unsound crates fail), licences (permissive
  licences and MPL-2.0 only), bans (duplicate crate versions warn; wildcard
  versions fail; `blake3` must build with exactly its `pure` feature set;
  `ring`, `aws-lc-rs`, `aws-lc-sys`, `aws-lc-fips-sys` and gltf-rs
  `mikktspace` are banned, see
  [Native dependencies](native-dependencies.md)) and sources (crates.io only). An advisory ignore needs its ID
  and a reason.
- `cargo machete` fails on a dependency that no source file uses. If the
  dependency is genuinely used without being named in code, list it under
  `[package.metadata.cargo-machete] ignored` with a comment saying why.

## Fuzzing

Property tests run in every `cargo test`, and so in `verify.py`, on the
stable toolchain. They use [proptest](https://crates.io/crates/proptest), a
dev-dependency of `steelgum` only, and run a bounded number of cases, so they
add a few seconds:

| Test module | Cases | What holds |
|---|---|---|
| `kinds::loader_fuzz_tests` | 128 per property | For every kind in the engine registry, arbitrary JSON, mutated examples and damaged file text (truncated, non-UTF-8 bytes, duplicate members, deep nesting, edge numbers) never panic a loader, and every refusal names its kind and a problem at a JSON Pointer. The scene and manifest loaders accept exactly what their kinds' checks accept. |
| `kinds::migration_property_tests` | 128 per property | Upgrades are deterministic and idempotent, a current document upgrades unchanged, an upgraded document loads or is refused with a typed error, a document valid at its version upgrades to one the current schema accepts, and a migration derives every UUID it adds (UUIDv5), never mints one. |
| `scene_ops::property_tests` | 256 | A batch of generated operations on a generated scene applies or is refused with a typed error; an applied result loads with unique UUIDs, resolved references and every label on its record; the dry run matches the apply; undo and redo restore the exact texts. |

`crates/steelgum/src/tests/fuzz.rs` holds the shared generators. To search
longer locally, set `STEELGUM_FUZZ_CASES`:

```sh
STEELGUM_FUZZ_CASES=20000 cargo test -p steelgum --lib --release -- fuzz property
```

A failure prints its minimised input. Fix the defect at its source, in its own
commit, and keep the input as an ordinary named `#[test]` beside the code it
covers. The tests write no regression files.

`fuzz/` is an optional [cargo-fuzz](https://github.com/rust-fuzz/cargo-fuzz)
crate in its own workspace, so the stable build never compiles it. Its
targets are `file_header` (any bytes through the strict JSON read, the header
and every kind's version check and load) and `scene_loader` (the scene loader
and the scene kind's checks accept exactly the same bytes). The
[Fuzz workflow](../.github/workflows/fuzz.yml) runs each for ten minutes every
night and on demand, seeded from `schemas/`; no branch requires it, and a
crash uploads its input as an artifact. To run it locally:

```sh
rustup toolchain install nightly --profile minimal
cargo +nightly install cargo-fuzz --locked
mkdir -p fuzz/corpus/scene_loader
cp schemas/steelgum.scene/*.json fuzz/corpus/scene_loader/
cargo +nightly fuzz run scene_loader -- -max_total_time=300
```

A crash is written to `fuzz/artifacts/<target>/`; `cargo +nightly fuzz tmin
<target> <file>` minimises it. Corpora, artifacts and the fuzz crate's lock
file are not committed.

## Verify slots

Several sessions verify at once, and too many builds together exhaust the
machine's memory. Every `verify.py` run, `--headless-only` and `--changed`
included, claims one of 4 slots that every session of the user on the
machine shares, and holds it until it ends:

```text
Waiting for a verify slot (4 in use: /home/me/steelgum, /home/me/steelgum-a, ...)
Took verify slot 2 of 4 after 95 s.
```

- `--slots N` or `STEELGUM_VERIFY_SLOTS=N` changes the limit for that run. A
  value that is not a positive whole number is an error.
- Each slot is a file `slot-N` holding the run's process ID and start time,
  folder and command. It lives in `/tmp/steelgum-verify-slots-UID` on Linux
  and macOS (fixed, because agent sandboxes give each session its own
  `TMPDIR`) and in `steelgum-verify-slots` in the user's temporary folder on
  Windows.
- A run releases its slot when it ends, fails, or gets Ctrl+C, SIGTERM or
  SIGHUP. A slot whose process has died, or whose process ID now belongs to a
  newer process (detected on Linux and Windows), is freed by the next run
  that looks, with a message.
- `--game FOLDER` (repeatable) also runs `cargo dev verify-game FOLDER`
  from this checkout inside the same slot. `cargo dev land` passes each
  paired game this way. Every check's time is printed after it.
- `--no-slot` skips the limit. Only CI uses it, since each runner is its own
  machine, and it fails unless `CI` is `true`.
- `scripts/verify_slots.py` owns the limit and `scripts/test_verify_slots.py`
  tests it.

## Pre-push hook

`python3 scripts/install_hooks.py` sets `core.hooksPath` to `.githooks`. Git
for Windows runs the same hook through its bundled shell.

The `pre-push` hook runs `python3 scripts/verify.py` on each commit you push
to `dev` or `main`, and stops the push if it fails. Other branches push
without checks. Several agents share a checkout, so the hook never verifies
the working tree: it checks the pushed commit out on its own with
`git worktree add --detach` in a temporary folder, runs `verify.py` there,
and removes the worktree afterwards, whether it passed or failed.

A full `verify.py` run on a commit without tracked changes records the commit
in `verify-passed` in the shared Git directory. The hook skips a recorded
commit, so pushing it to `main` after `dev` is instant, and running
`python3 scripts/verify.py` on a clean commit before pushing saves the hook's
run. The temporary worktree starts without build output, so the hook's first
run of a commit compiles every workspace from scratch.
