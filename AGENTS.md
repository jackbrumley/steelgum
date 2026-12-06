# Steelgum agent guidelines

Start with [Vision](docs/vision.md) for why Steelgum exists, what the
maintainer wants from it and why games are data. Then read
[Architecture](docs/architecture.md) for how it is built and its decisions. [Release and updates](docs/release.md) records the distribution
plan and the remaining work before a public release.
[Engine porting plan](docs/engine-porting.md) sets the goal that agents build
whole games through MCP and authored data, and orders the work to get there.
[Registries](docs/registries.md) plans the operation, command, owner and hygiene rule registries that tables and docs are generated from.

Steelgum follows the shared [App Standard](https://github.com/jackbrumley/jackbrumley.github.io/blob/main/APP_STANDARD.md)
and [Release and Update Standard](https://github.com/jackbrumley/jackbrumley.github.io/blob/main/RELEASE_STANDARD.md).
Apply the relevant requirements at the point the feature ships. Record any
intentional Steelgum variation in the relevant project document. Steelgum
uses native Rust and Bevy, so the Tauri, WebKit and JavaScript application
implementation details do not apply.

## Working in the repository

- Several agents always work on Steelgum and its games at the same time,
  alongside the maintainer. Each agent works on its own branch in its own
  worktree outside the main checkout, and changes reach `dev` only through
  `cargo dev land`, which rebases, verifies and fast-forwards. Treat changes
  you did not make as intentional. Never discard, stash, or overwrite them to
  get a clean working tree.
- Stage and commit only your own changes. Review the staged diff before
  committing. Coordinate changes to shared public contracts with the agents
  touching them.
- Tell the paired agent or coordinator as soon as a decision, test result or
  request is ready, instead of waiting to be asked. Record Jack's decisions
  in the relevant document the same turn and pass them on.
- Use `dev` for development once the default release and development branches
  are set up. Promote `main` from a verified release tag. Follow the shared
  standard for site-only exceptions. Commit your own verified changes as you
  go, in small commits. Every commit must build. If your change depends on
  another agent's uncommitted work, say so and commit after that work lands.
  Push, tag, or promote only when requested.
- Land a finished branch with `cargo dev land BRANCH` (add `--push` when
  pushing is requested). It rebases, verifies outside the repository,
  fast-forwards `dev` and builds. Landings take turns: one that finds the
  lock held prints the holder and waits in a first-come, first-served queue
  (`--no-wait` stops instead), and a lock whose process has ended is taken
  over with a notice. `cargo dev land --check BRANCH` verifies a branch
  without moving `dev`; it takes no lock and runs in its own worktree, so
  checks never hold up landings. Both also verify every paired game (today
  Groundsector, cloned beside Steelgum) against the candidate, and refuse a
  change that breaks one: first the candidate's own
  `scripts/game_audit.py` on each game, even with `--skip-verify`, then
  `cargo dev verify-game`. An engine change that needs a game change, such
  as an audit rules change that needs the game's ledger rebaselined, lands
  with `--with-game groundsector=GAME_BRANCH`, which verifies against that
  branch and fast-forwards the game's `main` to it once `dev` moves.
- Build output is cleaned only by `cargo dev clean`. Run
  `cargo dev clean --apply` when disk runs low: it removes landed, clean,
  unlocked worktrees, stale land and check workspaces and target folders
  over the budget, and keeps everything else with its reason, including
  any folder a running process uses. Never delete
  another session's worktree or target folder by hand. A successful
  `cargo dev land` removes the landed branch's clean worktree itself.
- The weekly Dependency refresh pull request from `deps/weekly` is merged
  only by Jack or a coordinator. Fix its failures on `dev`, because the
  workflow replaces that branch. Upgrade a crate past its `Cargo.toml`
  range in its own change. See [Release and updates](docs/release.md).
- Use Conventional Commit subjects and explain the reason for the change.
  Jack Brumley is the sole author of record. Keep AI attribution out of
  commits, tags, pull requests and release notes.
- Keep documentation alongside changes to a public API, scene format, command,
  or release process. Describe planned capabilities as plans. Every command
  described as available must exist and work from the documented entry point.

## Games drive the engine

These rules are mandatory. They override any instruction to "just get the
game working".

- Groundsector is a code-perfect Steelgum demonstrator, meant to show what
  Steelgum can do, not a game to finish at any cost. Never compromise to
  get it working: fix every gap properly in Steelgum before the game uses it.
- Groundsector and every other game exist to find out what Steelgum is
  missing. Building the game is not the goal yet. Building Steelgum so an
  agent can make the whole game through MCP tools and authored data is the
  goal.
- **Game code is a Steelgum gap.** If a game task needs Rust, a script, a
  Blender step or any other code in the game repository, Steelgum is missing
  a capability. Stop. Add a row to **Tool requests**, then build or schedule
  the capability in Steelgum. Do not write the game code as a workaround.
- Game repositories hold data, assets, playtest routes and a thin plugin
  that registers the game with Steelgum. Engine systems (animation,
  movement, cameras, items, physics, projectiles, effects, audio, screens,
  HUD, input, AI, missions, capture, playtests) live in Steelgum, never in a
  game.
- Every Steelgum system is genre-neutral and works for any game. Name
  things in neutral terms: "attachments on joints", not "weapons in hands".
  Genre-specific behaviour goes in an optional kit crate built on neutral
  modules.
- Design each system properly from the start: an engine module, a versioned
  data asset with a schema, validation, MCP tools, editor UI and tests. Do
  not add patches, per-game special cases or temporary game-side copies.
- Existing game code is debt. [Engine porting plan](docs/engine-porting.md)
  orders its removal. Each port lands in Steelgum first, then the game
  switches to it and deletes its own code in the same change set.
- Game code may only shrink. `python3 scripts/game_audit.py GAME_PATH` lists
  the code in a game, flags engine work, tuning constants and embedded data,
  and fails when game code grows past the game's recorded ledger. A game
  change that adds code is allowed only when Jack explicitly approves it.
  The ledger entry then names the Tool requests row that removes it.
- Every capability must also work for a human developer without an AI,
  through the editor or a CLI command that calls the same operation.
- Guide a new developer through every step. A feature that needs an
  external tool or library (Blender, Git, the Rust toolchain, a GPU driver,
  ALSA) registers it with the one dependency owner, with its minimum version
  and the exact install commands for each OS. The editor checks these at
  launch and explains what is missing and how to install it. An error at the
  point of use names the missing piece and the fix, never a bare
  "command not found".


### Definition of done

Work is done only when it is generic, tested, measured, documented and
demoed:

- **Generic:** genre-neutral, engine-owned, with no per-game special case.
- **Tested:** deterministic tests for the rules and failure cases, and the
  full verification passes through `cargo dev land`.
- **Measured:** the costs that matter (tick time, frame time, bandwidth,
  memory) are reported with numbers, not assumed.
- **Documented:** the owner, the data format and the tools are described
  where the next agent will look.
- **Demoed:** every build step ends with a demo Jack can run or watch, and
  that demo doubles as its acceptance test. For example: two players under
  simulated lag, a recording of 100 bots with live figures, or a scope at
  the map corner that does not jitter.

A second small sample game in another genre, built only from Steelgum tools,
starts after the two-player networking prototype, to prove the engine is not
shaped around one game.

## Tool requests

Steelgum is built so agents can do most of the work through its tools. Any
time a Steelgum tool would have made a task easier, faster or safer, say so
in your reply. This covers an MCP tool, an editor feature, a CLI command or
data that should replace game code. Add it to **Tool requests** in
[Agent interface](docs/agent-interface.md) with the task that needed it. This
applies to engine work and to work on games such as Groundsector.

MCP tool names use only the verbs and nouns in **Tool naming** in
[Agent interface](docs/agent-interface.md), and the capability coverage test
enforces it. Adding a verb or noun needs Jack's explicit approval, recorded
with its date in the table's **Approved** column. Do not add one on your own:
propose it and ask.

## Code and architecture

- Choose the strictest option. When a rule can be checked by a tool, add the
  check (hygiene, Clippy, a test) in the same change.
- Fix errors at their source. Validate files and other external data at their
  boundary. Report invalid data with context and surface operation failures.
  Silent fallback, swallowed errors and fabricated defaults hide defects.
- Never fill a gap in loaded or external data with `unwrap_or_default`,
  `unwrap_or` or a guessed value. When a fallback is architecturally
  necessary, make it explicit in the code, log it and show it to the user:
  an editor status or notice, CLI output, or an MCP error.
- Keep functions and modules small, use descriptive names, and explain the
  reason for non-obvious code. Remove dead code in the same change. Avoid
  speculative abstractions.
- Build a clearly needed capability now, not when it is first needed
  (Jack, 2026-12-06). When a report, review or plan names something the
  roadmap or a second game will certainly need, such as a per-game
  setting that is hard-coded today or a missing check, schedule it at once
  as its own task while the context is fresh. "Later" and "when needed"
  are not answers for a no-brainer. This is not licence for speculative
  abstraction: build what a known need requires, with tests, not a
  framework for imagined ones. Record anything that is genuinely unclear
  as a decision for Jack.
- Write names in full: `index`, not `idx`; `amount`, not `amt`. Established
  domain terms stay short: `id`, `url`, `gpu`, `ui`.
- Model a non-trivial flow as a state machine: an enum of its states with
  explicit transitions. Do not track it with booleans that can disagree.
- Every `#[allow]` or `#[expect]` gives `reason = "..."`. Prefer `#[expect]`,
  which fails once the exception is no longer needed. Do not bypass a lint
  any other way.
- Keep the project model, validation and gameplay tests independent of Bevy.
  Use Steelgum's authored data and stable IDs at public boundaries. Bevy types,
  entities, schedules and assets belong in the graphical runner.
- Keep gameplay rules in the game package. CLI, editor and MCP tools must
  call the same Steelgum operations. A renderer consumes scene and game
  state. Its own objects cannot become a second source of project data.
- Build editor features command first, so an agent can reach the same
  operation through MCP. Follow [Agent interface](docs/agent-interface.md).
- Keep changes reviewable in Git and keep authored scene data separate from
  play-session state. When persisted writes are introduced, validate the full
  edit before writing and detect a stale project revision before overwriting it.
- Prefer the standard library and maintained dependencies with suitable
  licences. Keep renderer and platform dependencies scoped to their package.
- Use pure Rust unless there is a really good reason not to. Every
  dependency that builds or links C, C++ or assembly, or binds a native
  library, needs Jack's explicit approval and a row in
  [Native dependencies](docs/native-dependencies.md) with its reason.
- Treat Windows and Linux as first-class platforms. Keep OS-specific code at
  the relevant boundary. Cover Wayland and X11 when testing Linux windowing.

## Single owners

- Every concern with shared state or a cross-cutting rule has exactly one
  owning module. [Ownership register](docs/ownership.md) lists each owner,
  the entry points everyone else uses and what must never happen elsewhere.
- Before adding code for such a concern, find its owner in the register and
  go through it. Do not add a second reader, writer, validator or copy of
  its rule.
- A new concern gets an entry in the register in the same change. The
  register's tables are generated: edit
  [`docs/registry/ownership.json`](docs/registry/ownership.json), then run
  `python3 scripts/registry_docs.py --write`. Never edit the tables in
  `docs/ownership.md` by hand; hygiene rules `generated-out-of-date` and
  `owner-path` fail on stale tables and on paths or entry points that do
  not exist.
- A concern with two owners stays under **Split ownership** until one is
  removed. Hygiene rule `split-ownership` refuses a new one.

## No shims

- When a signature changes, make the new parameters required. Do not add an
  `Option<T>` that defaults, a deprecated wrapper or a second version of the
  function.
- Treat the compiler errors as the to-do list. Fix every caller in the same
  change.
- When an item moves, update its users. Do not leave a re-export module, a
  facade, a `pub use` alias or a "legacy", "old" or "compat" path. Delete
  the old path.
- A versioned migration for shipped project data is not a shim. It is a
  supported feature and needs a test.

## File formats

[Data formats](docs/data-formats.md) holds the rules and the plan.

- Every file Steelgum writes carries a top-level `"kind"` and `"version"`.
  A missing one is an error; never assume a version.
- A format version is frozen once it reaches `dev`. Until then, the branch
  that introduces it may change it in place. Changing a version that is on
  `dev` means a new version: bump it, add the migration step with its
  before and after fixtures, and commit the new schema snapshot in
  `schemas/<kind id>/`. The kind history test and the `frozen-version`
  hygiene rule fail otherwise (Jack, 2026-12-06).
- Projects maintain themselves (Jack, 2026-12-06). Opening a project in
  the editor, an MCP session, the runner or the CLI upgrades every older
  file through the one upgrade operation before anything loads it. The
  upgrade writes all files or none, validates the result first, leaves
  the change as one Git diff and reports every file it changed: an editor
  notice, CLI output or an MCP note. It never asks first and is never
  silent. A file from a newer Steelgum is refused with the fix. Until
  this lands, loaders refuse an older version and name
  `steelgum --upgrade-project`.

## File size

- Plan a split when a source file passes 600 lines. A source file must stay
  under 1,000 lines.
- Never reduce a line count by squashing lines, merging statements or
  deleting blank lines and comments.
- Split by domain. Extract one whole, cohesive concern into its own file:
  its state, its logic and its tests. Keep one concern per file. Do not
  create catch-all `utils`, `helpers` or `misc` modules.

## Release variations

Steelgum packages Linux x64 as `.deb`, `.rpm` and AppImage, and Windows x64
with a per-user installer. The native window uses a standard OS frame and
exposes Updates with F6 and under Settings. Keep the development
preview and installed application separate. The packaged updater and fresh
installation share the same installers. See [Release and updates](docs/release.md).

## Verification

CPU is the shared bottleneck. Heavy work (builds, verification,
`verify-game`, renders) queues for a shared slot instead of starting freely:
`verify.py` takes one of four slots across every agent and session, and
Cargo builds share one `sccache` compile cache: before your first build in
a session, run `sccache --show-stats`. If it is missing or not set as
`build.rustc-wrapper` in `~/.cargo/config.toml`, stop and ask Jack to
set it up as [the README](README.md#set-up-a-development-machine)
describes; never build the whole tree without it. Never start a second heavy
job of your own while one is waiting. These jobs may use every CPU at normal
priority. If the maintainer reports game or audio disruption, stop
active build and test jobs and wait for their go-ahead before starting another
one.

The full verification runs once per change, when it lands: `cargo dev land`
runs `python3 scripts/verify.py` on the rebased branch outside the repository.
While building a branch, run only the targeted checks for what you changed:
`cargo test -p CRATE` with the relevant filter, Clippy on the crates you
touched, `cargo fmt --check` in every workspace you touched, and
`python3 scripts/hygiene.py`. Do not run a full `verify.py` on your branch as
well, because a second full run of every branch doubles the shared CPU load
(Jack, 2026-12-06). `verify.py` runs the hygiene,
formatting, Clippy and test checks. CI checks Windows and Linux. Use
`python3 scripts/hygiene.py` for the repository rules alone. `--headless-only`
is useful when developing the simulation or when graphics dependencies are
unavailable. Report any checks the environment prevented you from running.
`verify.py` waits for one of 4 machine-wide slots before it builds, so at most
4 runs build at once; see [Hygiene checks](docs/hygiene.md#verify-slots).
Line coverage per crate may only rise: `python3 scripts/coverage.py` checks it
against its ledger ([Coverage](docs/hygiene.md#coverage)).

`python3 scripts/hygiene.py` enforces many of the rules in this file
mechanically. [Hygiene checks](docs/hygiene.md) lists them. When you add a
rule to this file, add a hygiene check for it where practical.

For desktop changes, run `cargo dev --build-only` with the normal toolchain
and system library paths before committing. The full verification script runs
this check too. Cargo check, Clippy, and builds that need a local linker
workaround cannot verify the normal desktop build.

Use deterministic simulation tests for game rules and failure cases. For
changes to input, rendering or capture, also run the native application on a
graphics-capable machine. A successful compilation or headless simulation
cannot verify what appears in a frame.
