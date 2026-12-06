# Vision

Steelgum is a game engine built so that one person with AI agents can make
a large, polished 3D game. The person decides how the game looks, sounds
and feels. The engine and the agents do the rest, and the engine catches
mistakes the moment they are made.

This page explains the goal, why the design looks the way it does, and why
the maintainer expects it to work. Read it before anything else. The
[Architecture](architecture.md) page describes how the engine is built, and
the [Engine porting plan](engine-porting.md) orders the work.

## The goal

A solo developer should spend their time on what makes a game fun, cool or
interesting:

- art direction, mood and lighting ("make it dustier", "make it a sunset");
- the feel of movement and gunplay;
- level design, pacing and the core loop.

They should never spend hours checking that a tree isn't floating, a door
opens, a player can't fall through the floor, or a spot on the map doesn't
trap people. Many shipped games carry bugs like these for years. In
Steelgum, the engine and agents find them, report them with a location and
a fix, and the developer never has to look.

The working loop the project aims for:

1. The developer describes what they want, to an agent or in the editor.
2. The agent makes the change through Steelgum's tools and authored data.
3. Steelgum validates the change at once, and agents playtest it headlessly.
4. The developer looks at the result (a capture, or Play) and tweaks it by
   hand or by asking again.

## Games are data

A Steelgum game holds data, assets and a thin plugin. It holds no
gameplay code. Every system (movement, cameras, animation, items, physics,
audio, screens, networking) lives in the engine, is genre-neutral and is
configured by versioned data files. When a game needs something the engine
can't do, that is an engine gap: it is built in the engine properly, then
the game uses it. A tool fails the build if a game's code grows.

This costs time up front: the first playable takes longer than letting an
agent write game code. It pays back for the rest of the project:

- **A gap is fixed once, for every game.** Each game leaves the engine
  better for the next one, so work compounds instead of being repeated.
- **Data can be checked before anyone plays.** A schema and validation
  rules refuse a bad edit with the file, the field and the fix, the way a
  type checker or a validated web API does. Code mostly fails at runtime.
- **Changes are small, readable diffs.** "Crouch speed 1.8 → 2.1" is easy
  to review, and many agents can work at once without tangling each other.
- **Projects maintain themselves.** Every file carries a kind and a
  version. When a format changes, a migration upgrades every project file
  automatically when the project opens. Code written by agents can't be
  migrated like that, which is why such codebases decay.
- **Humans and agents share one model.** Every operation is reachable
  through MCP for agents, the editor for humans and the CLI for scripts,
  all calling the same code. Steelgum stays usable with no AI at all.
- **Hard systems are owned and measured once.** Networking, physics and
  animation each have one owner with tests and measured costs, instead of
  every game bringing its own lag and performance cliffs.
- **Agents stay effective as the game grows.** Editing a short, validated
  profile needs little context. Editing a huge codebase needs more every
  week.

## Catch problems when they are written

The aim is the same shift TypeScript brought to JavaScript: move bugs from
"a tester finds it next month" to "the edit is refused, with a reason, now".

- Schemas and validation on every authored file, at every edit.
- Rule checks on scenes: overlaps, blocked doors, clearance, stance shapes
  against colliders, missing clips and textures.
- Deterministic playtests that agents run headlessly on every change.
- Planned: a **world audit** that sweeps a whole map automatically, reporting
  floating or sunken props, overlapping surfaces, places bots get stuck or
  fall through, and interactables that can't work, each with a location and
  a capture (see [Engine porting plan](engine-porting.md#world-audit)).

Validation catches structure, not fun. Feel, balance and how a map plays
still need people. The point is that their time goes there, not on
clerical bugs.

## Strict rules make agents scale

Agent-written software holds up at scale when the rules are strict and
checked by tools, not left to judgement. Steelgum enforces its rules
mechanically:

- a hygiene check for the repository rules, Clippy at its strictest, and
  tests;
- one owner per concern, listed in the [Ownership register](ownership.md);
- versioned file formats that freeze once they land, with automatic
  migrations;
- a closed vocabulary for MCP tool names;
- one landing queue that verifies every change, and the paired games,
  before `dev` moves;
- a ledger that stops game code from growing.

## Why this is expected to work

The maintainer has already built two large production applications solo
with AI agents under rules like these. One of them is past a million lines
of code, and both are in daily use by an organisation's management teams.
AI handled the boilerplate while the maintainer set the direction, the look
and the feel. Steelgum applies the same approach to games: the engine and
its rules play the part of the boilerplate, and the developer keeps the
creative direction.

## The demonstrator game

Groundsector is a
large-scale combined-arms multiplayer shooter: up to 100 players, maps of
several kilometres and dedicated servers. It is Steelgum's demonstrator. It
exists to show what Steelgum can do and to expose what it is missing, not
to ship at any cost. Its gaps are fixed properly in the engine, never in
the game. A second, small game in another genre will follow the
two-player networking prototype, to prove the engine isn't shaped around
one game.

The build order: networking, a 100-bot load test, terrain and large worlds,
asset import and props, attachments, audio, vehicles, then the core game
loop as data.

## Where this sits

Engines built for AI agents became an active field in 2026: several open
source engines, many of them in Rust, expose MCP servers, text scenes and
headless runs, and the big engines gained MCP plugins. Most let agents
write the game's code. What sets Steelgum apart is the strictness: games
as validated data with no game code, engine-owned systems, versioned
formats that maintain themselves, and the machinery for many agents to
work at once without making a mess, aimed at a game far larger than a
prototype.
