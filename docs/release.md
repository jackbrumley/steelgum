# Steelgum release and updates

Steelgum follows the shared [App Standard](https://github.com/jackbrumley/jackbrumley.github.io/blob/main/APP_STANDARD.md)
and [Release and Update Standard](https://github.com/jackbrumley/jackbrumley.github.io/blob/main/RELEASE_STANDARD.md),
adapted to a native Rust desktop application. The updater, installers,
packaging recipes and project page live in this repo.
The shared checkout used here was `d551587` from 16 November 2026. GitHub
DNS prevented fetching its current remote head from this workspace.

## Site and identity

Use `https://brumley.info/steelgum/` as the initial public install page and
installer script location. Follow the shared install page design and app
catalogue. If the release repository is in the same GitHub account as the
portfolio site, `main:/docs` can supply the project Pages site. If the release
repository is in the Steelgum organisation, publish the `/steelgum/` paths
from the portfolio account using the verified release content. Project Pages
only inherits a custom domain from the same account. Confirm the canonical
release repository, Pages routing and exact installer URLs before shipping
a build that uses them. [GitHub Pages domain inheritance](https://docs.github.com/en/pages/configuring-a-custom-domain-for-your-github-pages-site/about-custom-domains-and-github-pages#using-a-custom-domain-across-multiple-repositories)

If the maintainer secures `steelgum.org`, it can become the public site.
Keep serving the original HTTPS installer URLs for installed clients when
the site moves. The first updater downloads only from those URLs.

The current packages and native window use `info.brumley.steelgum`. Confirm
that identity before the first release and preserve it afterward. The
`steelgum` config directory respects
`XDG_CONFIG_HOME` on Linux and `%USERPROFILE%\.config\steelgum` on Windows.
Keep project data in the project, separate from application settings and logs.

## Logging and crashes

`steelgum_platform::log` (`crates/steelgum-platform/src/log.rs`) owns diagnostic logging for
the editor, the MCP server, game runners and their command lines. These
are intentional variations from App Standard section 3:

- Logs live in the per-user state folder (`steelgum_platform::user_folders::state`),
  as `logs/<program>.log`, not in `<config>/debug/`. Logs are state, and the
  state folder already holds playtest history. The update log, which
  `steelgum-update` owns, stays at `<config>/debug/update.log`.
- The editor, the MCP supervisor, its workers and several agents' servers
  run at once and share one log per program. Each line names its process,
  `[2026-12-04T10:15:30.123Z] WARN [pid 4120]: message`, and a log is moved
  to `<program>.previous.log` only when it passes 1 MiB at start-up,
  instead of on every start.
- Timestamps are UTC RFC 3339 with milliseconds. Local time with an offset
  needs a time-zone dependency the headless workspace does not have.
- Levels are `ERROR`, `WARN` and `INFO`, called directly rather than through
  the `log` crate, because Bevy's `LogPlugin` claims the global `log` logger
  in runners and renders. There is no level setting yet.
- Every entry is also written to standard error. A `SESSION START` entry
  records the program, Steelgum version, build profile, platform, desktop
  and session type, executable and arguments. The panic hook writes the
  panic message, location and thread before the default hook runs.

Still to do: `cargo dev` does not start the log yet, and the diagnostics UI
(Copy log, Open log, System info) remains first-release work.

## Update design

1. Read the canonical GitHub repository's `releases/latest` API. Compare the
   stable release tag with the installed version. The website hosts the
   installers and user-facing copy. GitHub Releases owns version discovery and
   assets, as it does for the other apps. The request uses rustls with the
   pure-Rust RustCrypto provider and verifies GitHub's certificate against
   the compiled-in Mozilla roots from `webpki-roots`
   (`crates/steelgum-update/src/tls.rs`). No C or assembly cryptography is
   linked; `deny.toml` bans `ring` and `aws-lc`. See
   [Native dependencies](native-dependencies.md).
2. Packaged installs check in the background and log failures. F6 and
   **Settings → Updates** run a manual check. A native dialog
   shows the result, and the Updates page shows the last check time.
   The app offers release notes and asks before installing any update.
   `steelgum_update::prompt::UpdateFlow` owns these steps and their text
   for every app. Each app only renders the prompts.
3. Use the same installer for a fresh install and an update. Verify each
   package against its SHA-256 release-asset digest before modifying the
   installation. Preserve the installation variant, settings and projects.
4. Hand off to a separate updater process before exiting the desktop app.
   Relaunch on success. On failure, reopen the installed version if it remains
   available and report the failure with the location of `debug/update.log`.
   The updater waits for the running process to exit before changing files.
   One module resolves the application's update log location.

The workspace also exposes `steelgum --check-updates` for a JSON status and
`steelgum --update` to start the installed application's worker for a newer
stable version. `--update-failed` is reserved for the worker's failure relaunch.

This updater applies to an installed Steelgum desktop application. Games in
source repositories choose their Steelgum dependency with Cargo and retain
their own release process. Updating the desktop tooling must not rewrite a
game's declared dependency or its authored project files.

## Desktop packages

The Linux and Windows installers launch the GPUI workspace as `steelgum`.
They also install `steelgum-player` alongside it for the bundled game. The
workspace owns update checks, and the player opens only when launched for
Play. The source-only `cargo dev` watcher stays outside the packages.
Opening a worktree uses the system Git executable. Set up Git on Windows or
when using the AppImage to review your projects. Native Linux packages
declare Git as a package dependency.

Build the x64 `.deb`, `.rpm` and AppImage from the staged workspace and player,
launcher and icon on Ubuntu 22.04. `scripts/release-assets.mjs` selects both
Cargo manifests and uses the workspace version for release metadata. The
released workspace and bundled player report `steelgum X.Y.Z` with
`--version`. Linux and Windows install verification checks these versions
and the workspace's update status. Verify linked and runtime-loaded
libraries on supported distributions and launch the installed workspace on
Wayland and X11 before promoting a release.

The default Linux installer uses `.deb` on Mint, Ubuntu and supported Debian
versions or `.rpm` on Fedora. `--system` requires a native package and
administrator authentication. `--appimage` installs without administrator
access. Older releases with only an AppImage still work with the default
installer. A successful system install removes the current user's AppImage
launcher, icon and executable so they cannot shadow the system package.

F6 updates use the same format as the installed application. For system
packages, the update downloads the verified GitHub Release asset and gives it
to the package manager. The uninstall script supports both formats and keeps
settings, projects and logs. Use `--appimage` or `--system` to remove just that
format when both are present.

## Dependency maintenance

The **Dependency refresh** workflow (`.github/workflows/dependency-refresh.yml`)
runs every Monday at 03:23 UTC and on demand from the Actions tab. It:

1. Runs `python3 scripts/dependency_refresh.py` on `dev`. The script runs
   `cargo +VERSION update --verbose` in the root, `apps/door-game-bevy`,
   `apps/steelgum-gpui` and `crates/steelgum-bevy` workspaces with the
   toolchain from `rust-toolchain.toml`. Cargo stays within the version
   ranges in each `Cargo.toml` and the pinned Rust version.
2. Verifies the new lockfiles with the CI jobs on Linux and Windows:
   `scripts/verify.py`, which includes `cargo deny check` for all four
   workspaces.
3. Force-pushes one commit to `deps/weekly` and opens or updates one pull
   request to `dev`. The body lists every changed crate, old to new, and
   every crate that **needs a manual upgrade**: a newer release that is
   semver-incompatible, pinned, or needs a newer Rust.

Nothing merges the pull request automatically. Jack or a coordinator reviews
and merges it. The workflow replaces `deps/weekly` each week, so fix a failure
on `dev` rather than on that branch. A failed verification fails the run and
opens no pull request; the job summary still lists the updates. Upgrade a
crate past its `Cargo.toml` range in its own change, with its code changes.

Run the same refresh locally from the repository root:

```sh
python3 scripts/dependency_refresh.py --dry-run   # report only
python3 scripts/dependency_refresh.py             # update the four lockfiles
python3 scripts/verify.py
```

`--body FILE` also writes the summary, cut to fit a pull request body.
`scripts/test_dependency_refresh.py` tests the summary, and `verify.py` runs
it. `npm run release:prepare` also refreshes the workspace packages' own
lockfile entries when it bumps the version.

The workflow needs these repository settings:

- **Settings → Actions → General → Workflow permissions:** allow GitHub
  Actions to create pull requests.
- The workflow file must be on the default branch for the schedule to run.
  It always refreshes `dev`.

## Before publishing the packaged workspace

- Choose the open-source licence, update the RPM `License` field, and verify
  the redistribution terms for packaged dependencies and shipped assets.
- Establish `dev`, `main` and the canonical release repository. The code
  currently uses the checkout's `jackbrumley/steelgum` remote. If the project
  moves to the organisation, update the release workflow, installers,
  updater and site together before tagging.
- Use plain `X.Y.Z` versions and `vX.Y.Z` tags. GitHub CI builds and verifies
  all four assets from a tagged prerelease. Linux jobs exercise AppImage
  installs, migration to `.deb` and `.rpm`, native reinstalls and removal.
  Promote only after those jobs and the release notes pass.
- Run the graphical release candidate on Linux and Windows and verify the F6
  dialogs, background check, restart, and Open Update Log. The diagnostics UI
  for the session log remains first-release work.
- Test fresh install, re-install and update on Linux and Windows. Verify
  failure and relaunch behaviour, including a failed digest check and paths
  with spaces. Check the real site and updater URLs before promotion.

## Landing engine and game changes together

`cargo dev land` verifies every paired game (`tools/steelgum-dev/src/land/games.rs`,
today Groundsector) against the candidate `dev`, and refuses a change that
breaks one. It first runs the candidate's own `scripts/game_audit.py` on each
game (`tools/steelgum-dev/src/land/game_audit.rs`), so the audit uses the
candidate's rules, ledger versions and porting plan, then the full
verification with `cargo dev verify-game`. An engine change that changes a
game's API, or the audit rules a game's ledger was measured with, therefore
needs its game change in the same landing, or neither could land first:

```sh
cargo dev land --check formats --with-game groundsector=formats-upgrade
cargo dev land formats --with-game groundsector=formats-upgrade --push
```

- `--with-game GAME=BRANCH` verifies the candidate against the game's
  `BRANCH` instead of its `main`. It works with `--check` too and may be
  given once per paired game. A paired game without it uses its `main`.
- A game that fails the candidate's audit refuses the landing or check
  before the full verification starts, even with `--skip-verify`. Land
  prints the game, its branch, the audit's summary and errors, and the
  fix: on a game branch that fast-forwards from the game's `main`, run
  `python3 scripts/game_audit.py GAME_CHECKOUT` from the engine branch's
  worktree, apply the fix it names (after a rules change,
  `--rebaseline-rules-changed --reason "..."`), commit, and land with
  `--with-game GAME=BRANCH`.
- Before queueing, land refuses a `BRANCH` that does not fast-forward from
  the game's `main`, and names the `git rebase` that fixes it.
- Right after `dev` moves, land fast-forwards the game's `main` to the
  exact commit it verified: `git merge --ff-only` in the worktree that has
  `main` checked out (it must have no uncommitted changes to tracked
  files), or a compare-and-swap `git update-ref` when none has. With
  `--push`, and once the desktop build passes, it pushes the game's `main`
  to the game's `origin` after `dev`. A check never moves a game.
- If the game cannot follow, for example because its `main` moved since
  the check or has uncommitted changes, land prints `GAME NOT UPDATED` with
  the commands that finish the fast-forward by hand, and exits with a
  failure. `dev` has already moved at that point, so run those commands
  before anything else lands.

## Cleaning up after landings

A successful `cargo dev land` removes the landed branch's worktree and its
target folders when the worktree is clean, not locked and not in use by a
running process, prints why it kept one otherwise, and wipes any target folder in the land caches over the
25 GB budget. The candidate's verification runs with `CARGO_INCREMENTAL=0`.
For everything else, run `cargo dev clean` (a dry run) and
`cargo dev clean --apply`; the README's "Keep build output in check" lists
its rules.

## Release procedure

Set up the canonical `main` and `dev` branches and enable GitHub Pages from
`main:/docs` before first promotion. Run the Release workflow manually from
GitHub to build test packages without creating a release.

From a clean `dev` checkout, use:

```sh
npm run release:prepare -- X.Y.Z
git push origin dev vX.Y.Z
npm run release:verify
mkdir -p release-artifacts
npm run --silent release:notes > release-artifacts/release-notes.md
```

Wait for the tag's release workflow to finish before verification. Fill in
the notes, keeping the generated Downloads block, and upload the notes to
the prerelease. Run `npm run release:promote` only with the maintainer's
authorisation. It requires the tag workflow to have passed, validates the
release assets and notes, advances `main`, and verifies the served installer
files before it makes the release visible to updaters.
