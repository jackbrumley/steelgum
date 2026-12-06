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
| 12 | Items, inventory and equipment (~3,000) | `ordnance*`, `training/loadout.rs`, `arsenal*.rs`, `weapon_models.rs` | `steelgum::items`, plus an optional `steelgum-kit-firearms` | The catalogue as a registered document with an engine schema. Until then it becomes the game kind `groundsector.arsenal-catalogue` (see data-formats.md, Game kinds) |
| 13 | Vehicles (~530) | `field.rs`, `field_view.rs` | `steelgum::vehicle` | A vehicle profile |
| 14 | Actors, targets and spawners (~400) | `training/pressure.rs`, hit zones in `training.rs` | `steelgum::actors`, growing into NPC behaviour | Spawner and hit-region assets |
| 15 | Asset pipeline and import (~1,500) | `tools/*.py`: Blender and DCC generation, retargeting, model conversion, icon renders, sound synthesis | `steelgum::assets` import pipeline and a DCC runner that MCP drives | Import settings, generation recipes, render presets and synthesis patches as registered documents |
| 16 | Foundations (~100) | `properties.rs`, `tests/scene_authoring.rs` | Registered schemas and typed properties in the `steelgum` scene API; engine tests in Steelgum | Document schemas and typed object properties from the game declaration |
| 17 | Procedural primitives (~60) | `art_mesh.rs` | `steelgum::scene` primitive objects with generated meshes | Primitive properties: shape, size, bevel radius, segments |

Item 11 is partly built in Steelgum: locomotion (gaits per stance,
postures per motion phase and the blend between them), limb IK and foot
fitting on uneven ground, and retargeting through rig maps, holds (hold
frames on items and hold styles) with hand, forearm and finger drivers. The
runner plugin comes next (see
[Switching Groundsector to procedural animation](#switching-groundsector-to-procedural-animation)).

Item 11 also rebuilds the skeletons of Groundsector's flat body and
clothing GLBs, whose 53 joints are all roots, from the hierarchical
`base-male.glb` with `steelgum_rebuild_skeleton`. It happens in the same change that hands body posing
to `steelgum::animation` and deletes the game's world-space rig solve,
because that solve only works on flat rigs. Converting earlier would break
the running game. The tool's dry run already matches all 53 joints with a
bind-pose error under 1 µm.

Item 1 is built in Steelgum: `steelgum_bevy::runner` and the game
declaration, proven by the door game (see
[Moving a game onto the Runner](#moving-a-game-onto-the-runner)). Groundsector
switches next. Items 2 and 3 are built in Steelgum too, and the door game
uses both (see [Switching to interactions and scene logic](#switching-to-interactions-and-scene-logic)).
Items 1 to 6 need no new engine research. Items 11 and 12 are the largest
and depend on `steelgum::animation`. Items 15 to 17 came out of the first
code audit: they cover the content scripts, the scene API foundations and
generated meshes that no earlier item owned.

Items 4 and 5 are built in Steelgum; Groundsector switches next (see
[Switching Groundsector to items 4 and 5](#switching-groundsector-to-items-4-and-5)).
Item 4 is the scene `environment` block (sun from a time of day, latitude,
date and heading, or a fixed direction; ambient light; a flat or gradient
sky; linear fog) and point and spot lights on scene objects, in scene
version 6. `steelgum::environment::resolve` decides a scene's lighting for
the runner and the editor viewport alike, and the runner owns
`--time-of-day`. Surface material decoding was already engine-owned: the
runner loads and checks `materials.json` (`runner/surfaces.rs`), and
Groundsector's `src/surfaces.rs` is no longer compiled. Item 5 is the
`steelgum.sound-bank` document kind (`steelgum::audio`), validated for
missing files, format, readable length and `max_seconds`, and the
`steelgum_bevy::audio` runtime that plays a game's `PlaySound` events,
silent in captures, headless runs and playtests and reloaded live. See
[Scene environment and lights](architecture.md#scene-environment-and-lights)
and [Sound banks](architecture.md#sound-banks).

Item 7 is built in Steelgum; Groundsector switches next (see
[Switching Groundsector to item 7](#switching-groundsector-to-item-7)).
It is the `steelgum.camera-profile` document kind and `steelgum::camera`:
first-person rigs at the subject's eye or a joint with hidden regions and
hidden joints, shoulder rigs with a sphere-cast pull-in, scored fallback
spots round the eye, an aim offset and convergence on the aim, orbit rigs round the subject or a point, default,
aim and zoom fields of view with blend times, and render-to-texture lenses.
`steelgum_bevy::runner::CameraPlugin` drives the camera from the profile,
takes `CameraRequest` messages, publishes `camera.rig` and
`camera.fov_mode`, keeps hidden parts off the rigs that hide them and
draws lenses, and gives the rig and lens cameras the displayed scene's
`far_clip`. A capture shot's `rig` names the rig to show. The door game's
camera is now a profile with an overview, a first-person view and a
shoulder view with fallback spots; its scene
`scenes/camera-walls.json` puts the player against a
wall and in corners to show them, with shots such as
`{"name": "corner", "position": [1.45, 4.3], "rig": "shoulder"}`. See
[Camera rigs](architecture.md#camera-rigs).

Item 7 reads the subject's eye height from `CameraSubject { eye_height }`,
not from the controller's types. On an entity that is also a `Character`,
the character runner sets it each tick to the stance's eye above the body
centre the `Transform` sits at (`CharacterMotor::eye(profile)` minus the
transform's height), so it follows crouching and lying down. It also sets `look` to `SubjectLook::Degrees` of the motor's yaw and
pitch, and keeps the game's `joints`. A suspended character's camera
subject is left as it is, since the game places a seated entity.

Item 8 is built in Steelgum; Groundsector switches next (see
[Switching Groundsector to the character controller](#switching-groundsector-to-the-character-controller)).
It is the `steelgum.character-profile` document kind and the deterministic
`CharacterMotor` in `steelgum::character`, the filtered body queries in
`steelgum-physics` that the motor moves through (debris included), and the
runner kit's `character` feature, which drives the entity a game marks with
`Character { profile }`. The door game's player walks this way. See
[Character controller](architecture.md#character-controller).

Item 15 has its first pieces. `steelgum_model::rebuild_skeleton`, through
`steelgum_rebuild_skeleton` and `steelgum --rebuild-skeleton`, rebuilds a flat skinned
GLB's joint hierarchy from a reference skeleton and keeps its bind pose, so
local-space clips drive Groundsector's rig and garment exports without a
script. The recipe runner is the DCC runner: a `steelgum.recipe` document
names one engine-owned step (`blockout`, `uv_unwrap`, `bake`, `decimate`,
`lods`, `procedural_texture`, `decal`, `render_preview`), and
`crates/steelgum-blender` runs it in headless Blender 4.2 or newer with the
step scripts shipped inside Steelgum, checks every output and publishes it
as a new project file. `steelgum_run_recipe`, `steelgum --run-recipe` and
the editor's `recipe.run` run it (see [Recipes](data-formats.md#recipes) and
[Recipes](agent-interface.md#recipes)).

Asset import is built. `steelgum::assets::import::import_asset`, through
`steelgum_import_asset`, `steelgum --import-asset`, the `assets.import`
editor command and the Assets panel's import form, copies a GLB or glTF
model with the buffers and images it names, a PBR texture set or a WAV
sound into the assets folder. It refuses broken input before writing,
checks the copy loads, and reports bounds, joints, materials with their
texture maps, UV sets, texture sizes or the sound's format. It records the
source, author, SPDX licence, an optional purchase note and the import
date as provenance in each file's `.uid` sidecar (see
[Data formats](data-formats.md#asset-import-and-provenance)). `steelgum_list_capabilities`
lists what each tool, editor command and command line does. Import settings
as documents, CC0 material import by asset ID, model conversion, rigging
and retargeting, body generation and sound synthesis remain.

Groundsector's `tools/*.py` against the recipe steps:

| Script | Replaced by | Still needed |
| --- | --- | --- |
| `render_icons.py` | `render_preview` with `style: silhouette`, `view: right` and a transparent background, one recipe per icon | The stand-in launcher and grenade shapes become `blockout` recipes first |
| `convert_weapon_pack.py` | Partly: the gunmetal finish is a `procedural_texture` `metal` recipe, and previews are `render_preview` | A `convert` step that opens `.blend` files, merges, scales to a length, orients and assigns a material (Tool requests) |
| `make_clothing.py` | Partly: garment texturing is `uv_unwrap` then `procedural_texture` (`fabric`, `camo`) with `wear`, and simple gear is `blockout` | Shells cut from the body by region, rigged to the body's skin (a body-fitted garment step) |
| `make_base_body.py` | No | A body generation step (MPFB) |
| `rig_base_body.py` | By `steelgum_rebuild_skeleton` for the hierarchy | Facing and root-node export as an import setting |
| `retarget_base_body.py` | No | Retargeting onto another rig (animation port, item 11) |
| `render_poses.py` | By `steelgum_animation_strip` | Nothing |
| `dress_preview.py` | By `steelgum_render` with looks | Nothing |
| `bake_body_previews.py` | No; it runs the game's own export, not Blender | Goes with the game's body rig (item 11) |
| `make_timber_crack.py` | No; it synthesises a WAV | A sound synthesis recipe step |

Groundsector can now replace `render_icons.py` with recipes and delete it;
the others shrink as the listed steps land.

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

## Moving a game onto the Runner

The runner kit replaces a game's `main`, capture mode, playtest replay,
fixed-tick input scripts, telemetry and surface material loading. The door
game in `apps/door-game-bevy` is the worked example. To switch a game:

1. Depend on `steelgum-bevy` with the `runner` feature. It brings the
   scene rendering, input actions, offscreen capture and live reload
   features, and Bevy's window backends.
2. Replace `main` with the runner and nothing else:

   ```rust
   fn main() -> AppExit {
       steelgum_bevy::runner::Runner::new(env!("CARGO_MANIFEST_DIR"))
           .plugin(GamePlugin)
           .run()
   }
   ```

3. Implement `GamePlugin::setup`: `fixed_step` (the game's simulation
   step), `title`, `window_size`, `version` when the binary prints one,
   `input_context` when the first context is not the starting one, and
   `default_input` and `default_camera` only for a bundled game played in
   projects without an `input` section or a camera profile. Declare the capture vocabulary through `declare()`:
   `shot_field` for each field the old `--capture-interface` listed, built
   with `PropertyDefinition::choice`, `number` or `flag`, `orbit_target` and
   `motion`. Declare each state value the game's playtests, HUD and agents
   need as a `StateKey<T>` constant and `state(KEY)`.
4. Implement `GamePlugin::build`: load `session.scene()`, insert the
   game's resources, add its plugins and systems, insert a
   `DisplayedScene` with the same draw rule the scene spawner uses, and
   call `app.publish_state(system)` and `app.stage_shots(system)`. The
   staging system reads `ShotStage`: while `placing()`, put the player at
   `shot.position` facing `view_degrees()`; on `starting()`, apply one-off
   fields such as equipping an item; read the game's fields with
   `shot.field("view")`. Move rules a declaration cannot state, such as an
   attachment fitting its item, into `check_shot`.
5. Read run state from Steelgum instead of game globals: `Res<Session>`
   (`scripted()` replaces a "capture active" flag; `mode()`), `RunOptions`
   for game options, `InputActions` from the runner's input plugin, and
   `SurfaceMaterials`, which the runner loads and checks. Report scene
   events and transitions through `ResMut<GameEvents>`; the runner stamps
   ticks, sends telemetry and fills playtest reports. Scalar state values
   reach the HUD under their state keys.
6. Turn each game-specific playtest route into a scripted route: movement
   and actions become `actions` held for `ticks`, `expected_*` fields become
   `expect` entries on declared state or scene events, and
   `expected_transitions` keeps its form. Run each with `GAME --playtest`.
   Groundsector's training routes map this way:
   - `forward` and `strafe` between -1 and 1 become `analog` holds on the
     movement actions, or `actions` at full strength: `"forward": -0.6`
     is `"analog": {"move-back": 0.6}`. The game reads movement with
     `InputActions::axis`, so analog holds reach it unchanged.
   - `turn_degrees` becomes `turn_degrees: [yaw, pitch]`. The runner
     spreads it evenly over the step's ticks, where the old replay turned
     at the first tick, so a one-tick step turns the same and a longer step
     turns gradually. The game adds `InputActions::look_degrees()` to its
     view each frame, next to its mouse look.
   - `equip` becomes a declared command, `CommandKey<LoadoutSpec>`, issued
     as `"commands": [{"command": "equip", "arguments": {...}}]`. The game
     handles `GameCommand` with `command.read(EQUIP)` through the same
     rule its arsenal uses. Arguments are checked against the
     `LoadoutSpec` schema before the route plays.
   - `action`, `interact`, `aim`, `sprint` and `jump` become `actions` on
     the game's input actions. A one-tick `action` is a one-tick step.
     Toggle aim is the engine's `toggle` binding mode: a route sets it with
     `input-set-mode` and presses `aim` for one step to latch it, and a
     player chooses it in the bindings file.
   - `expected_*` and `minimum_*` fields need the values declared as state
     (shots, hits, loaded rounds, loose pieces, rover travel and so on)
     and become `expect` entries.
7. Turn the game's capture commands into `GameSetup::command` and its run
   options into `GameSetup::option`, only for work no engine tool covers
   yet, and note the porting item that removes each.
8. Delete the game's CLI parsing, capture, shot list, playtest replay,
   telemetry and surface loading code, update its ledger with
   `python3 scripts/game_audit.py GAME_PATH --update-baseline`, and check
   that its playtests pass and its `steelgum_play` captures are unchanged.

What the runner does not do yet: feed mouse motion into the input look
turn, check a scripted route's actions and commands when it is edited
rather than played, and run declared game tools. With the `audio` feature
the runner plays sound banks and silences captures, headless runs and
playtests itself, so a game no longer sets its own volume.

### Groundsector's next switch: playtest modes, bindings and the cursor

The runner now covers four gaps Groundsector logged on 2026-12-05 (see
[Architecture](architecture.md#rules-only-and-full-playtests)). In one
change set, Groundsector:

1. **Playtests.** Passes the new third argument in `src/game_tests.rs`:
   `Runner::playtest(&route, None, false)`. Its seven routes now run
   rules-only, so no GLB, texture or WAV loads. Replace the `RunMode::Play
   | RunMode::Capture` test around the arsenal catalogue's `check_files`
   with `session.loads_assets()`. A route whose rules need loaded asset
   data sets `"mode": "full"`; none of the seven does today. Debug a route
   with `GAME --playtest ROUTE --trace-state` instead of a temporary print.
2. **Player bindings.** Calls `.player_bindings("groundsector")` in
   `GamePlugin::setup`; the file stays `~/.config/groundsector/input.json`
   (`%USERPROFILE%\.config\groundsector\input.json` on Windows), so players
   keep their keys. Delete the `player_keys` branch of
   `input_actions::configure` (and its parameter) and `player_bindings_path`.
   `src/rebind.rs` reads the path from `Res<PlayerBindingsFile>` and saves
   with `PlayerBindings::save` as now. A broken file now stops the game
   with an error naming it instead of being ignored with a log line.
3. **Cursor.** In `src/game.rs`, delete `set_cursor_capture`, the
   `ButtonInput<MouseButton>` and `CursorOptions` reads in `player_input`,
   `walk` and `training_view.rs` (`advance`, `is_playing`), and the
   `menu.scripted` stand-ins. Gate play input on
   `Res<CursorCapture>::playing()`. When the pause menu, a custom menu, the
   arsenal or the controls screen opens or closes, call
   `set_screen_open(open)`; on the pause key with no pause menu, call
   `release()`. Feed `PointerClick { position }` messages to
   `menu.custom_input` and `menu.hovered_action` (which take a position
   instead of the window's `clicked` flag). Keep the window title text in
   the game, chosen from `CursorCapture::state()`. The
   `game_tests.rs` checks of `CursorGrabMode::Locked` read
   `CursorCapture::state()` instead and drive focus through the window.
   Tests that build a bare `App` add `steelgum_bevy::runner::CursorPlugin {
   play: true }` to get the real grab and `PointerClick` path.
   The first focused frame grabs the cursor and reads that frame's mouse
   motion as look input, so a test that feeds motion compares the view after
   the grab, not zero.
4. Update the ledger with `python3 scripts/game_audit.py GAME_PATH
   --update-baseline`; the game should shrink.

Still in the game afterwards: drawing its menus and hit-testing their
buttons (porting item 6 brings authored screens), the rebind screen itself
(item 6) and its menu sound and title text.

## Switching to interactions and scene logic

Items 2 and 3 are built: `steelgum::interaction`, `steelgum::logic` and
`steelgum::subject` in the core, `SceneColliders::follow` in
`steelgum-physics`, and in the runner kit `SceneLogic`, `Subject`,
`Interacted` and the `interaction_prompt` HUD widget. See
[Scene logic](architecture.md#scene-logic-triggers-and-movers) and
[Interactions](architecture.md#interactions). The door game's plate, door
and lever are data, with two routes, `playtests/door-room.json` and
`playtests/door-lever.json`, asserting on `logic.movers`, `logic.triggers`,
`interaction.available` and the `mover-opened`, `mover-closed` and
`interacted` events.

Groundsector switches after it moves onto the runner (item 1), in one change
set:

1. **Scenes.** In each scene with an `open_door_on_enter` trigger (the
   ground scene's `door-trigger` and `demo-door`), give the door a `mover`
   (`"kind": "door"`, `"axis": "y"`, `"distance"` the old `lift`, a `speed`,
   no `wait` so it stays open as before) and change the trigger to
   `{"kind": "activate", "target": DOOR, "on": "enter"}`, through
   `steelgum_edit_scene`. The scene becomes version 6. Then remove the
   `open_door_on_enter` behavior from the engine, its editor mode and its
   lifted-door path in `steelgum::logic`, once no shipped scene uses it.
2. **Doors.** Delete `src/logic.rs` (`DoorRuntime`, `GOAL_ID` moves to the
   game's goal rule or becomes an `activate`-style goal later). The player
   walks through a door where `SceneLogic::position` has it: pass the
   logic's positions to `Player::step_among` instead of `DoorRuntime::lift`.
3. **Door colliders.** In `src/campaign.rs`, delete `static_doors` (scene
   validation now refuses a mover on a structure piece) and `lift_doors`;
   call `shot_colliders.follow(scene_logic.logic())` after each tick
   instead. Delete the `DoorRuntime` field, its reset on room transitions
   (the runner reloads logic per scene; a room change inserts
   `SceneLogic::new` for the new room), and the trigger `report` callback:
   the runner reports `trigger-activated` and `mover-opened` itself.
4. **Subject.** Add `Subject { half_extents }` to the player entity (half
   the stance width and height). Facing comes from its transform, so the
   player's yaw and pitch must be on that transform each fixed tick.
5. **Interactions.** Delete `src/training/station.rs` (`Prompt`,
   `prompt`, `at_arsenal`) and the `Overlay::Prompt` branch and
   `prompt_overlay` in `src/training_view/hud.rs`, with its `key_label`
   (now `Binding::player_label`). Author the arsenal pad as an interactable
   (`"action": "interact"`, `"prompt": "Open arsenal"`, `"radius": 0.35`,
   the old reach across the floor: reach runs from the player's box, so the
   same radius holds standing, crouched and prone). Add an
   `interaction_prompt` to a HUD screen with `"anchor": "center"` and an
   `offset` of `[0, N]` logical pixels, so it sits below the reticle and
   the boarding ring where the game's prompt sat. Open the arsenal from an
   `Interacted` message whose `object` is the pad, in the arsenal code in
   `src/arsenal.rs`.
6. **Rover boarding.** The rover's "Enter range rover" is a hold
   interactable on the rover object (`"hold_seconds"` the old
   `BOARDING_TICKS` in seconds). The game drives the rover, so mark the
   entity that carries it with `GamePlaced { object: "rover" }` (top-level,
   its `Transform` the rover's centre and heading), or call
   `SceneLogic::place("rover", Pose { center, rotation })` each tick; the
   boarding interactable, any trigger on the rover and, through
   `shot_colliders.follow(scene_logic.logic())`, its colliders then go where
   it is driven. The rover must not carry a `mover`. Delete `Interaction`,
   `boarding_progress`, `cancel_interaction` and the hold branch of
   `Training::interact`; the boarding ring in
   `src/training_view/boarding_ring.rs` reads `interaction.progress` until
   item 6 brings a progress HUD widget, then is deleted. "Exit rover" while
   seated needs a requirement on the published seated state, declared by
   the game (for example
   `"requires": {"state": "player.seated", "equals": true}`), on an
   interactable the seat carries, which `GamePlaced` carries with the rover
   when the seat is its own object.
7. Update the ledger with `python3 scripts/game_audit.py GAME_PATH
   --update-baseline`, and check that the playtests pass and the captures
   are unchanged.

What is not built yet: a progress widget for held
interactions (item 6), an editor preview of the prompt widget, nested
fields such as `requires` in the generated Properties form (agents set them
through `steelgum_edit_object`), and other trigger sources such as timers,
shots or game events (item 4's missions and sequences).
## Switching Groundsector to items 4 and 5

Steelgum lands each port first; Groundsector then switches and deletes its
own code in one change set. For items 4 and 5:

1. Depend on `steelgum-bevy` with the `runner` and `audio` features, and
   add `libasound2-dev` to its Linux CI as Steelgum's does.
2. Delete `src/environment.rs` and its `EnvironmentClock` and
   `SceneSun`: the runner lights the scene in the game's `DisplayedScene`
   from `steelgum::environment::resolve`, and adds the sun, sky and fog to
   every 3D camera. Keep inserting an up-to-date `DisplayedScene` on each
   room change; the runner restarts the clock when its path changes. Pause
   the clock with the menu through `ResMut<EnvironmentClock>` and
   `set_state(ClockState::Paused)`.
3. Delete the game's `--time-of-day` option and `time_of_day()` in
   `game.rs`; the runner owns `--time-of-day HOUR`.
4. Delete the fixed lighting constant and the `SceneLighting::from(RenderEnvironment)`
   call in `main.rs`; `SceneLighting` now takes a resolved
   `steelgum::environment::Lighting`, and `DayCycle::lighting` became
   `DayCycle::apply`, which only `resolve` calls. The manifest's
   `day_cycle` keeps working through `resolve`.
5. Replace the `lamp` flag and `field_bay.rs`'s `light_lamps` and
   `LampFinish` with a `light` on each lamp object (a `spot` aimed down, or
   a `point`), set through `steelgum_edit_scene`. If the sun must also
   light a shadow-only render layer, list it with `GameSetup::sun_layers`. The runner and the editor
   draw it, and its box glows in the light's colour. Remove the `lamp`
   object property declaration once no object uses it.
6. Delete `src/surfaces.rs`: it is not in the module tree, and the runner
   loads and checks `materials.json`.
7. Write the sound banks: one `steelgum.sound-bank` document per area (the
   training lane, the field bay, each catalogue weapon's shot, suppressed
   shot, reload, dry fire and cycle, each throwable's throw), listed in
   `steelgum.json` `data_documents`. The reload and cycle timing checks in
   `src/ordnance/files.rs` become each event's `max_seconds`, set from the
   weapon's reload and cycle ticks, until item 12 moves the catalogue into
   an engine kind that can check them itself.
8. Delete `src/training_view/weapon_audio.rs`, `field_audio.rs` and the
   WAV checks in `src/ordnance/files.rs` (`wav_seconds` and the `seconds`
   checks). Emit `PlaySound::global(ID)` or `PlaySound::at(ID, position)`
   from the training events instead, with each ID a `SoundId` constant.
   Per-weapon event IDs such as `weapon.m4a1.shot` keep the catalogue
   lookup in data: build them with `SoundId::owned`, and declare each
   family once in `setup` with `game.declare().sound("weapon.*.shot")`.
   Field-bay cues that follow scene logic need no code: name the bank
   event after the scene event, such as `mover-opened.bay-door`.
9. Delete the `GlobalVolume::SILENT` insertion for captures in `game.rs`
   and `main.rs`: the runner silences every run that is not play.
10. Update the ledger with `python3 scripts/game_audit.py GAME_PATH
    --update-baseline` and check the playtests and `steelgum_play`
    captures, which now show the engine's sky and fog.

## Switching Groundsector to item 7

In one change set, Groundsector:

1. **Profile.** Writes `camera.json`, a `steelgum.camera-profile` listed in
   `steelgum.json` `data_documents`, with the game's constants as data:
   - `first_person`: `"eye": {"kind": "subject_point", "point": "eye",
     "when_missing": "subject_eye"}` with `offset` `[0, 0, 0]`: the posed
     `body.eye`, which blends from the head eye at ready onto the sight
     line when aimed, so sights sit at the screen centre; rooms without a
     posed body use the controller's `eye_height`; `near_clip` 0.02 (`NEAR`); `fov` default 45°
     (`HIP_FOV`), aim 30.94° (`SIGHT_FOV`, 0.54 rad) and zoom 13.18°
     (`OPTIC_FOV`, 0.23 rad); `blend_seconds` near the 16 per second aim
     ease (about 0.15); `hidden` `"joints": ["head", "neck_01"]`,
     `"joint_weight": 0.5` (`HEAD_JOINTS`, `HEAD_WEIGHT`).
   - `shoulder`: `pivot` the same `subject_point` `eye` as first person
     (the shoulder camera pivots on `body.eye`), `offset` `[0.62, 0.2, 2.3]` (`HIP_OFFSET`), `aim_offset`
     `[0.6, 0.12, 1.5]` (`AIM_OFFSET`), `pitch_limits_degrees` `[-60.16, 0]`
     (`ORBIT_PITCH`, -1.05 to 0 rad), `probe_radius` 0.22 (`MARGIN`),
     `ease_out_seconds` 0.2 (`EASE_OUT`, 5 per second), `converge_metres`
     `[1, 300]` (`NEAREST_FOCUS`, `AIM_REACH`), `converge_seconds` 0.0714
     (`FOCUS_RATE`, 14 per second, eased in log space as now); `fov`
     default 45°, aim and
     zoom 37.97° (half way to the sights, as now); `fallback` `spots`
     with the eight entries of `SPOTS` other than the right shoulder (the
     rig's own offset) as data, as in `schemas/steelgum.camera-profile/example.json`
     (`left`, `behind`, `swing_right`, `swing_left`, `high_right`,
     `high_left`, `overhead_right`, `overhead_left`, from `Spot::offset`
     with `SWING` 0.9 and `RAISE` 0.85 for both offsets), `own_bonus` 0.1
     (`PREFERRED`), `stay_bonus` 0.05 (`STAY`), `inside_metres` 0.45
     (`INSIDE_BODY`), `hide_subject_metres` 0.45 (`ShoulderCamera::inside_body`
     hides the soldier inside that distance), `framing_axis` `[0, 0.5, 1]` and `framing_weight`
     0.5 (`FRAMING_WEIGHT`), `move_seconds` 0.2 (`EASE_OUT`).
   - `overview` and `cover`: `orbit` rigs round fixed points that give the
     cameras `scene_presentation::overview` places today (the training
     range's overview from `RangeBounds`, and 12 m left, 5.3 m up and 8 m
     back from `cover-partition-demo`), `fov` 60.16° (1.05 rad).
   - `rover_driver` and `rover_mast`: first-person rigs with mount eyes on
     the rover object: the driver's `"offset": [0, 1.52, -0.2]` with
     `"look": "mount"`, and the mast's `[0, 2.1, 0]` with `"look":
     "mount_and_subject"` (the rover's yaw plus the mast's swivel and
     tilt), replacing `field_view::rover_camera`.
   - `arsenal`: an orbit with a `facing` or `eye` centre,
     `framing_offset` 0.32, `distance_limits_metres` from the arsenal's
     drag limits and `"pull_in": {"kind": "sphere", ...}`.
   - `default_rig` `first_person`.
   - A lens `scope`: `"view": {"kind": "active_camera"}`, `fov_degrees` 45
     with a `magnification` of 4, `"display": {"kind": "overlay",
     "screen_fraction": 0.74, "eyepiece": {"kind": "round",
     "surround_color": [0, 0, 0], "reticle": {"kind": "image", "path":
     ...}}}` (`LENS_FRACTION` and `scope.rs`'s eyepiece, with its reticle
     marks drawn into a PNG), `"shown": {"kind": "fov_mode", "mode":
     "zoom"}`.
2. **Subject.** Adds `CameraSubject { eye_height, look, joints, points }` to the
   player's `Character` entity. The character runner keeps its eye height
   per stance and its `look` at the motor's yaw and pitch each tick,
   replacing `Player::eye_height`; the game adds the head yaw and pitch
   (the look `display_aim` uses) to that look. `joints:
   JointSearch::Under(model)` names the posed soldier model, so the
   trigger body keeps its own transform. Each frame the game writes
   `points` `eye` (`body.eye`) and `grip` (the weapon frame's grip) until
   the aim port (item 12) owns sight alignment and supplies them. Seated in the rover, the game
   sends `CameraRequest::UseRig("rover_driver")` or `"rover_mast"`; it
   never moves `CameraSubject`.
3. **Requests.** Sends `CameraRequest::UseRig` from the view keys in
   `training_view::Controls::capture` (`third_person` cycles first person
   and shoulder, `overview` and `cover_view` pick their orbits) and
   `CameraRequest::UseMode(FovMode::Aim)` while aiming,
   `FovMode::Zoom` while aimed at a magnification of 3 or more
   (`scope::active`), `FovMode::Default` otherwise, and
   `CameraRequest::LensMagnification { lens: "scope", magnification }`
   from the equipped optic's `ordnance` data. The arsenal sends
   `CameraRequest::Orbit` from its drag. The look scale and
   movement checks read `ActiveCamera::rig()` instead of `Controls`.
4. **Body.** Marks each skinned mesh of the player's body `SubjectMesh`,
   and each held weapon mesh `CameraRegion("weapon")`, hidden by a zoom-only
   rig if the scope must hide the weapon. Deletes `own_body::split_head`,
   `without_joints`, `OwnMesh::{Full, Headless}`, the visibility toggling
   in `own_body::show` and `SHADOW_ONLY` with its `sun_layers` call: the
   runner trims the head and keeps the full body's shadow.
5. **Delete** `src/training_view/shoulder_camera.rs` and its tests,
   `scene_presentation::overview` and `display_view` (fields of view and
   the near plane), `src/training_view/scope.rs` except the reticle marks
   (the eyepiece is profile data), `spawn_view`'s `Camera3d`,
   `camera_style`, `camera_pose`, `update_camera` and `display_aim`.
   The player's aim ray reads `ActiveCamera::pose()`.
6. **Shots.** Turns the declared `view` shot field into the engine `rig`
   (`"view": "third_person"` becomes `"rig": "shoulder"`) and deletes the
   field from `src/game/shot.rs`. Capture `orbit` shots become an orbit
   rig with `rig_orbit` (`{"yaw_degrees", "pitch_degrees", "distance",
   "center_offset"}`): a rig centred on the feet takes `height` as
   `[0, height, 0]` and `focus` `[right, up, forward]` as `[right, up,
   -forward]`, and `target` picks a rig per body point (`feet` and `hands`
   as `midpoint` eyes of two joints, `head` a `joint`, and `weapon` a
   `subject_point` the game supplies from the weapon frame's grip).
7. Updates the ledger with `python3 scripts/game_audit.py GAME_PATH
   --update-baseline` and checks the playtests and `steelgum_play`
   captures, with `"rig": "shoulder"` and `"rig": "overview"` shots.

Per-object collision layers are built: `BoxProbe::camera_blockers` keeps
the objects whose logic says they block `camera`. Not built yet: the shoulder camera's push off surfaces a grazing cast missed
(`keep_off_surfaces`), which the probe sphere covers; mirror reflection for lenses (an
object lens looks along the object's facing); relayering marked meshes and
rebuilding lens cameras on a live profile edit; an editor camera preview;
and typed references from lens object fields.

## Switching Groundsector to the character controller

Item 8 replaces `src/movement.rs` (except the walk cycle),
`src/movement/traversal.rs`, `src/movement/rubble.rs` and `Stamina` in
`src/field.rs`. In one change set, Groundsector:

1. **Profile.** Adds `profiles/player.json`, a
   `steelgum.character-profile` listed in `steelgum.json` `data_documents`
   as `{"id": "player", "label": "Player", "path": "profiles/player.json",
   "kind": "steelgum.character-profile"}`, through
   `steelgum_edit_document`. `schemas/steelgum.character-profile/example.json`
   in Steelgum is that profile, built from these constants:

   | Groundsector constant | Profile field |
   |---|---|
   | `STANDING_HEIGHT` 1.78, `HALF_WIDTH` 0.28 | `stances[stand].shape`: capsule, height 1.78, radius 0.28 |
   | `EYE_HEIGHT` 1.65 | `stances[stand].eye_height` |
   | `CROUCH_HEIGHT` 1.40, `CROUCH_EYE_HEIGHT` 1.24 | `stances[crouch]`: capsule height 1.4, eye 1.24 |
   | `Stance::Prone` height 0.43, eye 0.41, `reach` 0.54 | `stances[prone]`: box `[0.56, 0.43, 1.64]` (width twice `HALF_WIDTH`, length `2 × (0.28 + 0.54)`), eye 0.41 |
   | `SPEED` 4.5 and the sprint factor 1.65 | `speeds`: stand `walk` 4.5 and `sprint` 7.425 |
   | `CROUCH_SPEED_FACTOR` 0.52, prone factor 0.25 | crouch `walk` 2.34, prone `walk` 1.125 |
   | Instant speed changes | `acceleration` 1000 on every stance |
   | `Stance::Stand` only jumps and sprints | `can_jump` true only standing; only `stand` has a `sprint` speed |
   | `JUMP_SPEED` 5, `GRAVITY` 15 | `jump.speed`, `gravity` |
   | `REACH` 0.72 | `reach` |
   | `MAX_TOP` 1.62 | `climb.max_height`, `vault.max_height`, `vault.max_drop` |
   | `CLEARANCE` 0.045 | `climb.clearance`, `vault.clearance` |
   | `PHASE_TICKS` [10, 15, 9] at 60 Hz | `seconds`: rise 0.1667, cross 0.25, drop 0.15 |
   | Climb destination `entry + 0.38` | `climb.forward` 0.38 |
   | Vault depth limit 2.65 and landing `exit + 0.12` | `vault.max_depth` 2.65, `vault.beyond` 0.12 |
   | Obstacle threshold 0.08 and `rubble::STEP_OVER` 0.3 | `step_height` 0.3 |
   | `STAMINA_TICKS` 180 (1,800 units) | `stamina.pool` 100 (units ÷ 18) |
   | Sprint 10 units a tick; moving recovery 1; idle recovery 4 | `tiers`: `sprint` -33.333, `walk` 3.333 a second; `idle_per_second` 13.333 |
   | `recovery_delay` 36 ticks | `recovery_delay_seconds` 0.6 |
   | `SPRINT_READY` 60 (600 units) | `ready_at` 33.333 |
   | Jump cost 160, traversal cost 260 | `jump.stamina_cost` 8.889, `climb` and `vault` `stamina_cost` 14.444 |
   | `LOOK_SENSITIVITY` 0.0025 rad per pixel | `look.degrees_per_pixel` 0.1432 |
   | `MAX_PITCH` π/2 − 0.02 | `look.pitch_degrees` [-88.85, 88.85] |
   | Crouch, prone, sprint and jump keys | `controls`: `crouch`, `prone`, `sprint`, `jump` (the game's existing action IDs) |
   | Sprint only while `forward > 0` | `tiers[sprint].directions`: `cone`, `max_degrees` 60 (keyboard input is straight ahead or a 45 degree diagonal; 89 matches any forward part of an analog stick) |
   | No sprint while aiming (`sprint && !breath`) | `controls.tier_locks`: `{"sprint": ["aim"]}` while ADS is held; in the toggle ADS mode the game sets `Character::tier_locks` until item 12 owns aim |
   | Hold-to-free-look: head ±1.4 rad yaw, ±0.65 rad pitch, eases back at `exp(-17 dt)` (`look_with_view`) | `look.free_look`: `{"kind": "held", "action": "free-look", "yaw_degrees": 80.21, "pitch_degrees": [-37.24, 37.24], "return_per_second": 17}` (the game's free-look action ID) |
   | Hold breath: 4 units a tick for 180 ticks while aiming with sprint held, no recovery meanwhile | `drains`: `{"id": "breath", "actions": ["aim", "sprint"], "stamina_per_second": 13.333, "max_seconds": 3}`; the steadiness reads `character.draining` or `motor().draining()` |

2. **Runner.** Enables the `character` feature of `steelgum-bevy`, calls
   `game.characters()` in `GamePlugin::setup`, and spawns the player
   entity with `Character::new("player")` and a `Transform` at the body's
   centre (the `player-start` object's floor point plus half the standing
   height), instead of its own `Subject`. Each ADS change sets
   `Character::look_scale` (the player's sensitivity percent times the
   sight's scale). Boarding the rover calls `CharacterMotion::suspend()`
   and leaving it `resume(exit_feet)`, instead of removing `Character`,
   so stamina and look survive the ride. The overview and cover cameras
   and the drill's knockdown call `Character::input_holds.hold("overview")`
   (or `"cover"`, `"knockdown"`) and `release` it after, instead of the
   early returns in `game.rs` `walk` and `player_input`; the body still
   falls and collides meanwhile.
3. **Reads.** The camera, body pose and HUD read `CharacterMotion`:
   `motor().eye(profile)`, `view_angles()` (body and head together, for
   the camera and aim), `head_degrees()` and `yaw_degrees()` (the body
   pose turns the head by the former on a body facing the latter),
   `velocity()` (the walk cycle's direction relative to the facing,
   replacing `gait.rs:95`'s own), `stance()`, `phase()` (climbing or vaulting replaces
   `traversal_style`), `stamina(profile)` and `draining()` (the held
   breath); the body pose stands on `ground_point()`, not `feet()`, so
   it touches the floor; the profile comes from
   `Res<CharacterProfiles>`. Playtests read `character.stance`,
   `character.motion`, `character.speed`, `character.stamina` and
   `character.grounded` instead of the game's own keys. Jump and landing
   sounds come from `CharacterEvent` messages.
4. **Debris.** The campaign's `SceneColliders` becomes the runner's
   `SceneCollision`: blasts, impulses and `step()` go through
   `ResMut<SceneCollision>::colliders_mut()`, and the runner rebuilds it on
   a room change. The player now stands on and is blocked by loose pieces
   through the same colliders.
   Capture shots stop placing the player in `stage_shot`: the runner
   places the character at the shot's `position` and view and in its
   `stance` (the profile's `stand` when the shot names none), refusing a
   stance the profile lacks or one that does not fit, so the training
   lane's crouch shot keeps its `"stance": "crouch"` and `ShotFields`
   drops its `stance`, which the runner now reads as `Shot::stance`.
5. **Deletes.** `Stance`, `Player`'s position, speed, yaw, pitch,
   `vertical`, `stance_requested`, `sprinting`, `stamina`, `travel`,
   `step_among`, `turn`, `request_stance`, `request_jump`, `set_pace`,
   `set_stance_for_capture` (and its use in `training/tests.rs`, which
   calls `CharacterMotor::set_stance` instead),
   `check_spawn` (the runner's `character_fits` covers spawn clearance),
   `body_extent` and `half_extents` in `src/movement.rs`; all of
   `src/movement/traversal.rs` and `src/movement/rubble.rs`; `Stamina` in
   `src/field.rs`; and the movement constants above. The walk cycle in
   `src/movement/gait.rs` stays until item 11 and advances from
   `CharacterMotion`'s speed and stance.
6. **Playtests.** The motion model changes in these ways, so expected
   positions may move and are updated by rerunning the routes with
   `--trace-state`: steps up to 0.3 m are walked up rather than blocking;
   a climb or vault starts only at obstacles above 0.3 m (was 0.08 m);
   the body is a capsule whose rounded sides slide along corners
   differently from the old box; its feet rest about 1 to 2 cm above the
   floor, Rapier's contact offset (`ground_point()` does not); sprinting drains stamina only while moving,
   and nothing recovers in the air or while climbing; and a held jump
   key jumps once per press.
7. Updates the ledger with `python3 scripts/game_audit.py GAME_PATH
   --update-baseline`; the game shrinks by about 1,000 lines.

Still in the game afterwards, each with its porting item: rover driving
(item 13; seating uses `suspend` and `resume`), aim-down-sight view
scaling and snapping the head ahead on aiming (item 7), and the walk
cycle (item 11), which reads `velocity()` and `stance()`.

## Switching Groundsector to bound scene models

The runner draws each scene object's bound model (`rendering.scenes[]
.preview_models` in `steelgum.json`), so props need no game code. See
"Fixed-pose preview models" in [Architecture](architecture.md). When
Groundsector takes this Steelgum, it:

1. Deletes `src/training_view/armory.rs` and its `configure` call. Until it
   does, each armory item is drawn twice: the runner's preview model, and
   the game's `.glb`. The `armory-item-*` boxes stop drawing; they stay as
   the items' interaction volumes and colliders.
2. Keeps the existing bindings of `assets/weapon-pack/<model>.preview.json`
   to `armory-item-<model>`: the editor already draws them, and the runner
   now draws the same ones. The previews carry the laid-flat orientation
   the game's `laid_flat` applied. Binding the `.glb` files instead, to
   draw their textures, waits for a binding rotation (Tool requests): an
   object rotation would also turn the item's box.
3. Deletes the module's tests with it. The runner's start check takes
   over `every_training_lane_item_has_a_model_and_an_editor_preview`: a
   binding to a missing object or file stops the run with the scene, the
   file and the reason.
4. Stops hiding the armory items' boxes: deletes the
   `training_view::armory::is_item` case from `drawn` in `src/game.rs`.
   The runner dresses only the `SceneMesh` boxes the game spawns, so an
   item whose box is not spawned gets no model.
5. Switches `tests/scene_authoring.rs` from its hand-made project copy to
   `steelgum::project::copy_closure(root, destination)`, under
   `[dev-dependencies] steelgum = { path = "../steelgum/crates/steelgum",
   features = ["test-support"] }`. It copies the manifest, every scene,
   `materials.json`, every playtest route and data document, and every
   file those name, such as bound models, textures and sound clips. A
   missing file is an error naming the file that names it.
6. Updates the ledger with `python3 scripts/game_audit.py GAME_PATH
   --update-baseline`; the game shrinks by about 100 lines.

## Switching Groundsector to layered collision and the formats batch

Collision queries, character bodies and camera probes each name the one
collision layer they ask about (`movement`, `bodies`, `camera`,
`projectiles`; see "Collision layers" in [Architecture](architecture.md)),
so a game keeps no list of objects its shots or camera pass. When
Groundsector takes this Steelgum, its `formats-upgrade` branch:

1. **Scenes.** Runs `steelgum --upgrade-project`: a version 6 object's
   `"solid": true` becomes `"blocks": ["movement", "bodies", "camera",
   "projectiles"]`. A version 7 scene written before the `bodies` layer
   adds `bodies` beside `movement` wherever loose structure pieces should
   collide, with `steelgum_edit_scene` (`set_object` with `blocks`). An
   object shots pass, which `blocks_shots` listed, leaves `projectiles`
   out of its `blocks`.
2. **Queries.** Builds colliders with `SceneColliders::new(scene)` or
   `SceneColliders::with_structures(scene)`, and names the layer first in
   every query: `cast_ray(CollisionLayer::Projectiles, origin, direction,
   length, skip)`, `ray_hits(CollisionLayer::Camera, ...)`. Loose pieces
   touch only colliders that block `bodies`; a collider is a sensor only
   when it blocks nothing.
3. **Character bodies.** Passes the layer the body moves on:
   `CharacterQueries { colliders, layer: CollisionLayer::Movement, filter }`,
   and `move_character`, `character_fits`, `character_overlaps` and
   `cast_character` take a `CollisionLayer`. A runner game with
   `Character` needs nothing: the runner passes `movement`.
4. **Camera.** Reads what blocks the camera only through
   `BoxProbe::camera_blockers(scene, logic)`, which takes the objects that
   block `camera` now, after doors the game opened; a game's own list of
   camera-blocking objects is deleted.
5. **Input.** Calls `InputMap::action_by_label(id)` where it called
   `InputMap::action(id)` (`src/input_actions.rs`).
6. **Imports.** Gives `imported` (`YYYY-MM-DD`) to `steelgum_import_asset`
   and `--imported` to `steelgum --import-asset`; neither has a default.
7. **Bound models.** Binds each preview model by its file UUID and each
   object by its UUID in `rendering.scenes[].preview_models` (the upgrade
   writes them). Code that reads bindings uses `SceneModels::load(world,
   root, profile, &files, unlit)` with `ProjectFiles::load(root)`,
   `SceneModels::get(object.uuid)`, `ModelBinding::asset_path(&files)` and
   `PreviewMaterials::new(root, files)`; preview model texture images are
   `{"kind": "asset", "file": UUID}`.

## Switching Groundsector's body preview export

`groundsector --export-body-previews DIR` (`src/training_view/body_previews.rs`)
serialises `StaticModel` itself, which no longer has a serde form, and
`tools/bake_body_previews.py` replaces `assets/base-body/previews/` with a
fresh folder. Under preview model version 2 each file has its own `uuid`,
so recreating the folder would give every preview a new identity. Steelgum
now writes preview models; the game switches in one change set:

1. Delete `write` in `body_previews.rs`, and its `serde_json::to_vec` of
   `StaticModel` and the re-read with `StaticModel::read`. Where `export`
   called it, write each look in place in the project instead of in `DIR`:

   ```rust
   let name = format!("assets/base-body/previews/{key}.json");
   let current = match steelgum::documents::read(root, &name) {
       Ok(read) => Some(read.sha256),
       Err(steelgum::documents::DocumentError::Missing { .. }) => None,
       Err(error) => return Err(error.into()),
   };
   let uuid = steelgum::rendering::model::save::save_preview_model(
       root, &name, &parts, current.as_deref(),
   )?
   .uuid();
   ```

   A new look gets a minted UUID; an existing one keeps its UUID and only
   its `parts` change. Unchanged parts write nothing
   (`PreviewModelSave::Unchanged`), so baking twice gives the same files. The whole document is checked as
   `steelgum.preview-model` and refused over 4 MiB before anything is
   written, so the read-back check goes too.
2. Drop the `DIR` argument and the temporary folder, `rmtree` and
   `copytree` in `tools/bake_body_previews.py`: the export writes in place.
3. Write the `preview_models` bindings with
   `steelgum --edit-document --sha256 SHA steelgum.json PATCH.json` (a
   `replace` of the Training Lane profile's `preview_models`) instead of
   splicing the manifest text in Python.
4. A look the bake no longer produces leaves its old file behind until
   Steelgum has a document delete (logged in **Tool requests**); delete it
   by hand meanwhile, with its binding.

The posing and CPU skinning in `body_previews.rs` stay game code until
porting item 11 (procedural animation) moves rig solving and holds into
Steelgum; then the export becomes a render of the scene's posed looks.

## World audit

Planned. Jack approved it on 2026-12-06. A world audit sweeps a whole scene
headlessly and reports every clerical defect with a location, the objects
involved and a capture, so nobody checks maps by hand:

- grounding: props, plants and rocks meant to rest on a surface that float
  above it or sink into it;
- overlaps and coplanar surfaces that flicker (z-fighting);
- reachability: bots walk, crouch and go prone across the playable area and
  report where they get stuck, cannot leave, or fall through;
- interactables, doors and triggers that cannot work from where a player
  can stand;
- later, sightline and exploit checks such as seeing or shooting through
  gaps.

It is one engine operation reached through MCP, the editor and the CLI, and
it runs on every scene change the way tests run on code. It builds on the
bots of the [100-bot load test](networking-evaluation.md#step-2-100-bot-load-test)
and the collision layers, so it comes after the networking base.

## Switching Groundsector to procedural animation

Porting item 11's first cut is `steelgum::animation::{figure, ik,
locomotion, retarget}` with two kinds, `steelgum.locomotion-profile` and
`steelgum.rig-map`. Their `schemas/<kind>/example.json` files are
Groundsector's own values: the rest figure (`REST`), the stand, crouch and
prone gaits from `movement/gait.rs` and `training/infantry/*`, the tuck,
climb and vault postures, and the MPFB body's joint names, anchors and
drivers from `training_view/body_rig.rs`. Angles stored in radians in the
game are degrees in the profile, converted exactly.

What switches now. In one change set, Groundsector:

1. **Data.** Adds `profiles/locomotion.json` and `profiles/body-rig.json`
   from the two examples through `steelgum_edit_document`, listed in
   `steelgum.json` `data_documents` as kinds
   `steelgum.locomotion-profile` and `steelgum.rig-map`. Validation runs
   `locomotion::check_character` against the player character profile, so
   every stance has a gait.
2. **Skeletons.** Rebuilds `base-male.rig.glb`, `base-female.rig.glb` and
   the garment rigs from the hierarchical `base-male.glb` and
   `base-female.glb` with `steelgum_rebuild_skeleton`, because the engine
   solve writes local poses on a hierarchy. This must land in the same
   change, since the old flat world-space solve only works on flat rigs.
3. **Code it replaces.** Each body keeps a `Locomotion` and calls
   `advance(&profile, &LocomotionInput::from_motor(&motor), seconds)` each
   frame (set `steady` while it steadies a held item), then
   `RigSolver::pose(&figure, &profile.feet)` for its skinned looks, and
   `ik::conform` with the terrain height where the ground is uneven. That
   deletes `src/movement/gait.rs`, `training/infantry/{stride, upright,
   feet, body}.rs`, `infantry/gait_tests.rs`, the walk, crouch and crawl
   paths of `infantry.rs`, and the segment, neck, collar and foot drivers
   in `training_view/body_rig.rs`.
4. **Previews.** Idle, run, crouch and prone demo poses become bakes: a
   `steelgum_animation_strip` or `steelgum_render` with a `locomotion`
   clip source (a `gait` at speed 0 is the idle stance). The walk strips in
   `body_previews/walk_strips.rs` become those calls.

Holds are ported too (`steelgum::animation::hold`, rig map version 2).
In the same change set Groundsector:

5. **Holds.** Adds `profiles/hold.json` and `profiles/hold-frames.json`
   from the `steelgum.hold-profile` and `steelgum.hold-frames` examples,
   which carry `training/infantry/hold.rs`'s constants and the arsenal
   catalogue's `hands`, `trigger`, `stock` and `sight` for each weapon.
   Grasps replace `body_rig.rs`'s `RELAXED`, `GRIPPING`, `TRIGGER`,
   `CUPPED` and `THUMB_SHARE`; a two-handed pistol's thumb contacts replace
   `thumbs.rs`'s tip offsets. Until the arsenal catalogue moves into
   Steelgum (porting item 12) the hold frames are their own document; the
   catalogue keeps its other fields.
6. **Code.** Calls `hold::hold(&mut figure, &HoldRequest { .. })` after
   `Locomotion::advance` and passes `held.detail` to `RigSolver::pose`,
   placing the weapon model at `held.item`. That deletes
   `training/infantry/hold.rs`, `hold/head.rs`, `body_rig.rs` and
   `body_rig/{thumbs, trigger}.rs`. The arsenal's `hands` block and
   `HAND_HALF_*` constants go once the catalogue stops reading them.

A finger with a contact, such as the index finger on a trigger, hinges
its knuckles about the hand's bend axis within the profile's
`reach.bend_degrees` and swings its base at most `reach.spread_degrees`,
as `trigger.rs` did (its `BEND` -0.2 to 1.7 rad and `SPREAD` 0.35 rad,
converted to degrees). The test
`the_trigger_finger_stays_within_its_knuckles_limits` checks it, so
Groundsector can delete `trigger.rs` on that test rather than on a visual
comparison. Thumbs keep a free tip-first reach, as `thumbs.rs` did.

A hold style's `lean` now applies at the aim with any item, braced or not,
and the example's is 0.05 m at the lower spine and 0.12 m above it (the
game's was 0.02 and 0.05, braced only). With the game's values the torso
leaned back from the pistol by 6 degrees and stood upright behind the
rifle. Now it leans forward 6 to 8 degrees and the balance point stays
over the feet; `a_held_item_leaves_the_balance_point_over_the_feet` and
`standing_at_the_aim_the_torso_leans_forward` check both. Groundsector
takes the example's values.

### Next cut: animating runner characters

The runner plugin that advances `Locomotion` for every character from its
live `CharacterMotor` and poses its skinned looks is the next cut. Its
data is settled (coordinator, 2026-12-06): a separate
`steelgum.character-body` kind names a character's locomotion profile,
rig map, skinned look and optional hold. Any character, player or AI,
can reuse one body. It keeps movement tuning in
`steelgum.character-profile` apart from appearance, and leaves the
character profile's version to the respawn and seating work. The plugin
reads the body, calls `Locomotion::advance` with
`LocomotionInput::from_motor` after the character systems each frame,
then `hold::hold` when a hold is set, and writes `RigSolver::pose` to the
look's joint entities, so `steelgum_play` shows it. Groundsector's step 3
then becomes data: a character body document instead of the per-body
calls.

## Game code audit

Every line of code in a game repository is a Steelgum gap. The audit lists
that code, flags what Steelgum should own and stops it from growing:

```sh
python3 scripts/game_audit.py GAME_PATH
python3 scripts/game_audit.py GAME_PATH --json
python3 scripts/game_audit.py GAME_PATH --list-flags
python3 scripts/game_audit.py GAME_PATH --diff BASE_REF
```

It counts lines of code (non-blank, non-comment lines) in `src/`, `tests/`,
`benches/`, `examples/` and `build.rs`, and in scripts (`.py`, `.sh`, `.ps1`,
`.js`, `.mjs`, `.cjs`, `.ts`) anywhere outside `target/` and `.git/`.
`#[cfg(test)]` items, test modules kept in their own files, `*_tests.rs` and
`tests/` count as test code. Test code is still debt. Each flag gives a file,
line, category and reason. A flag must say more than "this line calls the
engine", because every line of game code is already counted:

| Category | What it flags |
|---|---|
| `engine-domain` | Once per file and engine domain (rendering, UI, audio, input, camera, asset, window, animation), at the first use, with the number of lines that use it. Per line, only signals that point at a porting item: collider and penetration logic outside `steelgum_physics` calls and outside uses of Steelgum's own collision types and values (names with "collid" or "collision" imported from a `steelgum*` crate, and the bindings and functions of those types anywhere in the game, such as `colliders: &SceneColliders`), skinning and inverse binds, particles and emitters, render-to-texture, cursor and window control, screen capture and custom shaders. Raw input in a file mapped to an item that owns input (1 or 6) also counts here |
| `tuning-constant` | Outside test code: numeric `const` and `static` items, and literals other than 0, 1 and -1 assigned to tunable names such as speed, height, fov, gravity, ticks, radius or damage. Names with the words VERSION, ANGLE, COUNT, LAYER, SEGMENTS, STEPS, HZ or TICK are fixed facts and skipped, as are array lengths, atomics and integer counters such as `*_LEN` or `NEXT_ID`. `*_TICKS` durations stay tuning |
| `style` | Outside test code: colour constants (`*_COLOR`, `*_COLOUR`, or a `Color::` value) that belong in an authored theme |
| `embedded-data` | Outside test code: `include_str!`, `include_bytes!`, `json!` blocks of eight lines or more, and string literals passed to `File::open`, `fs::read*`, an asset `load`, `Path::new`, `PathBuf::from` or a path `.join` |
| `raw-input` | Outside test code: `KeyCode`, `MouseButton` and `GamepadButton` use instead of authored input actions |
| `external-tooling` | One flag per script that runs Blender, downloads files, or bakes and processes content outside Steelgum, with the script's lines. The summary weighs these scripts by lines |

App wiring such as `.add_systems`, `.insert_resource` and `impl Plugin for`
is not flagged. A rebind screen that captures keys, or capture that injects
input, implements an engine feature; the ledger mapping tells the audit so,
and those flags count as `engine-domain`. Remapping such a file therefore
moves flags between `raw-input` and `engine-domain`.

The rules are text heuristics, documented beside their patterns in
`scripts/game_audit_rules.py`, which also holds the rules version. They
over-report a little: an identifier such as `penetration` counts as physics
even in a data struct.

### Checking a change as you work

`--diff BASE_REF` is a dry run for the change in progress. It scans the
game's working tree and the game at `BASE_REF` (a branch, tag or commit of
the game's repository) with the same rules, and writes nothing:

```sh
python3 scripts/game_audit.py ../groundsector --diff main
python3 scripts/game_audit.py ../groundsector --diff main --json
```

It lists the flags the change adds and removes, grouped by file with their
lines (removed flags at their lines in `BASE_REF`), then the ledger effect:
each count before and after, and what the working tree's ledger allows.

```text
Added flags (1):
    src/training/flight.rs
          201  engine-domain: Engine-owned physics (collide)

Removed flags (1), at their lines in main:
    src/movement/traversal.rs
            5  tuning-constant: numeric const JUMP_SPEED

Ledger effect:
    lines              17,695 ->  17,453 (-242)  ledger allows 17,695: within
    test_lines          3,505 ->   3,618 (+113)  ledger allows 3,505: over by 113
    engine-domain          99 ->      98 (-1)  ledger allows 109: within
```

A flag counts as the same in both trees when its file, category, reason
and line text match, so code that only moved lines adds and removes
nothing. Each tree applies its own ledger's mapping; when the base has no
ledger, or one that does not load, the report says so in a note. The
ledger errors and the exit code are those of the normal check on the
working tree. `BASE_REF` is read with `git archive`, which leaves the game
repository untouched, and a game kept in a subfolder of a larger repository
works too. `--diff` cannot be combined with `--init`, `--update-baseline` or
`--rebaseline-rules-changed`.

### The ledger

The game root holds `steelgum-game-ledger.json`:

```json
{
  "version": 2,
  "rules_version": 2,
  "baseline": {
    "lines": 19648,
    "test_lines": 3861,
    "flags": {"engine-domain": 152, "tuning-constant": 211, "style": 20,
              "embedded-data": 26, "raw-input": 4, "external-tooling": 10}
  },
  "files": {
    "src/main.rs": {"port_item": 1, "note": "Runner kit."},
    "src/training.rs": {"port_items": [10, 2, 13, 14, "game-rule"],
                        "shares": {"game-rule": 0.4}, "note": "Mixed."}
  },
  "approved_growth": [
    {"date": "2026-12-04", "files": ["src/hud.rs"], "lines": 40,
     "flags": {"engine-domain": 2}, "approved_by": "Jack Brumley",
     "tool_request": "docs/agent-interface.md: HUD widgets bound to state"}
  ],
  "rebaselines": [
    {"date": "2026-12-04", "rules_version": 2, "previous_rules_version": 1,
     "reason": "Engine API use is flagged per file.",
     "before": {"lines": 19648, "test_lines": 3861, "flags": {"engine-domain": 409}},
     "after": {"lines": 19648, "test_lines": 3861, "flags": {"engine-domain": 152}}}
  ]
}
```

`port_item` is a number from the queue above, `"game-rule"` for rules that
become scenario data, or `"unmapped"`, which the audit reports as a warning
to fix by hand. A file that spans several items lists them in `port_items`
instead, main item first, with two or more distinct items and no
`"unmapped"`. Optional `shares` give rough fractions per item, keyed by the
item as text, each above 0 and adding up to at most 1. The audit reads the
valid numbers from this document's table and groups a mixed file under its
main item.

Version 1 ledgers, which had one `port_item` per file and no rules version,
migrate in memory when read: they become version 2 measured with rules
version 1. The audit writes version 2 whenever it writes a ledger.

### The ratchet

The audit exits non-zero when:

- a code file is missing from the ledger;
- the ledger lists a file that no longer exists or a port item not in the
  table;
- the ledger was measured with an older rules version than the audit uses;
- total lines, test lines or any flag count exceed the baseline plus the
  `approved_growth` entries;
- the ledger does not match the schema. Every growth entry needs a date, the
  files, the lines, `approved_by` and a `tool_request`. `flags` is optional.

`--init` writes a first ledger. It maps each file to a port item by matching
its path against the table's source column; files under `src/` match by any
trailing part of their path, other files such as `tools/*.py` by their whole
path, and test files follow the file they test. `--update-baseline` lowers
the baseline to the current counts and removes deleted files. It never raises
a number or adds a file, and refuses to write when the code has grown or the
rules version has changed. It drops a growth entry once the counts it covered
are back within the baseline. Growth is the exception: add the missing
capability to Steelgum, and record a tool request in
[Agent interface](agent-interface.md) when that cannot happen first.

### When the rules change

A change to the rules in `scripts/game_audit_rules.py` that alters what the
scan counts bumps `RULES_VERSION`. Counts from different rules cannot be
compared, so every ledger measured with the older rules fails until it is
rebaselined on purpose:

```sh
python3 scripts/game_audit.py GAME_PATH --rebaseline-rules-changed \
    --reason "Engine API use is flagged once per file and domain."
```

This is the only way a baseline can rise. It needs a `--reason`, refuses when
the ledger already uses the current rules, and refuses when a code file is
missing from the ledger. It measures the baseline again, folds any approved
growth into it, and appends the reason, both rules versions and the counts
before and after to `rebaselines`. Review the new counts with `--list-flags`
before committing the ledger. `cargo dev land` runs the candidate's audit on
every paired game, so a rules change lands together with each game's
rebaselined ledger: commit it on a game branch and land the engine branch
with `--with-game GAME=BRANCH`. `--init`, `--update-baseline` and
`--rebaseline-rules-changed` all take `--output PATH` to write the ledger
somewhere other than the game.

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
   Built: `steelgum.character-profile`, `CharacterMotor` and the runner's
   `Character`. Still needed: an editor preview of a profile's shapes,
   jump arc and traversal paths.
6. Actors and AI: spawners, behaviours as data, navmesh and perception, shown
   in the editor.
7. Asset import and a DCC runner (porting item 15): GLB, audio and CC0
   materials, Blender generation and retargeting driven through MCP, model
   placement as scene objects, and prefabs or instancing. Rebuilding a flat
   skinned GLB's skeleton from a reference skeleton is done, and so are the
   recipe runner for Blender steps (blockout, UV unwrap, bake, decimate,
   levels of detail, procedural textures, decals, preview renders) and
   importing a GLB, texture set or WAV with its provenance
   (`steelgum_import_asset`).
8. Projectile profiles, material resistance and effect presets.
9. Destruction in engine physics, with data profiles.
10. Comparison of a playtest with an earlier run. Assertions on declared
    state are built in the runner kit's scripted routes.
11. Audio banks. Built: `steelgum.sound-bank` and `steelgum_bevy::audio`.
    Still needed: auditioning an event in the editor.
12. Terrain and scatter. Lights as scene objects are built.
13. Vehicles.

Three foundations serve every item above, so they come first:

- **Registered data documents with schemas.** Every asset above is edited
  through `steelgum_edit_document`, with validation and `dry_run`. Built:
  each ported system registers its asset as a kind in `steelgum::kinds`
  (see [Registered document kinds](architecture.md#registered-document-kinds)).
- **One game declaration** from the runner's `describe`. It lists shot
  fields, the state schema, clip parameters and any game-specific tools, each
  with a typed schema. Game tools are a fallback; shared tools such as a game
  master or a map designer are engine features. Built:
  `steelgum::declaration`, printed by `GAME --describe` (see
  [Runner kit and game declaration](architecture.md#runner-kit-and-game-declaration)).
  Clip parameters and tools are schema slots only.
- **Live reload of data into a running game**, so an agent and the person
  watching see each change at once. Engine side built: each ported system
  applies its kind in an `on_reload` hook (see
  [Live reload](architecture.md#live-reload)). The editor's Play sets
  `STEELGUM_LIVE_RELOAD=1`, and games on the runner kit get the plugin.
  Still needed: Groundsector moving onto the runner.
