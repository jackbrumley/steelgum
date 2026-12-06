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

### Keep build output in check

Every worktree builds four Cargo workspaces of 10 to 30 GB each, and Cargo
never removes old artifacts. `cargo dev clean` is the one tool that removes
build output and worktrees:

```sh
cargo dev clean                    # dry run: every worktree and target folder, with size and state
cargo dev clean --apply            # remove what the rules allow, and report the bytes freed
cargo dev clean --apply --budget-gb 40
```

It lists every worktree of the repository with its branch, state (landed,
active, dirty, locked, detached, missing) and target size, the land and
check workspaces (`../steelgum-landing`, `../steelgum-checks/*`, the old
`../steelgum-land`) and the build caches beside them. `--apply` removes:

- landed worktrees that are clean and not locked, with their targets. A
  branch is landed when every commit has a patch-equivalent on `dev`, when
  `dev` was fast-forwarded to it, or when its files equal a `dev` commit. A
  branch with no commits of its own yet counts as active;
- check workspaces whose process has ended, and the landing workspace when
  no landing holds or queues for the lock;
- any single target folder over the budget (25 GB, or `--budget-gb N`),
  wiped whole unless a Cargo build is running in it. The shared sccache
  rebuilds most of it.

It never removes the main checkout, a dirty or locked worktree, or one with
commits not on `dev`, and prints why it kept each. It also keeps any
worktree, workspace or target folder that a running process uses, in the
dry run as well, and names the process:
`keep: in use by pid 2576689 (steelgum-gpui, runs from here)`. On Linux a
process uses a folder when it runs a program from it, works in it, or has a
file in it open or mapped (read from `/proc`). Processes of other users and
kernel threads cannot be read; their count is added to the reason of each
removal. On Windows the check renames the folder and back, which Windows
refuses while a process uses it, so the reason cannot name the process.
Other systems are not checked yet, and each removal says so. Run `cargo dev clean
--apply` when disk runs low; never delete another session's worktree by
hand.

### Check this computer

Steelgum relies on a few programs and libraries that it does not ship.
Check this computer with:

```sh
steelgum --check-setup
steelgum --check-setup --json
```

From a source checkout, run it as
`cargo run --manifest-path apps/steelgum-gpui/Cargo.toml -- --check-setup`.
It exits with an error when a required dependency has a problem.

The editor runs the same check in the background at launch. If a required
dependency, or an optional one the open project uses, is missing, too old or
broken, a window lists each problem with what it is for, the minimum version
and the install commands for this system, with buttons to copy them. **Set
path…** points Steelgum at a copy installed somewhere else, and **Check
again** reruns the check. Settings → Setup shows every dependency's status at
any time. Steelgum looks for each one at the path set there, then on `PATH`,
then in the places its installers use.

<!-- setup-table: generated from crates/steelgum/src/dependencies/registry.rs -->
| Dependency | Category | Need | Steelgum needs it to | Minimum version |
| --- | --- | --- | --- | --- |
| Git | Projects | Required | open projects, which are Git repositories | 2.11 |
| GPU driver | Rendering | Required | draw the viewport, game windows and renders | Any |
| rustup | Game builds | Optional | build and play games | Any |
| Rust toolchain (Cargo) | Game builds | Optional | build and play games | The project's rust-toolchain.toml (1.99.1) |
| ALSA development files | Game builds | Optional | build games that play sound | Any |
| Blender | Assets | Optional | run asset recipes | 4.2 |
| sccache | Development speed | Recommended | compile Steelgum from source quickly, sharing one cache across worktrees | 0.21.0 |
| Python 3 | Projects | Optional | upgrade the game ledger of a project that has one | 3.8 |

**Git.** The Changes panel reads `git status --porcelain=v1`, which Git 2.11 introduced.

- Linux, apt (Debian, Ubuntu): `sudo apt install git`
- Linux, dnf (Fedora): `sudo dnf install git`
- Linux, pacman (Arch): `sudo pacman -S git`
- Linux: [Git for Linux](https://git-scm.com/downloads/linux)
- Windows, winget: `winget install --id Git.Git -e --source winget`
- Windows: [Git for Windows](https://git-scm.com/downloads/win)
- Windows: Restart Steelgum afterwards so it sees the new PATH.

**GPU driver.** Any driver works if a renderer starts with it: Vulkan on Linux, Direct3D 12 or Vulkan on Windows.

- Linux, apt (Debian, Ubuntu): `sudo apt install mesa-vulkan-drivers vulkan-tools`
- Linux, dnf (Fedora): `sudo dnf install mesa-vulkan-drivers vulkan-tools`
- Linux, pacman (Arch): `sudo pacman -S vulkan-icd-loader vulkan-tools vulkan-radeon vulkan-intel`
- Linux: [NVIDIA drivers](https://www.nvidia.com/en-us/drivers/)
- Linux: NVIDIA cards need NVIDIA's own driver instead of Mesa. Run `vulkaninfo --summary` to see whether Vulkan works.
- Windows: [AMD drivers](https://www.amd.com/en/support/download/drivers.html)
- Windows: [Intel drivers](https://www.intel.com/content/www/us/en/download-center/home.html)
- Windows: [NVIDIA drivers](https://www.nvidia.com/en-us/drivers/)
- Windows: Install the current driver from your GPU's maker.

**rustup.** Any rustup installs the toolchain a project's rust-toolchain.toml pins.

- Linux, rustup installer: `curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh`
- Linux, apt (Debian, Ubuntu): `sudo apt install rustup build-essential`
- Linux, dnf (Fedora): `sudo dnf install rustup gcc && rustup-init`
- Linux, pacman (Arch): `sudo pacman -S rustup base-devel`
- Linux: [rustup](https://rustup.rs/)
- Linux: Game builds also need a C linker: build-essential, gcc or base-devel above.
- Windows, winget: `winget install --id Rustlang.Rustup -e`
- Windows, winget (the C++ build tools Rust links with): `winget install --id Microsoft.VisualStudio.2022.BuildTools -e --override "--quiet --wait --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"`
- Windows: [rustup](https://rustup.rs/)
- Windows: Restart Steelgum afterwards so it sees the new PATH.

**Rust toolchain (Cargo).** Games build with the Rust version their rust-toolchain.toml pins, which Steelgum's own pin matches.

- Linux, rustup: `rustup toolchain install 1.99.1`
- Linux: [rustup](https://rustup.rs/)
- Linux: Install rustup first if the command is missing.
- Windows, rustup: `rustup toolchain install 1.99.1`
- Windows: [rustup](https://rustup.rs/)
- Windows: Install rustup first if the command is missing.

**ALSA development files.** Games link to the system's ALSA library for sound; any version links.

- Linux, apt (Debian, Ubuntu): `sudo apt install libasound2-dev`
- Linux, dnf (Fedora): `sudo dnf install alsa-lib-devel`
- Linux, pacman (Arch): `sudo pacman -S alsa-lib`
- Linux: [ALSA](https://www.alsa-project.org/wiki/Download)

**Blender.** The recipe step scripts use the Principled BSDF and node group interfaces of Blender 4.0 and the mesh normals without Auto Smooth of 4.1; 4.2 is the first LTS release with all of them. They are tested with Blender 5.3.

- Linux, snap: `sudo snap install blender --classic`
- Linux, Flatpak: `flatpak install flathub org.blender.Blender`
- Linux, apt (Debian, Ubuntu): `sudo apt install blender`
- Linux, dnf (Fedora): `sudo dnf install blender`
- Linux, pacman (Arch): `sudo pacman -S blender`
- Linux: [Blender](https://www.blender.org/download/)
- Linux: Distribution packages can be older than 4.2. If yours is, use snap, Flatpak or the download.
- Windows, winget: `winget install --id BlenderFoundation.Blender -e`
- Windows: [Blender](https://www.blender.org/download/)

**sccache.** Steelgum's development machines share one compile cache through sccache 0.21.0; older releases are untested with the pinned Rust toolchain.

- Linux, cargo: `cargo install sccache --locked`
- Linux, cache folder and size (30 GiB): `mkdir -p ~/.config/sccache && printf '[cache.disk]\ndir = "%s/.cache/sccache"\nsize = 32212254720\n' "$HOME" > ~/.config/sccache/config`
- Linux, make Cargo use it: `printf '\n[build]\nrustc-wrapper = "sccache"\n' >> ~/.cargo/config.toml`
- Linux: [sccache prebuilt releases](https://github.com/mozilla/sccache/releases)
- Linux: Installed editors do not need it. Run `sccache --show-stats` during a build: cache hits should rise.
- Windows, cargo: `cargo install sccache --locked`
- Windows, cache size (30 GiB): `setx SCCACHE_CACHE_SIZE 30G`
- Windows, make Cargo use it (PowerShell): `` Add-Content "$env:USERPROFILE\.cargo\config.toml" "`n[build]`nrustc-wrapper = `"sccache`"" ``
- Windows: [sccache prebuilt releases](https://github.com/mozilla/sccache/releases)
- Windows: Installed editors do not need it. Run `sccache --show-stats` during a build: cache hits should rise.

**Python 3.** The game ledger's versions module (`scripts/game_ledger_versions.py`), which a project upgrade runs, uses assignment expressions and positional-only parameters from Python 3.8.

- Linux, apt (Debian, Ubuntu): `sudo apt install python3`
- Linux, dnf (Fedora): `sudo dnf install python3`
- Linux, pacman (Arch): `sudo pacman -S python`
- Linux: [Python](https://www.python.org/downloads/)
- Windows, winget: `winget install --id Python.Python.3.12 -e`
- Windows: [Python](https://www.python.org/downloads/windows/)
- Windows: Restart Steelgum afterwards so it sees the new PATH.
<!-- end setup-table -->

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
cargo dev land BRANCH --no-wait    # stop at once if another landing holds the lock
```

`land` refuses a main checkout with uncommitted changes to tracked files;
untracked files are fine. It fetches `origin`, catches the local `dev` up
with `origin/dev` when that is a fast-forward, and rebases a detached copy of
`BRANCH` onto `dev` in a temporary worktree beside the main checkout
(`../steelgum-landing/steelgum`). A conflict aborts the rebase and lists
each file and how it conflicts. Next it runs the candidate's game audit on
every paired game (see below), then `python3 scripts/verify.py
--log` there, with a log in the system temporary folder under
`steelgum-land/`. The same run verifies every paired game against the
candidate (see below). It then
fast-forwards `dev` in the main checkout, builds the desktop app and pushes
only with `--push`. `land` never force-pushes or rewrites `dev`, and leaves
`BRANCH` itself untouched. If `dev` moves while the checks run, it stops and
asks for another run. The worktree is removed at the end. Its Cargo target
folders move to `../steelgum-land-cache`, so the next landing builds
incrementally.

Landings take turns. The lock is `.git/steelgum-land.lock`, a
`steelgum.land-claim` JSON document naming the holder's process ID, branch
and start time. A landing that finds it held prints the holder and waits;
waiting landings queue in `.git/steelgum-land-queue/` and take the lock in
order of arrival. A lock or queue entry whose process has ended (on Linux,
also a process ID reused by a newer process) is taken over or removed with
a notice, so nobody deletes it by hand. Ctrl+C, SIGTERM and SIGHUP leave
the queue cleanly. `--no-wait` stops at once instead of queueing.

`--check` never moves `dev`, so it takes no lock and does not queue. Each
check gets its own worktree, `../steelgum-checks/BRANCH-PID-N`, removed when
it ends, even after a failure or Ctrl+C; one left by a killed check is
removed by the next check. Checks share the build cache
`../steelgum-checks-cache` folder by folder: a target folder another check
holds is built afresh through `sccache`. Every verification still holds one
of the machine-wide [verify slots](docs/hygiene.md#verify-slots).
Fetches from `origin` take turns through a short fetch lock,
`.git/steelgum-fetch.lock`, queued the same way, so many checks at once
never collide on Git's ref locks.
`python3 scripts/demo_land_queue.py` runs two checks and two landings at
once against a temporary repository and prints the timings.

### Paired games

Every landing and check also verifies the games listed in
`tools/steelgum-dev/src/land/games.rs`, so an engine change that breaks a
game is refused before it reaches `dev`. Today that is Groundsector's
`main`. Each game must be cloned beside the main checkout
(`../groundsector`); land stops before it queues if one is missing and
prints the `git clone` command. Land checks out the game's branch beside the
candidate, in the layout its `../steelgum/...` path dependencies expect:

```text
../steelgum-landing/steelgum       the rebased candidate
../steelgum-landing/groundsector   the game's main, detached
```

Land first runs the candidate's `scripts/game_audit.py` on each game, with
the candidate's audit rules and ledger versions, even with `--skip-verify`.
A game that fails it refuses the landing before the full verification, and
land prints the audit's errors and the fix: correct the ledger on a game
branch and land with `--with-game GAME=BRANCH`. Then
`verify.py --game ../groundsector` runs `cargo dev verify-game` on it
from the candidate, inside the same verify slot. A failing step refuses the
landing; its log names the step. Game build folders are cached in
`../steelgum-land-cache-games/` (checks: `../steelgum-checks-cache-games/`).
To pair another game, add it to that list with its folder, branch and
clone URL. An engine change that needs a game change lands both at once
with `--with-game GAME=BRANCH`; see
[Landing engine and game changes together](docs/release.md#landing-engine-and-game-changes-together).

After a successful landing (`dev` moved, and pushed with `--push`), land
removes the landed branch's own worktree and its targets when it is clean,
not locked and not in use by a running process, or says why it kept it, then wipes any land cache target
folder over the budget. Verification of the candidate runs with
`CARGO_INCREMENTAL=0`, because a one-shot build never reuses incremental
data; developer builds are unchanged.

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
`cargo run -p door-game -- --inspect scenes/room.json`.

The Bevy runner pins Rust 1.99.1. Interactive play requires a
working graphical session and graphics adapter.

```sh
cargo run --manifest-path apps/door-game-bevy/Cargo.toml
```

Use WASD or the arrow keys to step on the blue plate and reach the green goal
through the orange door, and C to crouch. The door stays open for three seconds after you leave
the plate. Press R to restart and Esc to quit.

The Bevy game is built on Steelgum's runner kit, so it takes the standard
game command line (see `--help`). Capture renders listed shots offscreen,
with no window, and needs a graphics adapter. It writes each PNG and
`capture-results.json` with the game's state and frame times:

```sh
echo '{"version": 2, "offscreen": true, "shots": [{"name": "room", "position": [0, 1.5]}]}' > shots.json
cargo run --manifest-path apps/door-game-bevy/Cargo.toml -- --capture shots.json --capture-dir captures
```

`examples/door-game/shots/crouch.json` places the player standing, then
crouched by the shot's `stance`, and shows each through the camera
profile's rigs:

```sh
cargo run --manifest-path apps/door-game-bevy/Cargo.toml -- --capture examples/door-game/shots/crouch.json --capture-dir captures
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
