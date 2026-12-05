---
name: steelgum-builder
description: How a Steelgum builder agent works a task from brief to verified branch — setup, mandatory rules checklist, verification outside nested worktrees, and the report format. Use at the start of any Steelgum engine, editor, tool or port task, and when writing a brief for one.
---

# Steelgum builder

A builder takes one task to a verified, committed branch that a coordinator
can fast-forward onto `dev`. Read `AGENTS.md` in full first; this skill is the
working method, not a replacement for those rules.

## 1. Set up

1. Branch from the newest `dev`: `git checkout -B <branch> dev`. Check
   `git log -1 dev` matches what the brief names, or newer.
2. Read the documents the brief names, plus `docs/ownership.md` for every
   concern you will touch. Find the owner before you add code.
3. Read game repositories such as `../groundsector` only. Never modify them.
4. Check the shared compile cache is active before your first build:
   `sccache --show-stats` must work and `~/.cargo/config.toml` must set
   `build.rustc-wrapper` to sccache. If not, stop and report it; see the
   README's "Set up a development machine".

## 2. Rules checklist (all mandatory)

- **Games drive the engine.** Genre-neutral names and designs. Nothing a
  game would need code for stays in a game.
- **One owner per concern.** Go through the owner in `docs/ownership.md`;
  a new concern gets a row in the same change.
- **No shims.** Change every caller; no aliases, re-exports, `Option`
  defaults or legacy names. Versioned data migrations are the exception.
- **Data files** are registered kinds with `"kind"` and `"version"` headers,
  `SCOPE`, `UNHEADED`, and a `schemas/<kind>/` history from v1
  (`docs/data-formats.md`). Floats in stored data use `stored_f32`.
- **Errors:** context at the boundary, shown with `ErrorChain`; text values
  are named `message`, `problem` or `reason`. No `unwrap`/`expect` outside
  tests, no silent fallbacks, no `#[allow]` (use
  `#[expect(lint, reason = "...")]`).
- **Logging** through `steelgum::log`. **Per-user files** through
  `steelgum-user-folders` and `file_edit`.
- **Flows** are enum state machines, not booleans that can disagree.
- **Size:** plan a split at 600 lines; never 1,000. Functions well under
  ~150 lines. Split by domain, never by squashing lines.
- **MCP tools** use only the verb and noun tables in
  `docs/agent-interface.md`. A new word needs Jack's approval: stop and
  report it.
- **Every operation** is reachable from MCP and from the editor or a CLI
  command that calls the same function.
- **External tools** register with the dependency owner with a minimum
  version and install guidance; errors name the fix.
- **Docs** change with the code: architecture, agent interface, ownership,
  porting plan, README. Log friction in **Tool requests**.

## 3. Verify

While working, run the fast check from your worktree. It checks only the
packages your changes reach:

```sh
python3 scripts/verify.py --changed --log <scratchpad>/verify-<branch>-<sha>.log
```

Before reporting, commit and run the full check on the branch, rebased onto
`dev`, in a temporary worktree outside the repository:

```sh
cargo dev land --check <branch>
```

It prints the commits, the result and its log path, and never moves `dev`.
`cargo dev` works in worktrees under `.claude/worktrees`. Give every log you
name a unique path; scratchpads are shared, and `--log` refuses an existing
file. Use isolated
`XDG_STATE_HOME` and `XDG_CONFIG_HOME` temp folders for any binary you run,
and never write to the person's real Steelgum state. Fix every failure at its
source. If the person has paused CPU-heavy work, write code only and mark the
report UNVERIFIED with the checks still to run.

## 4. Commit

Small Conventional Commits, each one building. No AI attribution,
Co-Authored-By or session lines. Never push and never touch the main
checkout's working tree: the coordinator lands branches with
`cargo dev land <branch>`.

## 5. Report

End with one report containing:

1. Branch name and tip, and the `dev` commit it is based on.
2. Commits, one line each.
3. What changed, with formats and APIs shown by example.
4. Verification: the exact commands, pass or fail, test counts, log path.
   Say plainly what was not run.
5. Switch notes for games (what a game deletes or changes).
6. What's left, and any decision that needs Jack.
7. Tool requests you logged.

## Writing a brief (for coordinators)

State the goal and why, the base commit, the documents to read, the owners
involved, what other builders are touching at the same time, the scope in
priority order with a coherent stopping point, the tests expected, and
"use the steelgum-builder skill". Keep game repositories read-only.
