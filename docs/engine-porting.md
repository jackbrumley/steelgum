# Engine porting plan

Steelgum's goal is that an agent builds a complete game through MCP tools
and authored data, without writing game code. A human oversees the work in
the editor. When a game implements a generic system in its own code, that
system belongs in Steelgum: as an engine module, a versioned data asset, an
MCP tool and editor UI. A game keeps only a thin plugin and the rules no
other game shares, and those rules move into data as the mission and
scenario systems arrive.

Every ported system must be genre-neutral. Genre-specific behaviour, such as
firearm fire modes and recoil, goes in an optional kit crate built on the
neutral modules, never in the core.

## Groundsector audit (2026-12-04)

Groundsector has about 18,700 lines of Rust including tests. About 85% is
generic engine work. The queue below lists the smallest high-value ports
first. Line counts include tests.

| Order | System | Groundsector source | Engine home | Replacing data |
|---|---|---|---|---|
| 1 | Runner kit: CLI, capture, playtest, replay, telemetry (~2,400) | `main.rs`, `capture.rs`, `capture/shots.rs`, `playtest.rs`, `training/replay.rs`, `scene_telemetry.rs` | `steelgum_bevy::runner`, so a game's `main` becomes `Runner::new(manifest).plugin(GamePlugin).run()` | One game declaration: shot fields, state schema, clip parameters |
| 2 | Interaction prompts and use points (~220) | `training/station.rs`, `training_view/boarding_ring.rs`, part of `armory.rs`, the prompt in `hud.rs` | `steelgum::interaction` | An `interactable` object property: action, prompt, radius, facing |
| 3 | Triggers, doors and movers (~150) | `logic.rs`, door colliders in `campaign.rs` | `steelgum::logic` runtime with movers that update colliders | Mover properties: axis, distance, speed |
| 4 | Sun and time of day (~130) | `environment.rs`, `surfaces.rs` | Scene lighting; material decoding fully in the engine | A scene environment block |
| 5 | Audio cue banks (~300) | `weapon_audio.rs`, `field_audio.rs`, `ordnance/files.rs` | `steelgum::audio` sound banks, checked by validation | A sound bank asset: event ID to clips, volume, spatial, length |
| 6 | Screens, menus, HUD and input runtime (~2,200) | `menu*.rs`, `rebind.rs`, `input_actions.rs`, `hud.rs`, `loadout_hud.rs` | `steelgum_bevy::ui`: authored screens, rebind screen, settings, HUD widgets | Screens and HUD widgets bound to declared state keys |
| 7 | Camera rigs (~1,000) | `shoulder_camera.rs`, `scene_presentation.rs`, `scope.rs`, `own_body.rs` | `steelgum::camera`: first person, shoulder, orbit, zoom, render-to-texture lens | Camera profile assets |
| 8 | Character controller and traversal (~1,000) | `movement.rs`, `movement/traversal.rs`, `movement/rubble.rs` | `steelgum::character` on `steelgum_physics::move_character` | A character profile: stance shapes, speeds, jump, reach, stamina, look limits |
| 9 | Destructible structures (~800) | `campaign/bracing.rs`, `campaign/debris.rs`, `training/blast.rs`, `structure_view.rs` | `steelgum-physics` destruction and engine rendering of moved pieces | Destructible properties, blast profiles, break effects per material |
| 10 | Projectiles, penetration and effects (~1,400) | `training/flight.rs`, `cover.rs`, `range.rs`, `explosive.rs`, `explosion_view.rs`, `smoke.rs` | `steelgum::projectile` and `steelgum::fx` | Projectile profiles, `resistance` per surface material, effect assets |
| 11 | Procedural animation: locomotion, rig solve, hold (~3,500) | `movement/gait.rs`, `training/infantry*`, `body_rig*.rs`, `hold*.rs`, preview tooling | `steelgum::animation::{locomotion, ik, retarget, hold}` | Locomotion profiles, rig maps, hold frames on items, posture presets |
| 12 | Items, inventory and equipment (~3,000) | `ordnance*`, `training/loadout.rs`, `arsenal*.rs`, `weapon_models.rs` | `steelgum::items`, plus an optional `steelgum-kit-firearms` | The catalogue as a registered document with an engine schema |
| 13 | Vehicles (~530) | `field.rs`, `field_view.rs` | `steelgum::vehicle` | A vehicle profile |
| 14 | Actors, targets and spawners (~400) | `training/pressure.rs`, hit zones in `training.rs` | `steelgum::actors`, growing into NPC behaviour | Spawner and hit-region assets |

Items 1 to 6 need no new engine research. Items 11 and 12 are the largest
and depend on `steelgum::animation`.

The game-only rules (about 1,500 lines: training drills, cue sequences,
scoring, spawner profiles) become scenario and mission data once Steelgum
owns objectives, triggers and timed sequences. Tuning constants in the game,
such as eye heights, speeds, gravity, reload ticks and fields of view, move
into the profile assets above as each system ports.

## How a port lands

1. The engine module, data schema, validation, MCP tool coverage and editor
   UI land in Steelgum with deterministic tests and documentation.
2. The game switches to the engine module and deletes its own code, keeping
   its playtests passing and its captures unchanged.

## MCP coverage roadmap

These are the capabilities an agent still lacks, ranked by how often each one
forces it into game code. The weights come from the subjects of
Groundsector's 112 commits: body, pose and animation 31; weapons and items 30;
menus, HUD and input 15; capture and playtest 12; scenes and materials 11;
destruction 8; audio 3.

1. Animation as data: engine animation, locomotion, rig and hold assets, an
   animation state graph (idle, walk, run, aim layer, one-shot actions), clip
   import from GLB and an animation viewer.
2. Items and equipment as engine data: a registered catalogue with a schema,
   item components, timed item actions and the optional firearms kit.
3. A runtime for authored screens, and HUD widgets bound to declared state.
4. Missions, objectives, timers, sequences, scoring and win or fail states as
   data, plus live game-master tools to test them.
5. A character controller profile that reloads live into a running game.
6. Actors and AI: spawners, behaviours as data, navmesh and perception, shown
   in the editor.
7. Asset import (GLB, audio, CC0 materials), model placement as scene
   objects, and prefabs or instancing.
8. Projectile profiles, material resistance and effect presets.
9. Destruction in engine physics, with data profiles.
10. Playtest assertions on declared state, and comparison with an earlier
    run.
11. Audio banks.
12. Terrain, scatter and lights as scene objects.
13. Vehicles.

Three foundations serve every item above, so they come first:

- **Registered data documents with schemas.** Every asset above is edited
  through `steelgum_edit_document`, with validation and `dry_run`.
- **One game declaration** from the runner's `describe`. It lists shot
  fields, the state schema, clip parameters and any game-specific tools, each
  with a typed schema. Game tools are a fallback; shared tools such as a game
  master or a map designer are engine features.
- **Live reload of data into a running game**, so an agent and the person
  watching see each change at once.
