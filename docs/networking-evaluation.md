# Networking evaluation

Status: **draft for Jack's decision**, 2026-12-05. Nothing here is built.
It answers step 1 of the build order in Groundsector's `docs/vision.md`:
evaluate Bevy's networking libraries, then plan the first prototype and the
100-bot load test.

## What the game needs

Groundsector's targets set the bar for every candidate:

| Need | Target |
| --- | --- |
| Players | 100 per match (50 per side), on a dedicated server |
| World | 3 × 3 km to 4 × 4 km maps |
| Authority | The server runs the real game. Clients send inputs |
| Feel | Client prediction of the local character, smooth interpolation of everyone else |
| Hits | The server rewinds time to check hits (lag compensation) |
| Scale | Interest management, so a client only receives what is near or relevant |
| Voice | Nearby voice and a squad radio, inside the game |
| Vehicles | Crewed vehicles with turrets |

Steelgum's rules add constraints. The simulation, validation and gameplay
tests stay independent of Bevy. Every concern has one owner. Systems are
engine-owned and genre-neutral, so the game writes no network code. The
runner owns the game binary. A dedicated server must run headless on Linux
and Windows.

Steelgum's current shape matters for the choice:

- Bevy is pinned at `=0.20.1` (`crates/steelgum-bevy/Cargo.toml`).
- The game rules run on a deterministic fixed tick (Groundsector: 60 Hz,
  `STEP_HZ` in `src/movement.rs`; the door game: 50 Hz).
- Physics is `steelgum-physics`: Rapier 0.36 with `enhanced-determinism`,
  **without Bevy**. There is no Avian.
- Game state is declared (`StateKey`) and published by the game each tick.
  Playtest routes drive the game through input actions, analog holds and
  game commands at fixed ticks, headless and rules-only.
- A deterministic character motor is in progress in Steelgum.

## Candidates at a glance

Facts from crates.io and GitHub on 2026-12-05. "Bevy" is the Bevy version
of the latest release.

| Library | Latest release | Bevy | Role | Activity | Licence |
| --- | --- | --- | --- | --- | --- |
| [lightyear](https://github.com/cBournhonesque/lightyear) | 0.31.0, 2026-10-21 | 0.20 | Full netcode stack: transport, sync, inputs, prediction, interpolation, lag compensation. Replication is built on bevy_replicon since 0.27 | ~1,250 stars, 87 contributors, 100+ commits since June, 73 open issues. A breaking release roughly monthly. docs.rs failed to build 0.31; no 0.31 release notes ([#1811](https://github.com/cBournhonesque/lightyear/issues/1811)) | MIT or Apache-2.0 |
| [bevy_replicon](https://github.com/simgine/bevy_replicon) | 0.45.9, 2026-12-01 | 0.20 | Server-authoritative ECS replication, no built-in I/O | ~670 stars, 41 contributors, 100+ commits since June, 26 open issues. Patch releases weekly | MIT or Apache-2.0 |
| [bevy_replicon_renet](https://github.com/simgine/bevy_replicon_renet) | 0.21.1, 2026-12-01 | 0.20 | Replicon backend over renet 2 (same organisation as replicon) | Released with each replicon version | MIT or Apache-2.0 |
| [renet](https://github.com/lucaspoffo/renet) / bevy_renet | 2.0.1 / 6.0.0, 2026-10-30 | 0.20 | UDP message channels, netcode.io auth and encryption, `renet_steam` | ~970 stars, 24 contributors, 8 commits since June | MIT or Apache-2.0 |
| [renet2](https://github.com/UkoeHB/renet2) + bevy_replicon_renet2 | 1.0.1, 2026-11-15 | 0.20 | Fork of renet: UDP, in-memory, WebTransport and WebSocket sockets, several transports on one server, cheaper acks, netcode security fixes, `renet2_steam` | 25 contributors, 37 commits since June | MIT or Apache-2.0 |
| [bevy_quinnet](https://github.com/Henauxg/bevy_quinnet) + bevy_replicon_quinnet | 0.23.0, 2026-11-16 | 0.20 | QUIC (Quinn) transport: TLS, reliable streams, unreliable datagrams | ~380 stars, 11 contributors, 42 commits since June | MIT or Apache-2.0 |
| [aeronet](https://github.com/aecsocket/aeronet) + aeronet_replicon | 0.22.0, 2026-10-29 | 0.20 | Bevy-native I/O layer: channel, WebSocket, WebTransport, Steam. Lightyear's I/O | ~140 stars, 13 contributors | MIT or Apache-2.0 |
| [naia](https://github.com/naia-lib/naia) | 0.25.0, 2026-05-12 | **0.18** | ECS-agnostic replication with per-field diffs, rooms, authority delegation; UDP and WebRTC | ~1,190 stars, 11 contributors. Previous release 2024-12; no commits on `main` since May | MIT or Apache-2.0 |
| [quinn](https://github.com/quinn-rs/quinn) / [wtransport](https://github.com/BiagioFesta/wtransport) directly | 0.11.12 / 0.7.2 | none | Raw QUIC or WebTransport; everything above the socket is ours | Both very active | MIT or Apache-2.0 |

Out of scope: [bevy_ggrs](https://github.com/gschup/bevy_ggrs) and
[matchbox](https://github.com/johanhelsing/matchbox) are peer-to-peer
rollback for small player counts and still target Bevy 0.19.

## Feature matrix

"Ours" means Steelgum would build it. "Ecosystem" means a third-party
crate exists but is unmaintained or experimental.

| Feature | lightyear | bevy_replicon (+ backend) | naia | quinn / wtransport direct |
| --- | --- | --- | --- | --- |
| Server authority | Yes | Yes (server to client only) | Yes, plus delegated authority | Ours |
| Input buffering by tick, redundancy against loss | Yes (`lightyear_inputs_*`) | Ours (client messages) | Ours | Ours |
| Clock and tick sync | Yes (`lightyear_sync`) | Ours | Partial (tick sync) | Ours |
| Prediction and rollback | Yes. Rolls back ECS components in `FixedMain`; runtime switch between predicted and interpolated per entity (0.30) | Ours. Hooks exist (receive markers, `Signature`, `ConfirmHistory`, mutate-tick tracking); [bevy_replicon_snap](https://github.com/Bendzae/bevy_replicon_snap) is unmaintained | Ours | Ours |
| Interpolation | Yes | Ours | Ours | Ours |
| Lag compensation | Yes, **Avian only** (`crates/integration/avian/src/lag_compensation`) | Ours | Ours | Ours |
| Interest management | Rooms and visibility over replicon filters | Visibility filters per client and entity (`AppVisibilityExt`) | Rooms and per-user scope | Ours |
| Delta compression | Diff-compressed components (0.28); component-level parity with its old backend not yet restored (0.27 notes) | Change detection per component; resend until acked. No field-level delta. Custom serialisers allow quantising | Per-field diffs | Ours |
| Bandwidth control | Per-link byte cap with priority accumulation (`PriorityConfig`) | Priority per entity or per client (`ReplicatePriority`, `PriorityMap`) | Bandwidth monitor | Ours (QUIC congestion control included) |
| Reliability channels | Yes | Through the backend: renet ordered, unordered, unreliable; fragmentation | Yes | QUIC streams and datagrams |
| Encryption and auth | netcode.io connect tokens; replicon `AuthorizedClient` | Backend: netcode.io connect tokens (renet, renet2) or TLS (quinnet); `AuthorizedClient` with a protocol hash check | Auth message hook | TLS |
| Steam | `lightyear_steam` (aeronet) | `renet_steam`, `renet2_steam`, aeronet Steam | No | No |
| Headless dedicated server | Yes | Yes; `client` and `server` features compile out unused code | Yes | Yes |
| Windows and Linux | Yes | Yes | Yes | Yes |

**Scale evidence.** None of the candidates has a public game or benchmark
near 100 players in a shooter. Lightyear has bandwidth micro-benchmarks
(`benches/criterion/benches/bandwidth`); replicon has replication benchmarks
(`benches/replication.rs`). A search found no shipped Steam game naming any
of these crates. Our own step 2 load test is the evidence, whichever we pick.

## The deciding fact

Two of lightyear's headline features do not reach Steelgum's simulation:

1. **Prediction** rolls back Bevy ECS components and replays the fixed
   schedule. Steelgum's game state lives in a Bevy-free model, and its
   physics world is a standalone Rapier world in `steelgum-physics`.
   Neither is an ECS component, so lightyear cannot snapshot or restore
   them. We would write that rollback anyway.
2. **Lag compensation** is implemented in lightyear's Avian integration.
   Steelgum uses Rapier. We would write the hitbox history and rewound
   queries anyway.

What lightyear would still give us is input buffering, clock sync,
interpolation and its bandwidth cap. Those are small, well understood
pieces, and they must read Steelgum's tick and input actions. Meanwhile
lightyear's replication layer **is** bevy_replicon since 0.27, so choosing
replicon is choosing the substrate lightyear itself depends on, without the
monthly breaking layer above it.

## Recommendation

**Use bevy_replicon for replication, renet2 (via `bevy_replicon_renet2`) as
the transport, and build the netcode on top in Steelgum: inputs by tick,
clock sync, local character prediction through the deterministic motor,
interpolation and lag compensation. Keep those in a Bevy-free crate.**

Reasons:

1. **It fits Steelgum's simulation.** Prediction and lag compensation must
   work on the Bevy-free model, the deterministic motor and Rapier. No
   library does that, so Steelgum owns them. Keeping them Bevy-free also
   lets deterministic tests cover misprediction, packet loss and rewound
   hits without sockets, the same way playtests cover rules today.
2. **Replicon is the stable, well-tested core.** It is the substrate
   lightyear moved onto. It has weekly patch releases on Bevy 0.20, reports high
   test coverage, per-client visibility filters, priority, authorisation
   with a protocol hash check, and `server`/`client` features for a slim
   dedicated server. Its API breaks less often than lightyear's, and its
   docs build.
3. **renet2 suits a dedicated-server PC shooter and our tests.** UDP with
   netcode.io connect tokens gives encryption and an auth hook for a later
   backend. Its in-memory socket lets the prototype and the load test run
   client and server in one process deterministically. It lists fixes for two
   netcode security advisories (whether renet has them is unchecked), cheaper acks, Steam
   (`renet2_steam`) and WebTransport for later. Its replicon backend is
   kept in the renet2 repository and released with it.
4. **Every library-specific type stays in one Steelgum module.** If the load
   test shows replicon cannot meet the budget, we replace that module, not
   the game.

Not chosen:

- **lightyear**: its best parts need ECS state and Avian. Monthly breaking
  releases, a failed docs.rs build and missing release notes for 0.31 add
  upgrade cost on every Bevy bump. Revisit only if we move the simulation
  into ECS components, which the architecture rules out.
- **naia**: its ECS-agnostic core and per-field diffs fit Steelgum's
  Bevy-free model well, but its Bevy adapter is two versions behind (0.18),
  it releases about once a year, and the team is small.
- **bevy_quinnet**: solid, but QUIC's TLS certificates, congestion control
  and tokio tasks add moving parts a LAN or cloud dedicated server does not
  need. It stays a drop-in replicon backend if renet2 disappoints.
- **aeronet**: a clean I/O layer, mostly useful for Steam and web transports
  through lightyear. renet2 covers what we need with a dedicated replicon
  backend.
- **quinn, wtransport or our own replication directly**: the fallback if
  replicon's per-component model is too heavy at 100 players. A Quake 3
  style snapshot with field deltas against the last acked baseline, built on
  renet2 channels, would fit the Bevy-free model best but costs the most to
  build. Decide after the load test.

## Risks

| Risk | Effect | Mitigation |
| --- | --- | --- |
| No public evidence that any Bevy netcode holds 100 players | Late discovery of a scale ceiling | Step 2 load test before any game work depends on it. Library types confined to one module so the fallback is a module swap |
| Replicon replicates whole components, resent until acked; no field-level delta | Higher bandwidth for large components | Small, quantised net components split by change rate (pose, stance, health); custom serialisers; send rate below tick rate; visibility filters |
| Visibility cost at 100 clients × many entities | Server tick spent on relevance | Steelgum computes relevance on a spatial grid and changes visibility only when a cell changes. Measure in step 2 |
| Mirroring Bevy-free state into replicated ECS components | A second copy that could drift | One writer: the net module writes components from published state each tick, as the renderer projects state. Nothing else writes them |
| We own prediction, interpolation and lag compensation | More engine work than lightyear's defaults | Scope to the local character first (vehicles later), reuse the motor's determinism, cover with deterministic tests |
| Deterministic replay of the motor across Windows and Linux | Mispredictions every tick if results differ | Prediction only needs the client to roughly match the server; corrections blend. Track misprediction rate in telemetry |
| Bevy upgrades break replicon or renet2 | Upgrade blocked | Both shipped Bevy 0.20 versions quickly; pin exact versions, as Steelgum does for Bevy |
| renet2 is maintained mainly by one person | Abandonment | Its replicon backend is small. bevy_replicon_renet and bevy_replicon_quinnet are drop-in alternatives |
| Steamworks SDK licence | Distribution terms | Only needed for Steam; keep it optional |

## Large worlds and precision

`f32` has about 0.24 mm resolution between 2 and 4 km, and 0.12 mm between
1 and 2 km. With the map origin at the centre, a 4 × 4 km map stays within
±2 km (±2.83 km at a corner), so positions, Rapier and rendering keep
sub-millimetre precision. Precision is not a reason to adopt
[big_space](https://github.com/aevyrie/big_space) for these maps. Its
Bevy 0.20 release is still `0.14.0-rc.0` and it has one commit since June,
and its grid cells would need replicating alongside every transform.

For networking, positions go on the wire as fixed-point integers relative to
the map origin, for example 1/1024 m: 22 bits per axis for ±2 km. The
lag-compensation history and interpolation buffers use the same
quantisation, so the server and clients compare equal values. Revisit
big_space or origin shifting if a map exceeds about 10 km.

## Voice

| Part | Choice | Why |
| --- | --- | --- |
| Codec | Opus at 16 to 24 kbit/s, 20 ms frames, mono, VOIP mode | The standard for game voice. Two routes: [`opus`](https://github.com/SpaceManiac/opus-rs) 0.4.0 (libopus through `opusic-sys`, built with CMake; BSD-3 libopus) or the pure-Rust [`opus-rs`](https://github.com/restsend/opus-rs) 0.1.42 (no C toolchain, bit-exact tests against libopus, but marked LLM-generated and started in 2026). See decision 6 |
| Capture and playback | `cpal`, the device layer Bevy's audio already uses | No second audio stack |
| Noise suppression | [`nnnoiseless`](https://crates.io/crates/nnnoiseless) (pure-Rust RNNoise) | Optional; no C dependency |
| Transport | A dedicated unreliable renet2 channel on the same connection | One connection, one auth. A lost voice frame is concealed by Opus |
| Routing | The server relays. Proximity voice goes to clients within the hearing range from the interest grid. Radio goes to members of the sender's radio net | Server authority over who hears whom, no peer addresses exposed |
| Playback | Spatialised through Steelgum's sound system for proximity, flat with a radio filter for the net | Voice obeys the same occlusion and environment as other sounds later |

At 24 kbit/s, ten people talking to 20 listeners each is about 5 Mbit/s of
server upload. That is small next to replication.

## Proposed architecture

```text
Game data: declared state, net rules, scenes, routes
    |
    v
crates/steelgum-net  (Bevy-free)
    tick and clock sync, input frames, quantisation, prediction and
    reconciliation, interpolation buffers, lag-compensation history,
    interest grid, bandwidth budget, voice routing, load-test report
    |
    v
crates/steelgum-bevy::net  (feature "net"; the only user of
    bevy_replicon and renet2)
    replication rules, visibility filters, channels, connect tokens,
    in-memory and UDP transports, voice capture and playback
    |
    v
Runner modes: --server, --connect, --load-test
```

### Owners

New rows for the [Ownership register](ownership.md), added when the code
lands:

| Concern | Owner | Never elsewhere |
| --- | --- | --- |
| Wire format, quantisation and net protocol version | `steelgum-net::protocol` | Serialise game state for the network anywhere else |
| Network tick, clock sync and input frames | `steelgum-net::timeline` | Read the server tick or buffer inputs by hand |
| Prediction and reconciliation | `steelgum-net::prediction` | Correct a predicted entity outside it |
| Interpolation of remote entities | `steelgum-net::interpolation` | Smooth remote state in a game or the renderer |
| Lag compensation: hit volume history and rewound queries | `steelgum-net::rewind`, querying `steelgum-physics` | Rewind time or keep pose history elsewhere |
| Interest management | `steelgum-net::interest` | Decide what a client receives elsewhere |
| Replication, transport and their crates | `steelgum_bevy::net` | Depend on bevy_replicon or renet2 in any other module or game |
| Voice codec, capture, relay rules | `steelgum-net::voice` (rules), `steelgum_bevy::net::voice` (devices) | Encode or route voice elsewhere |
| Dedicated server and client run modes | `steelgum_bevy::runner` | A game parsing its own network flags |

### Declared state becomes the replication contract

Games already declare their state with `StateKey`. Networking extends the
declaration rather than adding game code:

- An **entity kind** (character, vehicle, projectile, pickup) declares its
  networked fields, each with a quantisation (`position_mm`, `angle_12bit`,
  `percent`), a change rate (every send, on change, once) and who predicts
  it (the owning client, nobody).
- The runner generates replicon rules from the declaration. Data, not code;
  validated, versioned, and checked by `steelgum_validate`.
- Declared global state (scores, timers, doors) replicates as resources
  through the same path.
- Game commands and input actions go client to server as input frames
  tagged with the tick. They are the only client-to-server gameplay data.

### The fixed tick maps onto the network tick

- The server's network tick is the game's fixed tick (60 Hz for
  Groundsector). Replicon's `ServerTick` advances in `FixedPostUpdate`, so
  it lines up. Snapshots go out at a send rate that divides the tick
  (30 Hz to start).
- A client runs ahead of the server by its round trip plus a small buffer,
  so its input for tick N arrives before the server simulates tick N. Each
  input packet repeats the last few ticks against loss.
- The local character predicts with the same motor and input the server
  uses. When an authoritative state arrives for tick N, the client compares,
  and on a difference resets to it and replays its inputs from N, then blends
  the visible error away. Only the local character rolls back at first; the
  rest of the world is interpolated.
- Remote entities render about two snapshots in the past, interpolated.
- On a shot, the server rewinds hit volumes to the tick the shooter saw
  (their tick minus interpolation delay), casts against them through
  `steelgum-physics`, and caps the rewind window (decision 9).

### Scripted routes become bots

A route is already a timeline of input actions, holds, turns and game
commands at fixed ticks. A bot is a headless client that plays a route
into its input frames instead of reading devices. The server cannot tell a
bot from a player, so the load test exercises the real input, prediction
and replication paths. Route expectations keep working: each bot can check
its own declared state, and the server's report adds the network figures.

### Run modes

| Command | What runs |
| --- | --- |
| `GAME --server [--scene PATH] [--port N]` | Headless dedicated server. Rules-only asset loading, as playtests do: the server needs scene collision and rules, not textures or audio |
| `GAME --connect ADDRESS` | A windowed client |
| `GAME --load-test ROUTES --clients N [--transport memory\|udp]` | A server plus N route-driven bot clients, with a report |

MCP and editor reach the same operations. Naming the tools needs Jack's
approval because the noun `server` already means the MCP server
(decision 5).

## Prototype plan

### Step 1: two players moving and shooting in the training lane

Goal: two clients on a dedicated server in Groundsector's training lane.
Each moves with prediction, sees the other interpolated, and shoots targets
and each other with lag-compensated hits.

Prerequisite: the character motor and the training lane's shooting rules
are in Steelgum (the porting plan), so Groundsector adds only declarations.

1. Add `steelgum-net` with the protocol, timeline and quantisation, and
   deterministic tests with no sockets.
2. Add `steelgum_bevy::net`: replicon with the renet2 memory and UDP
   transports, replication rules from declared entity kinds, connect
   tokens with a development key.
3. Add `--server` and `--connect` to the runner.
4. Predict the local character with the motor; interpolate others.
5. Add hit-volume history and rewound hitscan through `steelgum-physics`.
6. Declare Groundsector's character and target state as networked. No new
   game code; `game_audit.py` must not grow.

Acceptance:

- Deterministic in-process tests: two clients over the memory transport
  with simulated 100 ms round trip and 5% loss. Positions converge; a shot
  at a moving target hits as the shooter saw it.
- Real run: a Linux server, one Linux and one Windows client, over UDP on
  a LAN, with `tc netem` adding 100 ms and 2% loss on Linux. Movement looks
  smooth in captures from both clients.
- Telemetry: round trip, mispredictions per minute, correction size, bytes
  per second each way.

### Step 2: 100-bot load test

Goal: measure server tick cost and bandwidth with 100 clients, before
terrain and vehicles depend on the design.

1. Author a flat test field of about 1 × 1 km through MCP, with cover and
   targets, and routes that walk, sprint, go prone and shoot.
2. Add `--load-test`. Bots are separate headless client processes over UDP
   loopback for realism; an in-process memory-transport mode with 10 bots
   runs in CI.
3. Turn on interest management: a grid of cells, relevance by distance with
   a longer range for vehicles and gunfire later.
4. Report as JSON:
   - server tick time p50, p95 and p99, split into simulation, physics,
     relevance and replication send;
   - bytes per second per client, each way and per channel; server total;
   - packets per second, mispredictions per bot per minute;
   - server CPU and memory.
5. Run 25, 50 and 100 bots, at send rates of 20, 30 and 60 Hz.

Draft budgets for a decision on the fallback: server tick p99 under 8 ms at
60 Hz with 100 bots; under 256 kbit/s down per client; under 30 Mbit/s
server upload.

Rough estimate, for orientation only: a quantised character is about 16
bytes. 50 visible characters at 30 Hz is about 24 KB/s, near 190 kbit/s per
client and 19 Mbit/s for the server. Unquantised transforms without interest
management at 60 Hz would be about ten times that.

## Decisions for Jack

Jack decided on 2026-12-05: decisions 1–5, 8 and 9 as recommended. Voice
uses the pure-Rust `opus-rs` behind `steelgum-net::voice`, not libopus. The
nouns `load_test` and `session` are approved for when their tools are built.
Decision 7 (precision): Jack approved the hybrid design in
[Precision estimate](precision-estimate.md) on 2026-12-05. It lands before
step 1, after the formats batch, the camera port and the character port, with
the physics benchmark run before it merges.


1. **Stack.** bevy_replicon with renet2, and Steelgum-owned netcode, as
   recommended. Alternative: lightyear. → I recommend **replicon with
   renet2**.
2. **Rates.** 60 Hz simulation, 30 Hz snapshots to start. → I recommend
   **60/30**, tuned by the load test.
3. **Auth.** Development connect tokens from a shared key for the
   prototype; a token service or Steam later. → I recommend **development
   tokens now, decide the account system after step 2**.
4. **Load-test bots.** Separate processes over UDP loopback, plus an
   in-process mode for CI. → I recommend **both**.
5. **MCP vocabulary.** The network modes need tool names. `server` already
   means the MCP server. Candidate: the noun `session` (a networked run) for
   `steelgum_run_session`, and `load_test` for `steelgum_run_load_test`. →
   I recommend **approving `load_test` now and `session` with step 1**.
6. **Opus.** libopus through `opus` (C, needs CMake on every developer
   machine, registered with the dependency owner) or pure-Rust `opus-rs`
   (young, LLM-generated). → I recommend **`opus` (libopus)**, with
   `opus-rs` reviewed again in six months.
7. **Precision.** f32 with a centred origin for maps up to 4 km; no
   big_space. → I recommend **f32 now**.
8. **Browser clients.** Out of scope. renet2 keeps WebTransport open. → I
   recommend **out of scope**.
9. **Rewind window.** How far back the server rewinds for hits. → I
   recommend **250 ms**, so players above that ping lead their shots.

## Sources

- lightyear: [repository and README](https://github.com/cBournhonesque/lightyear),
  [releases (0.27 replicon switch, 0.28 diff compression, 0.30 timeline switch)](https://github.com/cBournhonesque/lightyear/releases),
  [missing 0.31 notes, #1811](https://github.com/cBournhonesque/lightyear/issues/1811),
  [Bevy 0.20 upgrade, #1804](https://github.com/cBournhonesque/lightyear/pull/1804),
  [docs.rs](https://docs.rs/lightyear),
  [bandwidth management](https://github.com/cBournhonesque/lightyear/blob/main/book/src/concepts/advanced_replication/bandwidth_management.md),
  [Avian lag compensation](https://github.com/cBournhonesque/lightyear/tree/main/crates/integration/avian/src/lag_compensation),
  [crates.io](https://crates.io/crates/lightyear)
- bevy_replicon: [repository and README](https://github.com/simgine/bevy_replicon),
  [docs.rs](https://docs.rs/bevy_replicon/latest/bevy_replicon/),
  [crates.io](https://crates.io/crates/bevy_replicon),
  [bevy_replicon_renet](https://github.com/simgine/bevy_replicon_renet),
  [bevy_replicon_quinnet](https://github.com/Henauxg/bevy_replicon_quinnet)
- renet: [repository](https://github.com/lucaspoffo/renet),
  [crates.io](https://crates.io/crates/renet)
- renet2: [repository](https://github.com/UkoeHB/renet2),
  [crates.io](https://crates.io/crates/renet2)
- bevy_quinnet: [repository](https://github.com/Henauxg/bevy_quinnet)
- aeronet: [repository](https://github.com/aecsocket/aeronet)
- naia: [repository](https://github.com/naia-lib/naia),
  [crates.io](https://crates.io/crates/naia-bevy-server)
- quinn: [repository](https://github.com/quinn-rs/quinn);
  wtransport: [repository](https://github.com/BiagioFesta/wtransport)
- big_space: [repository](https://github.com/aevyrie/big_space),
  [crates.io](https://crates.io/crates/big_space)
- Voice: [opus](https://github.com/SpaceManiac/opus-rs),
  [opusic-sys](https://crates.io/crates/opusic-sys),
  [opus-rs (pure Rust)](https://github.com/restsend/opus-rs),
  [nnnoiseless](https://crates.io/crates/nnnoiseless),
  [cpal](https://crates.io/crates/cpal)
- Peer-to-peer, not chosen: [bevy_ggrs](https://github.com/gschup/bevy_ggrs),
  [matchbox](https://github.com/johanhelsing/matchbox)
- Background: [What kind of networking should X game use? (Bevy discussion)](https://github.com/bevyengine/bevy/discussions/8675),
  [Tribes networking model](https://www.gamedevs.org/uploads/tribes-networking-model.pdf)
