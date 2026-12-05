# Large-world precision: cost estimate

Draft for Jack's decision, 2026-12-05. Research only; no code changed.
Measured on `dev` at 1c250db, with the in-flight branches `port-character`
(8247dba), `port-camera` (d487abb) and `formats` (e0031f3).

## The proposal

Groundsector asked for precise worlds from the start (its `BACKLOG.md`,
2026-12-05):

1. 64-bit (`f64`) world positions in `crates/steelgum` and
   `crates/steelgum-physics`, by moving to `rapier3d-f64`.
2. Camera-relative rendering: subtract the camera position in `f64` and
   hand `f32` to Bevy.
3. Integer tick time, never float seconds.
4. Fixed-point positions on the wire (already in
   [Networking evaluation](networking-evaluation.md), "Large worlds and
   precision").
5. Acceptance test: a 12x scope at a 4 km map corner shows no jitter, and a
   1 km shot at the corner lands where the same shot at the origin lands.

## What f32 actually gives at 4 km

The networking evaluation measured the corner as a radius (±2.83 km).
Precision is per axis, so with a centred origin each coordinate stays within
±2 km.

| Coordinate size | f32 step (one ulp) | f64 step |
| --- | --- | --- |
| 1,024–2,048 m (centred 4 km map) | 0.12 mm | 2.3e-13 m |
| 2,048–4,096 m (origin at a map corner) | 0.24 mm | 4.5e-13 m |
| 4,096–8,192 m (a 10–16 km map) | 0.49 mm | 9.1e-13 m |

What that means for each part of the acceptance test (estimates, worked from
the step sizes above):

- **Scope jitter is a rendering problem, not a simulation one.** Bevy
  multiplies each vertex into world space in `f32` on the GPU, then applies
  the view. At 2 km, world-space vertices carry about 0.12 mm of rounding,
  and the view transform adds a few more ulps. Far targets through the scope
  barely move: 0.5 mm at 300 m is 1.7 µrad, about 0.02 px at 12x on a
  1440 px screen. The first-person weapon and hands are the problem: 0.5 mm
  at 0.3 m is 1.7 mrad, about 2 px at a 70° field of view. That jitter
  appears with `f32` or `f64` simulation alike. Only camera-relative
  rendering removes it.
- **The 1 km shot passes in f32 at about 1 cm, not at 1 mm.** A 900 m/s
  projectile takes about 67 ticks of 15 m. Each `p += v·dt` at 2 km rounds
  by up to 0.06 mm, so the worst case drifts about 4 mm and the typical case
  about 0.5 mm. In `f64` the drift is about 1e-11 m. Neither gives bitwise
  equality between corner and origin, so the test needs a stated tolerance.
  I suggest 1 mm, which `f64` passes with margin and `f32` does not
  guarantee.
- **Tolerances in the new character motor already sit below one f32 step.**
  `port-character:crates/steelgum/src/character/motor.rs:12` sets
  `CEILING_TOLERANCE: f32 = 0.0001` (0.1 mm). Beyond 1,024 m one `f32` step
  is 0.12 mm, so the tolerance can no longer be represented. `MOVING_SPEED`
  (motor.rs:15, 10 mm/s) is close to the speed noise of one step per tick
  (0.12 mm × 60 = 7 mm/s). These are real defects for a 4 km map in `f32`.
- **The wire is coarser than f32 anyway.** The planned quantisation is
  1/1024 m (about 1 mm). `f64` simulation does not change what goes on the
  wire. It makes the server and the predicting client agree before
  quantisation, so reconciliation compares like with like.

## 1. Size

### Where world positions live today

Counts from `grep` over `src/` (excluding `target/`):

| Crate | Lines | `f32` | `[f32; 3]` | `Vec3` | Change |
| --- | --- | --- | --- | --- | --- |
| `steelgum` | 35,471 | 299 | ~70 | ~120 | Positions to `f64`; offsets, sizes, rotations stay `f32` |
| `steelgum-physics` | 1,581 | 69 | 28 | — | Whole crate becomes `f64` (Rapier's `Real`) |
| `steelgum-bevy` (runner) | 7,830 | 65 | ~10 | 57 | Authoritative position component; camera-relative render |
| `steelgum-model` | 4,783 | 110 | — | 157 | None: asset-local meshes and skeletons. `fit.rs` already uses `DVec3` |
| `apps/steelgum-gpui` (editor, studio) | 47,757 | — | 59 | 235 | Viewport camera, gizmo, grid and scene authoring |
| `steelgum-update`, `steelgum-user-folders` | 1,359 | 0 | 0 | 0 | None |

`center` appears 284 times in the crates and 196 times in the editor. Most
of those are uses, not declarations.

### Types that change

| Type | Where | Change |
| --- | --- | --- |
| `SceneObject.center` | `crates/steelgum/src/lib.rs:81` | `[f64; 3]`. `size`, `rotation` stay `f32` |
| `Pose.center` (logic) | `crates/steelgum/src/logic/placement.rs:14` | `[f64; 3]` |
| `Subject.center` | `crates/steelgum/src/subject.rs:18` | `[f64; 3]`; `half_extents`, `facing` stay `f32` |
| Scene ops and edits | `scene_ops.rs:51,82`, `scene_ops/apply.rs:376–386` (`add`, `tidy`), `scene_edit.rs:63,488`, `scene_groups.rs`, `scene_rotation.rs` (11 sites, mostly rotation) | Centres to `f64`; `tidy` rounds `f64` |
| Interaction reach | `interaction/runtime.rs:177` | Centre `f64`, distance `f32` |
| Logic runtime | `logic/runtime.rs` (4 sites), movers | Position `f64`; distances stay `f32` |
| Audio emitters and listener | `audio.rs:64`, `steelgum-bevy/src/audio.rs` (4) | Positions to `f64` before the listener-relative `f32` |
| Telemetry, declaration builder | `telemetry.rs`, `declaration/builder.rs` | Published positions `f64` |
| Declared state | `StateKey<[f32; 3]>` such as `PLAYER_POSITION` (architecture.md:758) | `[f64; 3]`. JSON values are already `f64` |
| Playtest `near` | `playtest/scripted.rs:124` | None: it is a `serde_json::Value`, compared in `f64` |
| Physics queries | `steelgum-physics/src/lib.rs` (`RayHit.point`, `move_object`, rays: lines 47, 142, 206–277), `structures.rs:47,56` | `rapier3d-f64`; `Vector` becomes `DVec3`, `Rotation` becomes `DQuat` |
| Character motor (port-character) | `character/motor.rs:97` `feet`, `Intent.carry` (:62), `character/world.rs` `Body.feet`, `BodyMove`, `CharacterWorld::move_body`/`cast_body`/`cast_ray` | `feet` and carried motion `f64`; yaw, pitch, velocity stay `f32`. 46 added lines carry position types |
| Camera solve (port-camera) | `camera/solve.rs:17,21,27` `SubjectPose.origin`, `eye`, `CameraPose.position`; `ClearanceProbe::clear_fraction` | Positions `DVec3`; `Quat`, FOV, offsets stay `f32`. 86 added lines carry position types |
| Runner subject and placement | `steelgum-bevy/src/runner/logic.rs:200,311–313` reads and writes `Transform.translation` | Read a `WorldPosition` component instead; `Transform` becomes render-only |
| Step time | `logic/runtime.rs:184,401`, `interaction/runtime.rs:43,92,112`, motor `step(seconds: f32)`, camera `advance(seconds)` | Take a tick-length type from the fixed step; no accumulated float seconds |

Rotations, sizes, velocities, look angles, profile values, camera offsets
and every asset-local value stay `f32`.

### The scene file format

Stored values are decimal text, so **existing files keep their bytes**.
`stored_f32` (`json_text/stored_f32.rs:17–26`) writes the shortest decimal
of the `f32`. A file read into `f64` and written back gives the same text
for every authored value.

The format still changes in two places:

- **Schema snapshot.** schemars writes `"format": "float"` for `f32` and
  `"double"` for `f64`. On `formats`, the scene v7 schema has 28 `"float"`
  entries, `center` among them (line 558). Changing `center` changes the
  snapshot, so by the file-format rules it is scene version 8. The migration
  step is an identity transform with before and after fixtures.
- **Rounding of computed values.** `tidy` (`scene_ops/apply.rs:384`) rounds
  to 0.01 mm through `f64` and back to `f32`. In `f64` it must round to a
  stated stored precision, for example 1 µm, or a move writes
  `0.30000000000000004`. `stored_f32` gains a `stored_f64` sibling with the
  same rule, owned by `json_text`.

### Rough lines touched

| Area | Lines touched (estimate) |
| --- | --- |
| `steelgum` core types, scene ops and edits, logic, interaction, audio, declaration, plus tests | 500–800 |
| Scene v8: schema, identity migration, fixtures, `stored_f64` | 150–250 |
| `steelgum-physics` to `rapier3d-f64`, including the port-character additions | 300–450 |
| Character motor and camera solve (after those branches merge) | 150–250 |
| Runner: `WorldPosition` component, camera-relative render system, audio listener, logic subject | 300–500 |
| Editor and studio: viewport camera, gizmo, grid, authoring | 250–400 |
| Integer tick: a tick-length type through logic, interaction, motor, camera | 80–150 |
| Acceptance tests (headless ballistic, capture jitter route), hygiene check, docs, ownership row | 300–450 |
| Door game and Groundsector adapting to the new types (game code changes, not growth) | 100–200 |
| **Total** | **about 2,100–3,600 lines across 70–100 files** |

Groundsector has 18,896 lines of Rust, with 407 position-type sites and 63
`translation` uses. Most of that is port debt. It needs to compile after the
change, but only the sites that touch Steelgum types change.

### Builder-days

For pace: `port-character` added 5,662 lines across 46 files in one builder
session. A cross-cutting type change is slower per line, because every
caller and test is touched and the frame needs checking on a GPU.

| Work | Builder-days |
| --- | --- |
| Core types, scene v8, `stored_f64` | 1–1.5 |
| `rapier3d-f64` in physics and the motor | 0.5–1 |
| Runner camera-relative rendering and `WorldPosition` | 1–1.5 |
| Editor viewport and studio | 0.5–1 |
| Integer tick | 0.25–0.5 |
| Acceptance tests, hygiene, docs, game adaptation | 0.75–1.5 |
| **Total** | **4–7 builder-days, most likely 5** |

Done after the networking prototype, it costs about 1.5–3 more days: the
protocol quantiser's input type, the rewind history, the prediction
comparison and their tests would be redone, possibly with a protocol
version bump.

## 2. Runtime cost of rapier3d-f64

Steelgum uses Rapier standalone: `crates/steelgum-physics/Cargo.toml:10`,
`rapier3d = { version = "0.36", features = ["enhanced-determinism"] }`.
There is no `bevy_rapier`, so Bevy's `f32` integration is no obstacle.
`rapier3d-f64 = "0.36.1"` is on crates.io (`cargo search`). It is the same
version, and it is not yet in Cargo.lock.

Evidence:

- **SIMD lanes.** parry3d 0.31.1 `src/lib.rs:90–110` (local registry): `f32`
  uses `WideF32x4` (4 lanes, 128-bit). `f64` uses `WideF64x4` (4 lanes,
  256-bit): "f64 stays 4-lane regardless of `simd8`". On the baseline x86-64
  target (no AVX2), a 256-bit type "runs (correctly) as two 128-bit halves".
  So the batched solver issues about twice the arithmetic instructions in
  `f64`. With AVX2 enabled the difference is mostly memory bandwidth.
- **`simd-stable` no longer exists.** Rapier 0.35.0-beta.0 removed
  `simd-stable`, `simd-nightly` and `simd-is-enabled`. SIMD is always on
  through `wide`. The opt-in `simd8` (8 lanes, AVX2) is "f32 only", so
  `f64` gives up that future speed-up.
- **Parallel.** `parallel` works for both. Since 0.35 it combines with
  `enhanced-determinism`, with bitwise-equal results and "no measurable
  performance" cost (CHANGELOG). Reproducibility across machines requires
  every peer to use the same `f32` or `f64` build. That holds if the server
  and clients ship the same binary build.
- **Memory.** Every float in colliders, bodies, the broad phase and contact
  manifolds doubles: roughly 1.6–2× the physics memory (estimate). Scene
  objects grow by 12 bytes each, which is negligible.
- **Published benchmarks.** I found no measured f32-against-f64 benchmark
  for Rapier: not in the docs, the changelog, the issues or the Dimforge
  blog. The general CPU literature puts scalar `f64` at 0–30% slower and
  SIMD `f64` at up to 2× slower per lane-width.

Estimate (before measuring): a Rapier step costs **1.3–2× as much in `f64`**.
The upper end applies to solver-heavy scenes such as many stacked structure
pieces. Steelgum mostly runs queries: rays, shape casts for the motor, and a
few structure pieces. For 100 characters with a handful of casts each per
tick, that is tens of microseconds against a 16.7 ms tick. The cost matters
only for large destructible structures.

### Measured (2026-12-05)

`crates/steelgum-physics/tests/rapier_precision_benchmark.rs` builds one
scene in `rapier3d` 0.36.1 and `rapier3d-f64` 0.36.1, both with
`enhanced-determinism`: a ground slab and 399 static boxes, 100
kinematic capsule characters and 200 dynamic crates in 20 piles. Each tick,
every character runs Rapier's character controller with Steelgum's motor
settings, a 0.5 m downward capsule cast and a 300 m hitscan ray, then the
world steps. It measures 600 ticks after a 60-tick warm-up, five rounds per
build, alternating, and pools the samples (3,000 ticks per build). Run it
with:

```sh
cargo test --release -p steelgum-physics --test rapier_precision_benchmark \
    -- --ignored --nocapture
```

Machine: AMD Ryzen 7 7800X3D (8 cores, 16 threads), Linux, Rust 1.99.1,
release profile, default target (no `-C target-cpu`). **The machine was
heavily loaded** (load average about 85 from other builds), so the means and
p95 values are noisy; the medians are the best guide. Two runs:

| Run | Build | Step mean | Step median | Step p95 | Queries mean | Queries median | Queries p95 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | f32 | 159 µs | 88 µs | 151 µs | 2,412 µs | 1,213 µs | 8,933 µs |
| 1 | f64 | 202 µs | 91 µs | 206 µs | 3,332 µs | 1,513 µs | 12,652 µs |
| 2 | f32 | 276 µs | 92 µs | 164 µs | 3,035 µs | 1,271 µs | 11,268 µs |
| 2 | f64 | 275 µs | 101 µs | 209 µs | 3,766 µs | 1,548 µs | 13,476 µs |

| Ratio f64 / f32 | Mean | Median | p95 |
| --- | --- | --- | --- |
| Step, run 1 | 1.27x | 1.04x | 1.36x |
| Step, run 2 | 1.00x | 1.10x | 1.28x |
| Queries, run 1 | 1.38x | 1.25x | 1.42x |
| Queries, run 2 | 1.24x | 1.22x | 1.20x |

Reading:

- **Queries cost about 1.2–1.25x in `f64`** (median), at about 1.2–1.5 ms
  per tick for 100 characters on a loaded machine. That is the cost that
  matters for Steelgum, and it is below the 1.3–2x estimate above.
- **The step costs about 1.05–1.1x** (median), but the step is small here
  (about 0.1 ms), because most crates settle and sleep. Solver-heavy scenes
  were not measured; the 1.3–2x estimate still stands for them.
- Either build fits easily in a 16.7 ms tick. Rerun on an idle machine
  before quoting absolute times.

GPU cost is zero: the renderer still receives `f32`, relative to the camera.

## 3. Ordering

**Land it before networking step 1, and after `formats`, `port-character`
and `port-camera` merge.** Reasons:

- **Protocol.** Fixed-point wire positions do not depend on the float width.
  The quantiser in `steelgum-net::protocol` is the only boundary, but its
  input type and its round-trip tests would be written twice.
- **Rewind history (networking step 5).** It stores hit-volume poses per
  tick in `steelgum-physics`. Built in `f32`, it is redone in `f64` together
  with its tolerance tests.
- **Motor state.** `port-character` documents a serialisable snapshot state
  and `Intent` for prediction (architecture.md, "Networking readiness").
  `feet` and `carry` are positions. Changing them after prediction exists
  means re-tuning the mismatch threshold and re-recording prediction tests.
- **Scene logic poses** (`Pose`, `Subject`) feed triggers and doors that
  replicate as declared state. Their declared types become the replication
  contract, which networking freezes.
- **Merge after the in-flight branches.** Landing first would force rebases
  of about 130 position-typed added lines on `port-character` and
  `port-camera`. `formats` sets the scene version history this change bumps
  to v8.

## 4. Alternatives

| Option | Pros | Cons against "solve it from the start" |
| --- | --- | --- |
| **A. f32 + floating origin (big_space)** | GPU-native; no physics cost; scales to planets | big_space for Bevy 0.20 is `0.14.0-rc.0` with one commit since June. Grid cells must be replicated with every transform. A dedicated server has one physics world for 100 players spread over the map, so it cannot recentre per player. The server still needs global coordinates. Rapier must be shifted on each recentre. It is a retrofit mechanism, and the server problem stays unsolved |
| **B. f64 positions only; f32 offsets, sizes, rotations, velocities** (the hybrid) | Half the memory of all-`f64`. Profiles, camera, look and assets stay as they are. Changes are limited to about 15 declared types | Rapier is all-or-nothing: `rapier3d-f64` makes velocities and inertia `f64` inside physics. So the hybrid applies to `steelgum` and the runner, not to physics. Conversions need one owner |
| **C. f32 simulation + camera-relative rendering only** | About 1.5–2 builder-days. Fixes the visible scope and viewmodel jitter, which is the user-facing symptom | The 1 km shot passes at about 1 cm, not 1 mm. Motor tolerances (`CEILING_TOLERANCE`) stay below one step beyond 1 km. Caps maps at about 8–10 km. A later move to `f64` is the retrofit Jack wants to avoid |
| **D. The proposal as written (all f64 in sim and physics)** | Simplest rule: "every world position is `f64`" | Needlessly widens local values (offsets, velocities, sizes). That doubles memory with no precision benefit |

## 5. Recommendation

Adopt the proposal in its hybrid form (B with D's physics). Land it as one
change set after `formats`, `port-character` and `port-camera` merge, and
before networking step 1:

1. One owned world-position type in `steelgum` (for example
   `WorldPoint(DVec3)`), with a row in the [Ownership register](ownership.md).
   Only world positions use it; every local quantity stays `f32`.
2. `steelgum-physics` on `rapier3d-f64`, keeping `enhanced-determinism`.
3. A `WorldPosition` component as the runner's source of truth, with
   `Transform` written each frame as `position − camera`, in the runner and
   in the editor viewport.
4. A tick-length type from the fixed step everywhere `seconds: f32` is
   passed today. Elapsed time is the tick count; `u64` for the run.
5. Scene v8: an identity migration, the `"double"` schema snapshot, and a
   `stored_f64` with stated 1 µm rounding.
6. The acceptance test, with two parts. A headless `steelgum-physics` test:
   a 1 km shot at (±2,000, y, ±2,000) lands within 1 mm of the same shot at
   the origin, relative to its start. A capture playtest through
   `steelgum_play`: a 12x scope and viewmodel at the corner show no pixel
   change across 60 still ticks.
7. A hygiene check that rejects `f32` world-position fields (`center`,
   `position`, `feet`, `origin`) in `steelgum`, `steelgum-physics` and the
   runner.
8. An update to decision 7 in [Networking evaluation](networking-evaluation.md).

Cost: **4–7 builder-days, most likely 5**, against 1.5–3 extra days and a
redesign of the rewind history and prediction if it lands after networking.
Runtime cost: measured at about 1.2–1.25× for character queries and
1.05–1.1× for a mostly settled step (median, "Measured" in section 2), which
is small for Steelgum's query-heavy load. Solver-heavy structures were not
measured and may reach the 1.3–2× estimate.

### Sources

- [Rapier CHANGELOG](https://github.com/dimforge/rapier/blob/master/CHANGELOG.md):
  the glam migration in 0.32, SIMD features removed in 0.35, `simd8` f32
  only, `parallel` with `enhanced-determinism`.
- [parry3d math module](https://docs.rs/parry3d/latest/src/parry3d/math/mod.rs.html)
  and the local `parry3d-0.31.1/src/lib.rs:90–110`: `Real`, `Vector = DVec3`
  under `f64`, `WideF64x4`.
- [Rapier README](https://raw.githubusercontent.com/dimforge/rapier/master/README.md):
  the f32 and f64 crates.
- [Rapier issue #77](https://www.github.com/dimforge/rapier/issues/77) and
  [parry issue #166](https://github-redirect.dependabot.com/dimforge/parry/issues/166):
  far-from-origin and large-hull precision reports.
- [Rust: f64 vs f32](https://hugotunius.se/2017/12/04/rust-f64-vs-f32.html):
  general CPU difference, not Rapier-specific.
