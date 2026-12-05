# Steelgum

Steelgum is a Rust game development framework designed for humans and coding
agents to build games together. A game lives in a normal Git repository with
source code, authored scenes, assets and tests. Steelgum owns the project model
and development workflow. Bevy is the first graphical backend.

The first example is **Door Game**, a small 3D room with a pressure plate and a
door. It exercises the same game rules from a headless test and the native
window. [Architecture](docs/architecture.md) explains the design and priorities.

## Set up a development machine

Steelgum compiles a large dependency tree (Bevy, GPUI, Rapier), and several
agents build at once. Every development machine shares one compile cache
through [sccache](https://github.com/mozilla/sccache), a pure-Rust tool, so a
dependency compiles once and every worktree reuses it.

```sh
cargo install sccache --locked        # or the prebuilt release from GitHub
mkdir -p ~/.config/sccache
printf '[cache.disk]\ndir = "%s/.cache/sccache"\nsize = 32212254720\n' "$HOME" \
  > ~/.config/sccache/config
printf '\n[build]\nrustc-wrapper = "sccache"\n' >> ~/.cargo/config.toml
sccache --show-stats                  # cache hits should rise as you build
```

The setting lives in your user Cargo config, not the repository, so CI and
machines without sccache still build. Check it is active with
`cargo config get build.rustc-wrapper -Z unstable-options` or by watching
`sccache --show-stats` during a build.

## Open the workspace

From a source checkout, launch the native workspace with:

```sh
cargo dev
```

To open a game repository directly, run `cargo dev /path/to/game`.
The workspace loads the scene and runner declared in `steelgum.json`.
See the [desktop workspace guide](apps/steelgum-gpui/README.md) for review,
project setup, and the local agent interface.

## Land a branch on dev

```sh
cargo dev land BRANCH              # rebase, verify, fast-forward dev, build
cargo dev land BRANCH --push       # and push dev to origin
cargo dev land --check BRANCH      # rebase and verify only; dev stays put
cargo dev land BRANCH --skip-verify
```

`land` refuses a main checkout with uncommitted changes to tracked files;
untracked files are fine. It fetches `origin`, catches the local `dev` up
with `origin/dev` when that is a fast-forward, and rebases a detached copy of
`BRANCH` onto `dev` in a temporary worktree beside the main checkout
(`../steelgum-land`). A conflict aborts the rebase and lists each file and
how it conflicts. Next it runs `python3 scripts/verify.py --log` there, with
a log in the system temporary folder under `steelgum-land/`. It then
fast-forwards `dev` in the main checkout, builds the desktop app and pushes
only with `--push`. `land` never force-pushes or rewrites `dev`, and leaves
`BRANCH` itself untouched. If `dev` moves while the checks run, it stops and
asks for another run. The worktree is removed at the end. Its Cargo target
folders move to `../steelgum-land-cache`, so the next landing builds
incrementally. A lock in the Git folder keeps two landings apart.

`cargo dev` works from worktrees under `.claude/worktrees` too: Cargo joins
the alias from both `.cargo/config.toml` files there, and `steelgum-dev`
drops the repeated words.

## Verify a game against this checkout

```sh
cargo dev verify-game /path/to/game
cargo dev verify-game /path/to/game --json
cargo dev verify-game /path/to/game --only compatibility,steelgum-dependency
cargo dev verify-game /path/to/game --skip test --verbose
```

`verify-game` runs these steps in order and reports each one's pass or fail:

1. **compatibility**: loads `steelgum.json`, `materials.json`, every scene,
   playtest route and registered data document with this engine. Each error
   names the file, the JSON Pointer of the field and the reason. A playtest
   route's `expected_trigger` and `expected_door` may sit in any scene the
   route reaches: the starting scene, the scenes its `expected_transitions`
   name, and every scene their `enter_scene` exits lead to. A file
   written for a newer engine reports
   `needs a newer Steelgum: scene version 6, this engine supports up to 5`,
   and every field this engine does not know is named on its own.
2. **steelgum-dependency**: the game's `steelgum` and `steelgum-*` path
   dependencies must point into this checkout. The step names the branch and
   commit the game builds against. When the game has a `Cargo.lock`, the
   step also runs `cargo metadata --locked`: a lock that is stale against
   Steelgum's crates, for example after Steelgum adds a dependency, fails
   here with "Run `cargo update -p steelgum` in the game" instead of failing
   Clippy and the tests with a lock error.
3. **format**: `cargo fmt --check`.
4. **clippy**: `cargo clippy --locked --message-format=json --all-targets -- -D warnings`.
5. **test**: `cargo test --locked --message-format=json`.

Cargo steps run in the game folder with the game's own toolchain, and pass
`--locked` only when the game has a `Cargo.lock`. Every selected step runs
even after one fails. The command exits 1 if any selected step fails and 2
if it could not run (see `steelgum::check_exit`).

- `--only STEP[,STEP]` runs only the named steps, and `--skip STEP[,STEP]`
  leaves steps out. Both can repeat. An unknown step name is an error.
- A failed format, Clippy or test step names its first error's `file:line`
  in the summary, from Cargo's JSON diagnostics, the test panic or the
  `cargo fmt` difference.
- Without `--verbose`, only error lines and compiler errors are echoed and
  printed. `--verbose` echoes the full Cargo log and keeps its last lines.
- `--json` prints the whole result on standard output for CI and agents.
  Progress and Cargo output go to standard error.

The `steelgum_validate` MCP tool returns the compatibility report alone, and
`steelgum_verify_game` runs the same steps, with `only`, `skip` and
`verbose` arguments.

## Run the Door Game examples

To run the game rules without opening a window:

```sh
cargo run -p door-game -- --demo
cargo test --workspace
```

The demo prints the final game state as JSON and exits with an error if the
player fails to reach the goal. Inspect a room file with
`cargo run -p door-game -- --inspect examples/door-game/scenes/room.json`.

The Bevy runner pins Rust 1.99.1. Interactive play requires a
working graphical session and graphics adapter.

```sh
cargo run --manifest-path apps/door-game-bevy/Cargo.toml
```

Use WASD or the arrow keys to step on the blue plate and reach the green goal
through the orange door. The door stays open for three seconds after you leave
the plate. Press R to restart and Esc to quit.

The Bevy game is built on Steelgum's runner kit, so it takes the standard
game command line (see `--help`). Capture renders listed shots offscreen,
with no window, and needs a graphics adapter. It writes each PNG and
`capture-results.json` with the game's state and frame times:

```sh
echo '{"version": 2, "offscreen": true, "shots": [{"name": "room", "position": [0, 1.5]}]}' > shots.json
cargo run --manifest-path apps/door-game-bevy/Cargo.toml -- --capture shots.json --capture-dir captures
```

The playtest route in `playtests/door-room.json` walks through the door and
checks the game's published state. It runs headless, without a GPU:

```sh
cargo run --manifest-path apps/door-game-bevy/Cargo.toml -- --playtest playtests/door-room.json
cargo run --manifest-path apps/door-game-bevy/Cargo.toml -- --describe
```

Pass `--scene path/to/room.json` to the runner to play, capture or test an
edited scene. The headless demo accepts the path after `--demo`.

Press F6 in the installed workspace to check for updates. Packaged
installations also check in the background at startup. Source builds use
Cargo for updates.

The [Steelgum install page](https://brumley.info/steelgum/) offers native x64
Linux packages through `apt` or `dnf` on supported releases and a user-local
AppImage. To switch from the AppImage, run the System Install command again.

Run `python3 scripts/verify.py` for local verification, or add
`--headless-only --offline` to verify the headless components using cached
dependencies. `--changed [BASE]` is the fast inner loop: it runs hygiene and
the script tests, then formats, lints and tests only the packages that the
files changed since `BASE` (default: the merge base with `dev`) contain or
reach through path dependencies. It builds the desktop app only when
`apps/steelgum-gpui` changed. `--log PATH` writes the checks' output to a new
file and shows only progress. Verification needs `cargo install --locked cargo-deny
cargo-machete`, and `python3 scripts/install_hooks.py` runs it before each
push to `dev` or `main`; [hygiene](docs/hygiene.md) lists its rules. See
[agent guidelines](AGENTS.md) for development rules and [release and
updates](docs/release.md) for the first public release plan.
