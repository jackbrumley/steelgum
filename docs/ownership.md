# Ownership register

Every concern with shared state or a cross-cutting rule has exactly one
owning module. This register names that owner, the entry points everyone
else uses, and what must never happen anywhere else.

- Before you add code for one of these concerns, find its owner here and go
  through its entry points. Do not add a second reader, writer, validator,
  cache or copy of its rule.
- A new concern gets a row in the same change that adds it.
- A concern with two owners today is listed under
  [Split ownership (to fix)](#split-ownership-to-fix). Do not add a third.
  Fixing a split means picking one owner, moving every caller to it and
  deleting the other copy.
- Paths are relative to the repository root. `steelgum/` means
  `crates/steelgum/src/` and `gpui/` means `apps/steelgum-gpui/src/`.

Steps G1 to G4 and V1 of [Data formats](data-formats.md) are built: the
`identity` module and project index, `file_edit::replace_many`, the record
and reference schema keywords, and the file header with the kind history
checks. That page plans the rest.

## Authored project data

| Concern | Owner | Use | Never elsewhere |
| --- | --- | --- | --- |
| Scene model, scene version and scene validation | `steelgum/lib.rs` | `Scene::from_json`, `Scene::to_json`, `Scene::objects`, `Scene::object`, `Scene::groups` | Parse scene JSON with serde directly, or check scene rules outside the model. |
| Reading a scene file from a project | `steelgum/scene_links.rs` | `scene_links::read_scene` | Read and parse a scene path by hand. |
| Record UUIDs and labels: canonical form, minting, migration UUIDs, the label rule, the file stem rule, the record table and lookup by label or UUID | `steelgum/identity.rs` (with `identity/index.rs`) | `identity::Uuid`, `Uuid::mint`, `Uuid::derive`, `Uuid::parse`, `identity::valid_label`, `identity::valid_file_stem`, `Lookup::parse`, `index::kind_identity`, `ProjectIndex::load`, `ProjectIndex::resolve` | Call the `uuid` crate, parse or mint a UUID, write another character rule for an authored ID, key, screenshot or view name (hygiene `name-character-rule`), decide elsewhere which kinds have UUIDs, or resolve a record by label or UUID outside the index. |
| Finding and renaming stable IDs | `steelgum/references.rs` (`Index::report`, the one search), `steelgum/references/rename.rs`, `steelgum/references/deleted.rs` | `references::find_references`, `references::rename_id`, `references::dangling_references` (scene deletes) | Search or replace IDs as text, or filter references for a rename by a rule of its own. |
| Kinds of ID references, route reference kinds included | `steelgum/references/kinds.rs` (`RefKind`), with the route fields Steelgum reads in `steelgum/playtest.rs` (`RouteInfo`, `RouteInfo::expectations`) | `RefKind::label`, `RefKind::is_definition` | Report a route's objects or scenes as untyped matches, or name a reference kind outside `RefKind`. |
| Scenes a playtest route can reach | `steelgum/scene_links.rs`, `steelgum/playtest.rs` (`RouteInfo::seeds`) | `LinkedScenes::reachable`, `LinkedScenes::reachable_with` | Follow scene exits or a route's transitions by hand. |
| Project manifest (`steelgum.json`) model and parsing | `steelgum/project.rs` | `ProjectManifest::discover`, `ProjectManifest::parse` | Read `steelgum.json` fields from raw JSON. |
| Typed manifest edits | `steelgum/project.rs`, `steelgum/project_controls.rs` (`edit_manifest`) | `save_project_settings`, `save_screen`, `create_screen`, `delete_screen`, `save_pause_menu`, `save_day_cycle`, `save_game_setting`, `save_input_bindings` | Write `steelgum.json` outside these functions or `documents::edit`. |
| Project-relative paths | `steelgum/project.rs` | `project::resolve_project_path` | Join a project path by hand, or follow a symlink out of the worktree. |
| Single scene edits | `steelgum/scene_edit.rs` | `apply_scene_edit`, `restore_scene`, `rename_object`, `add_box` | Rewrite scene text outside this module. |
| Batches of scene edits | `steelgum/scene_ops.rs` | `apply_scene_ops`, `plan_scene_ops`, `SceneOpsReceipt::notes` (groups removed because they became empty) | Apply a list of scene changes one write at a time. |
| Creating scene files | `steelgum/scene_create.rs` | `scene_create::create_scene`, `scene_create::scene_path` | Write a new scene file directly. |
| Writing authored files: stale-checked atomic replacement, all-or-nothing replacement of several files, and creating a file without overwriting | `steelgum/file_edit.rs` | `file_edit::replace_unchanged`, `file_edit::replace_many`, `file_edit::create_new` | Replace or create an authored file with `fs::write` or a private temporary file, or roll back a multi-file write by hand. Hygiene `staged-file-write` flags `persist` outside `file_edit`. |
| Atomic writes of per-user local state (settings, recent projects, review flags, agent activity, live bridge messages, player bindings, playtest history), without a stale check because nobody authors it | `steelgum/file_edit.rs` | `file_edit::replace_local_state`, `file_edit::create_local_state` | Stage a temporary file and `persist` it by hand. Hygiene `staged-file-write` flags `persist` outside `file_edit`, with no ledger. |
| Asset files: the assets folder, importing a file without overwriting, removing a file | `steelgum/assets.rs` | `assets::directory`, `assets::import`, `assets::remove`, `assets::DEFAULT_FOLDER` | Copy a file into or remove one from the assets folder in the editor or a tool. |
| Layout-preserving JSON edits | `steelgum/json_text.rs`, `steelgum/json_patch.rs` | `json_text::rewrite`, `json_patch::apply` | Reserialise a whole authored file for a small change. |
| Data documents and patch edits | `steelgum/documents.rs` | `documents::list`, `documents::read`, `documents::edit`, `documents::plan` | Patch a project JSON document outside this module. |
| Registered document kinds, versions and migrations | `steelgum/kinds.rs` | `KindRegistry::register`, `KindRegistry::identify`, `kinds::engine`, `kinds::engine_kind`, `kinds::load`, `KindContext::named_files` (`NamedFiles::Skip` checks data without opening named files), `Kind::load`, `Kind::require_current`, `Kind::upgrade_per_user`, `Kind::identity_sites`, `MigrationContext` | Upgrade or validate a kind's data by hand, or upgrade authored data anywhere but the project upgrade. |
| File headers: the `kind` and `version` every Steelgum file carries, and which shipped versions lacked them | `steelgum/kinds/header.rs` | `FileHeader::read`, `HeaderError`, `Scope`, `Unheaded`, `UPGRADE_COMMAND`, `Kind::stored_version` | Read a file's `version` or `kind` field by hand, assume a version, or word the upgrade error again. |
| Kind history: schema snapshots, migration fixtures and examples in `schemas/` | `steelgum/kinds/history.rs` (tests in `kinds/history_tests.rs`), layout by `scripts/hygiene_schemas.py` | `history::check`, `history::write_missing_snapshot`, `Kind::step`, `Kind::upgrade` | Edit a committed snapshot, or test a migration step without its fixtures. |
| Game JSON Schema validation, and the record and reference keywords | `steelgum/json_schema.rs`, `steelgum/json_schema/identity.rs` | `json_schema::check_schema`, `json_schema::validate`, `json_schema::identity::sites` | Add another schema validator, or read the `x-steelgum-record` and `x-steelgum-ref` keywords outside `json_schema::identity`. |
| Engine compatibility of a game project | `steelgum/compatibility.rs` | `compatibility::check_project` | Load a project's files one by one to decide compatibility. |
| Semantic scene comparison | `steelgum/review.rs` | `SceneReview` | Diff scene objects in the editor. |

## Engine systems

| Concern | Owner | Use | Never elsewhere |
| --- | --- | --- | --- |
| Surface material library | `steelgum/materials.rs` (with `materials/edit.rs`, `materials/assign.rs`) | `MaterialLibrary::load`, `MaterialLibrary::load_definitions` (no texture files), `materials::check_references`, `save_material` | Read `materials.json` or texture sizes outside this module. |
| Typed object properties | `steelgum/object_properties.rs` | `validate_definitions`, `validate_object`, `validate_values` | Check property values elsewhere. |
| Trigger to target links | `steelgum/lib.rs` (`Behavior`) | `Behavior::target`, `Behavior::target_mut` | Match behavior variants to find, rename or copy a trigger's target, or keep a second list of trigger links. |
| Scene logic: movers, `activate` triggers, their validation and runtime | `steelgum/logic.rs` (with `logic/runtime.rs`) | `Mover`, `Logic::new`, `Logic::step`, `Logic::position`, `Logic::centers`, `MOVERS_STATE`, `TRIGGERS_STATE` | Open doors, move platforms or test trigger volumes in a game, or move a mover's mesh or collider from anywhere but its runtime position. |
| Where objects are in play: authored place, a mover's travel, or where the game put an object it moves itself | `steelgum/logic/runtime.rs` (`Logic`), with `logic/placement.rs` (`Pose`, `PlaceError`) | `Logic::place`, `Logic::pose`, `Logic::poses`; Bevy games through `GamePlaced` or `SceneLogic::place`; colliders through `SceneColliders::follow` | Keep a second copy of a game-moved object's place for triggers, interactions or colliders, or measure them from its authored centre. |
| Interactions: interactables, their validation, availability and use | `steelgum/interaction.rs` (with `interaction/runtime.rs`) | `Interactable`, `check_actions`, `check_requirements`, `Interactions::step`, `AVAILABLE_STATE`, `PROGRESS_STATE` | Measure interaction reach or facing, decide a prompt, or time a hold in seconds rather than whole fixed ticks, in a game. |
| The body scene logic and interactions follow | `steelgum/subject.rs` | `Subject::overlaps`, `Subject::distance_to`, `Subject::angle_to` | Write another trigger overlap or reach test. |
| Inlined JSON Schemas of engine types for tool inputs and forms | `steelgum/json_schema.rs` | `json_schema::inline_schema`, `Mover::schema`, `Interactable::schema` | Hand-write a schema for an engine type in a tool or the editor. |
| Gameplay bindings to scene objects | `steelgum/gameplay_bindings.rs` | `validate_gameplay_bindings` | Look up a role's object without these checks. |
| Authored menus and HUD | `steelgum/project_screen.rs`, `steelgum/pause_menu.rs` | `ScreenDefinition`, `PauseMenuConfig`, `InteractionPrompt`, `PromptAnchor`, `prompt_text` | Define screen data in a game or the editor, or format an interaction prompt elsewhere. |
| Render settings | `steelgum/rendering.rs` | `ProjectRendering`, `SceneRendering`, `RenderEnvironment`, `game_far_clip`, `DEFAULT_FAR_CLIP` | Keep render settings in a renderer, or pick a game camera's far plane anywhere else. |
| Scene environment: the `environment` block, sun position from the time of day, and which lighting a scene is drawn with | `steelgum/environment.rs` (with `environment/sun.rs`) | `Environment`, `Environment::validate`, `sun_direction`, `resolve`, `follows_clock`, `parse_hour`, `Lighting` | Pick between a scene's environment, the project's lighting and a day cycle, or compute a sun direction, in a game, runner or the editor. |
| Day cycle | `steelgum/day_cycle.rs` | `DayCycle` (applied only by `environment::resolve`) | Interpolate lighting elsewhere. |
| Lights on scene objects | `steelgum/scene_lights.rs` (model and validation), `crates/steelgum-bevy/src/scene/lights.rs` (Bevy lights) | `Light`, `Light::validate`, `scene_light`, `SceneLight` | Spawn a Bevy light for an authored object in a game or the editor without `scene_light`. |
| Scene lighting in Bevy: clear colour, ambient, sun, sky box and fog | `crates/steelgum-bevy/src/scene/environment.rs` | `SceneLighting::from(Lighting)`, `sky_box`, `dress_camera`, `dress_camera_in` | Build a sun, sky or fog from authored lighting in a runner or the editor. |
| Environment and object lights in a running game | `crates/steelgum-bevy/src/runner/environment.rs` | `EnvironmentClock`, `ClockState`, `EnvironmentSun`; `--time-of-day` | Spawn a sun, run a lighting clock or read `--time-of-day` in a game. |
| Sound banks: the kind, WAV checks, clip choice | `steelgum/audio.rs` (with `audio/wav.rs`) | `SoundBank`, `load_banks`, `load_bank`, `read_clip`, `check_unique_events`, `SoundPicker`, `wav::inspect` | Read a WAV header, check a clip's length or pick a clip in a game. |
| Sound playback in a running game, and when it is audible | `crates/steelgum-bevy/src/audio.rs`, `runner/app.rs` (`audibility`), `runner/scene_sounds.rs` (scene events as `KIND.OBJECT` sounds) | `SoundPlugin`, `PlaySound`, `SoundId`, `PlayedSound`, `Audibility` | Load an audio file, spawn an `AudioPlayer` for a sound event or set `GlobalVolume` in a game. |
| Sound events a game declares | `steelgum/declaration.rs` (`sounds`), `steelgum/audio.rs` (`valid_sound_pattern`, `matches_pattern`, `undefined_sounds`), `steelgum/verify_game/sounds.rs` | `DeclarationBuilder::sound` | Match a sound pattern elsewhere. |
| Camera profiles: the kind, rigs and lenses, camera solving, field of view and aim blends, collision probes and joint trimming | `steelgum/camera.rs` (with `camera/rig.rs`, `camera/solve.rs`, `camera/shoulder.rs`, `camera/runtime.rs`, `camera/blend.rs`, `camera/probe.rs`, `camera/lens.rs`, `camera/hidden.rs`) | `CameraProfile`, `load_profile`, `rig_names`, `CameraInput`, `CameraRuntime::solve`, `CameraRuntime::shoulder_spot`, `subject_pose`, `CollisionProbe`, `BoxProbe::solids`, `Lens::magnified_fov_degrees`, `hidden::Skin::kept_triangles`, `RIG_STATE`, `FOV_MODE_STATE` | Place, ease, pull in or move a camera to another spot, blend a field of view, or trim a mesh for one camera, in a game, a runner or the editor. |
| The camera in a running game: spawning and placing it, rig and view mode requests, hidden render layers, trimmed subject meshes and lens cameras | `crates/steelgum-bevy/src/runner/camera.rs` (with `camera/layers.rs`, `camera/trim.rs`, `camera/lens.rs`, `camera/clip.rs`) | `CameraPlugin`, `CameraSubject`, `CameraRequest`, `ActiveCamera`, `CameraRegion`, `SubjectMesh`, `CameraCollision`, `LayerPlan` | Spawn or move a 3D camera, set its field of view, near plane or far plane, or give a camera or the subject's meshes render layers to hide parts, in a game with a camera profile. |
| Input actions and player rebinding | `steelgum/input.rs`, `steelgum/input/player.rs` | `InputConfig`, `InputMap`, `InputMap::apply_player_bindings`, `PlayerBindings::path_for_game`, `PlayerBindings::save` | Check key codes in game systems, or work out where a game's bindings file lives. |
| Applying a game's player bindings file in a running game | `crates/steelgum-bevy/src/runner/player_bindings.rs` | `GameSetup::player_bindings`, `PlayerBindingsFile::path`, `PlayerBindingsFile::issues` | Load or apply the player's bindings file in a game. |
| Cursor grab and pointer clicks on game screens in play | `crates/steelgum-bevy/src/runner/cursor.rs` | `CursorCapture::playing`, `set_screen_open`, `release`, `PointerClick` | Set the window's cursor grab mode, or read the mouse button to capture the cursor or click a screen, in a game. |
| Action values, analog holds, axes and the look turn | `steelgum/input/state.rs` | `ActionState::value`, `axis`, `hold`, `end_holds`, `turn`, `look_degrees`, `valid_strength`; Bevy games through `InputActions` | Scale movement by a strength, or turn a view for a script, outside the input actions. |
| Input in Bevy runners | `crates/steelgum-bevy/src/input.rs` | `InputActionsPlugin`, `InputActions` | Read Bevy keyboard or mouse state for an authored action. |
| Collision queries and character movement | `crates/steelgum-physics/src/lib.rs`, `crates/steelgum-physics/src/character.rs` | `SceneColliders::solids`, `cast_ray`, `ray_hits`, `move_object`, `move_character`, `character_fits` | Use Rapier types outside `steelgum-physics`. |
| Destructible structures | `steelgum/scene_structures.rs` (authored model), `crates/steelgum-physics/src/structures.rs` (simulation) | `Structure`, `SceneColliders::with_structures`, `apply_impulse`, `blast`, `step` | Break or support pieces in a game. |
| Skeletal animation: skeletons, clips, poses, clip files | `steelgum/animation.rs` | `Skeleton`, `Clip`, `ClipBuilder`, `ClipFile`, `Pose`, `skinning_matrices` | Sample or skin a pose in a game or renderer. |
| glTF reading, inspection, CPU skinning, pose fitting and clearance | `crates/steelgum-model` | `Model::load`, `Model::skeleton`, `Model::clip`, `inspect`, `skinning`, `fit`, `clearance` | Parse a `.glb` or `.gltf` file elsewhere. |
| glTF materials, images, UV sets and tangents, and decoding preview textures | `crates/steelgum-model/src/material.rs`, `images.rs`, `mesh.rs`, `tangents.rs` | `Model::materials`, `Model::images`, `Material::pbr`, `images::ImageReader` | Read a glTF material or image, decode a preview texture or generate tangents elsewhere. |
| Material descriptions without a renderer | `steelgum/rendering/material.rs` | `PbrMaterial`, `TextureSlot`, `ImageRef`, `PbrMaterial::validate`, `MeshPart::check_surface` | Describe a textured surface for a renderer in another type. |
| Turning a material description into a Bevy material | `crates/steelgum-bevy/src/scene/pbr.rs` | `SlotImages::resolve`, `standard_material` | Build a `StandardMaterial` from a surface material, glTF material or object colour anywhere else. |
| Preview parts' Bevy meshes, materials and texture images | `crates/steelgum-bevy/src/scene/model.rs`, with the editor's image reader in `gpui/studio/preview_images.rs` | `static_model_parts`, `PreviewMaterials`, `studio::preview_images::preview_materials` | Make preview meshes or decode preview textures in a render job, strip, live view or viewport. |
| Studio lighting for renders, strips, thumbnails and the live view | `gpui/studio/render.rs` | `studio_lighting` | Light an isolated subject another way. |
| Ground contacts, contact height and foot slide over a clip | `crates/steelgum-model/src/motion.rs` | `motion::ground_height`, `motion::lowest_on`, `motion::below`, `motion::contacts`, `motion::ground_joints`, `Track::sample` | Measure contacts from joint positions alone, or sum slide in a tool or game. |
| Static scene rendering in Bevy | `crates/steelgum-bevy/src/scene.rs` | `scene_mesh`, `box_mesh`, `static_model_parts`, `SceneAssets`, `SurfaceMaterials`, `standard_material` | Build scene meshes or materials in a runner or the editor. |
| Noticing changed project files, and live reload of project data in a game | `steelgum/reload.rs`, `crates/steelgum-bevy/src/live_reload.rs` | `ProjectWatcher::poll` (games), `ProjectWatcher::changes` (the editor's live refresh), `LiveReloadPlugin`, `DocumentReloaded`, `SceneReloaded` | Poll project files, or keep modification-time or content stamps of them, in a game or the editor. |

## Games, playtests and capture

| Concern | Owner | Use | Never elsewhere |
| --- | --- | --- | --- |
| Starting game builds and runners | `steelgum/build.rs`, `steelgum/job.rs` | `build_command`, `playtest_command`, `job::spawn`, `job::wait`, `JobControl` | Spawn Cargo or a runner with a bare `Command`. |
| Playtest routes, runs and history | `steelgum/playtest.rs` (with `playtest/history.rs`, `playtest/observed_route.rs`) | `playtest::routes`, `validate_route`, `run`, `run_and_record`, `history::write_run`, `history::read_runs` | Run a route or write its history elsewhere. |
| Exit codes of checks: passed, failed, could not run | `steelgum/check_exit.rs` | `CheckExit::ran`, `CheckExit::code`, `CheckExit::from_status` | Pick an exit code for a playtest, headless run or `verify-game` by hand, or read a playtest runner's status with `ExitStatus::success`. |
| Playtest state timelines | `steelgum/playtest/trace.rs` | `StateTrace::new`, `begin_step`, `record`, `end_step`, `TraceEntry` | Diff a playtest's state per tick, or decide that a step's input was ignored, elsewhere. |
| Rules-only playtests: asset files never read | `crates/steelgum-bevy/src/runner/rules_only.rs`, the route's `mode` (`PlaytestMode`) | `Session::loads_assets`, `RunMode::Playtest(PlaytestMode)` | Stub, skip or fake asset loads for a playtest in a game. |
| Scripted routes, their steps (analog holds, view turns, game commands) and their expectations on game state and scene events | `steelgum/playtest/scripted.rs` (with `scripted/step.rs`) | `ScriptedRoute::parse`, `ScriptedRoute::check`, `RouteStep::turn_at`, `Expectation::evaluate`, `transition_assertion` | Compare a playtest's state, events or transitions in a runner or a game, check a route's actions, strengths or command arguments elsewhere, or spread a turn over ticks by hand. |
| Game declaration: shot fields, state schema, game commands, clip parameters and game tools | `steelgum/declaration.rs` (with `declaration/builder.rs`) | `DeclarationBuilder`, `StateKey`, `CommandKey`, `GameDeclaration::parse`, `check_state`, `check_command`, `capture_interface`, `from_capture_interface` | Write a game's interface, state schema or command schema as JSON by hand, or check published state or command arguments elsewhere. |
| Frame-time statistics | `steelgum/frame_times.rs` | `FrameTimes::from_samples` | Compute frame-time means or percentiles elsewhere. |
| Runner capture interface, shot lists, shot timing and capture results | `steelgum/capture.rs` (with `capture/shot_list.rs`, `capture/results.rs`) | `capture::plan`, `CaptureInterface`, `ShotList::parse`, `Shot::step_at`, `Shot::length`, `CaptureResults`; `CaptureInterface::rigs` filled from `camera::rig_names` | Build or parse a shot list by hand, time a shot's warm-up and script in a game, or check a shot's `rig` against anything but the project's camera profile. |
| The game binary: command line, project and scene discovery, run modes, lockstep time and scripted input | `crates/steelgum-bevy/src/runner.rs` (with `runner/cli.rs`, `runner/app.rs`, `runner/session.rs`, `runner/lockstep.rs`, `runner/capture.rs`, `runner/playtest.rs`, `runner/surfaces.rs`) | `Runner`, `GamePlugin`, `GameSetup`, `Session`, `RunOptions`, `ShotStage`, `RunnerApp::stage_shots` | Parse a game's command line, drive capture or playtest frames, or load surface materials in a game. |
| Scene logic, interactions and the interaction prompt in a running game | `crates/steelgum-bevy/src/runner/logic.rs`, `crates/steelgum-bevy/src/runner/placement.rs`, `crates/steelgum-bevy/src/runner/prompt.rs` | `SceneLogic`, `Subject`, `GamePlaced`, `Interacted`, `PromptWidget`, `prompt_label` | Step `Logic` or `Interactions`, move mover or placed-object meshes, or draw an interaction prompt in a game. |
| Published game state and scene events in a running game | `crates/steelgum-bevy/src/runner/state.rs`, `crates/steelgum-bevy/src/runner/events.rs` | `GameState::set`, `RunnerApp::publish_state`, `GameEvents::scene_event`, `GameEvents::transition` | Write telemetry packets or HUD values from a game. |
| Delivering declared game commands to a running game | `crates/steelgum-bevy/src/runner/commands.rs` (sent by `runner/lockstep.rs`) | `GameCommand` message, `GameCommand::read(CommandKey)` | Apply a route's game-specific step fields in a game's own replay, or decode command arguments without their `CommandKey`. |
| Offscreen capture in Bevy runners | `crates/steelgum-bevy/src/capture.rs` | `OffscreenPlugin`, `OffscreenTargetPlugin`, `OffscreenTarget` | Render a runner capture into a private image target. |
| Game captures for `steelgum_play` | `gpui/game_capture.rs` | `game_capture::play` | Drive a runner's capture mode from another tool. |
| Isolated renders and asset inspection | `gpui/studio.rs` (with `studio/render.rs`, `studio/inspect.rs`) | `studio::render`, `studio::run_job`, `studio::inspect::run_cli` | Start another offscreen render app. |
| Animation strips: clip frames from several views, overlays and contact measurements | `gpui/studio/animation.rs` (plan in `studio/animation/plan.rs`) | `studio::animation::strip`, `studio::animation::call`, `studio::animation::run_cli`, `studio::animation::run_job` | Render clip frames or lay out a labelled strip in another module; the MCP tool and the CLI call `strip`; the Asset Studio's live view poses through the same `Plan`. |
| Editor window capture | `gpui/window_capture.rs` | `NativeWindow::of`, `NativeWindow::capture_png` | Read the editor window back elsewhere. |
| Game telemetry packets | `steelgum/telemetry.rs` | `Packet`, `SceneEvent`; games on the runner send them through `GameEvents` and `GameState` | Define another game-to-editor message format. |
| Game verification | `steelgum/verify_game.rs` | `verify_game::verify`, `select_steps` | Sequence the verification steps in a front end. |

## Agent and tool surfaces

| Concern | Owner | Use | Never elsewhere |
| --- | --- | --- | --- |
| MCP protocol, tool list and dispatch | `gpui/live_bridge/mcp.rs` | `tools` lists and `call_tool` routes every tool | Answer JSON-RPC or list tools elsewhere. |
| MCP project tools | `gpui/live_bridge/project_tools.rs` (with `authoring_tools.rs`, `editor_tools.rs`) | Each group's `definitions` and `call` or `parse` | Register a tool outside a tool group, or give a tool its own copy of an engine operation. |
| MCP worker restarts and engine switching | `gpui/mcp_supervisor.rs` | `mcp_supervisor::run` | Restart or replace the MCP worker elsewhere. |
| Agent queries to the open editor window | `gpui/live_bridge.rs` (`Query`), `gpui/editor/bridge.rs` | `live_bridge::Query` | Reach into editor state from the MCP server. |
| Agent activity log | `gpui/agent_activity.rs` | `agent_activity::record`, `read_log`, `log_path` | Write tool-call history elsewhere. |
| Review flags | `gpui/review_flags.rs` | `review_flags::record`, `list`, `resolve` | Store flags in the project. |
| Editor commands | `gpui/editor/workspace/commands.rs` (`COMMANDS`, read only through `commands::all`), joining `commands/table.rs`, `commands/project.rs` and one table per panel such as `commands/asset_studio.rs` | Toolbar buttons, shortcuts, the command palette and `steelgum_run_command` all run commands from the registry | Bind an editor action to a button or key without a command. |
| `steelgum` command line | `gpui/main.rs` (flag dispatch and `--help`) | One module per flag: `references_cli::run`, `studio::inspect::run_cli`, `studio::animation::run_cli`, `updates::handle_cli`, `live_bridge::run_cli`, `editor::agent::run`, `mcp_supervisor::run` | Parse a flag outside `main.rs` and its command module. |
| `cargo dev` | `tools/steelgum-dev/src/main.rs` | `--build-only`, `--playtest`, `verify-game`, `land` | Add a development entry point elsewhere. |
| Landing a branch on `dev` | `tools/steelgum-dev/src/land/flow.rs` (the state machine), with `land/repository.rs` and `land/session.rs` | `cargo dev land` | Move `dev` with `update-ref`, a force push or a hand-run rebase in the main checkout. |
| Line coverage per crate and its ledger, `scripts/coverage_ledger.json` | `scripts/coverage.py` | `python3 scripts/coverage.py`, `--update-ledger`, `scripts/verify.py --coverage`, the CI coverage job | Run `cargo llvm-cov` for the ratchet elsewhere, or lower a ledger number. |

## Desktop application and machine state

| Concern | Owner | Use | Never elsewhere |
| --- | --- | --- | --- |
| Machine-wide limit on concurrent `verify.py` runs: the slot folder, slot files and stale-slot cleanup | `scripts/verify_slots.py` | `verify_slots.held_slot`, `verify_slots.slot_count` | Add a second build throttle, or read, write or delete slot files elsewhere. |
| Desktop app settings | `gpui/settings.rs` | `Settings::path`, `Settings::load`, `Settings::setup` (Settings → Setup without recovery, for the CLI and MCP) | Read or write `settings.json` elsewhere. |
| Diagnostic logging: log files, line format, levels, rotation and the panic hook | `steelgum/log.rs` | `steelgum::log::init` first in each program's `main` (`gpui/main.rs`, `Runner::run`), then `steelgum::log::error`, `warn` and `info` | Print a diagnostic with `eprintln!`, `println!` or a Bevy, `log` or `tracing` macro. Only the modules listed in `scripts/hygiene_output.py`, whose printing is a command's own output, may print; `scripts/hygiene.py` enforces this. |
| External dependencies: the registry of tools and libraries Steelgum features rely on, why each is needed, minimum versions, where each is found (Settings path, `PATH`, install locations), reading versions, install guidance per system, the launch check's states and the README's setup table | `steelgum/dependencies.rs` (with `dependencies/registry.rs`, `locate.rs`, `probe.rs`, `report.rs`, `launch.rs`) | `dependencies::check_all`, `check`, `locate` (a feature about to use a tool, such as Blender for a recipe), `needs_setup` (a tool that would not start), `renderer_unavailable`, `REGISTRY`, `LaunchCheck`, `readme_section` | Search `PATH` or install folders for an external tool, read a tool's version, write install steps, or report a bare "command not found" for a dependency elsewhere. |
| The setup check in the desktop app: the GPU renderer probe, `steelgum --check-setup`, the launch check, the problems window, Settings → Setup and the `setup.*` commands | `gpui/setup.rs` (probe, CLI, `context`), `gpui/editor/setup.rs` (with `setup/view.rs`), `gpui/editor/workspace/commands/setup.rs`; the choices live in `Settings::setup` | `setup::check`, `setup::context`, `setup::saved_overrides`, `setup::probe_renderer`, `setup::renderer_problem`, `ReviewWindow::start_setup_check` | Start a renderer to test the GPU elsewhere, or keep dependency paths or dismissals outside Settings → Setup. |
| Per-user folders: local state, configuration, home and `%LOCALAPPDATA%` | `crates/steelgum-user-folders/src/lib.rs` | `steelgum_user_folders::state`, `config`, `game_config`, `home`, `local_app_data` | Read `HOME`, `USERPROFILE`, the `XDG_*_HOME` and `XDG_*_DIR(S)` folder variables, `APPDATA`, `LOCALAPPDATA` or `STEELGUM_STATE_DIR`, or call `dirs::` or `home_dir`, elsewhere. `scripts/hygiene.py` enforces this (`user-folder-owner`). |
| Editor paths to the state and config folders | `gpui/user_dirs.rs` | `user_dirs::state`, `user_dirs::config`; test builds get a private temporary pair | Call `steelgum_user_folders` from other editor code. A test enforces this. |
| Recent projects | `gpui/editor/recent.rs` | `recent_projects`, `Project::reopen` (with the fallback to the next recent project), `Project::remember`, `forget_active_project` | Track recent projects elsewhere. |
| Showing object positions in the editor: rounded to the millimetre for display only | `gpui/editor/position_display.rs` | `position_display::position_text` for Properties, group and change summaries | Round a stored or MCP position, or format a displayed position another way. Edit fields keep the stored text. |
| Update discovery, installer handoff and the update log | `crates/steelgum-update` | `check_for_updates`, `Installation`, `log_message`, `update_log_path`, `open_update_log`, `open_release_notes` | Contact the release site or write the update log elsewhere. |
| Update prompts: when to check, the offer, release notes, the failed-install warning, their text and failure logging | `crates/steelgum-update/src/prompt.rs` (`UpdateFlow`, a state machine) | `UpdateFlow::start`, `request_check`, `check_finished`, `choose`, `install_finished`, `prompt::run_check`; each app renders `Step::Prompt` and runs `Step::Check` and `Step::Install` (`gpui/updates.rs`, `apps/door-game-bevy/src/updates.rs`) | Decide an update step, write prompt text or log an update failure in an app. |
| Asset Studio: browsing, the look being viewed, clip playback, overlays, the marked joint, clearance and thumbnails | `gpui/editor/asset_studio.rs` (with `actions.rs`, `catalog.rs`, `dress.rs`, `model_names.rs`, `playback.rs`, `thumbnails.rs`, `agent_link.rs`, `sidebar.rs`, `view.rs`) | The `panel.asset_studio` and `studio.*` commands | Add a second asset viewer or animation player, or keep a copy of the studio's look, clip or playhead state. |
| The live studio subject: a look posed on the CPU per frame, with its ground, overlays and clearance colours | `gpui/studio/live.rs` (with `live/orbit.rs` for the camera maths, `live/clip.rs`) | `LiveSubject::load`, `LiveSubject::frame`, `OrbitCamera` | Pose, skin or decorate a live frame elsewhere; strips and the live view share `Plan::decorate`. |
| Live views on the editor's GPU device: the render thread, the shared Bevy host and its painters | `gpui/viewport/bevy/worker.rs` (`Worker`, `Painter`), `gpui/viewport/bevy/host.rs` (`Host`); painters `viewport/bevy.rs` (scenes) and `viewport/bevy/studio.rs` (the Asset Studio) | `Viewport`, `StudioViewport` | Start another Bevy app on GPUI's device or another render thread for a live view. |
| Asset looks: base, layers and attachments on joints | `steelgum/look.rs` | `AssetLook`, `look::load`, `look::save`, `LookOffset::world` | Read, check or write a look file elsewhere. |
| Properties sections generated from an engine type's JSON Schema | `gpui/editor/schema_form.rs` | `SchemaForm::new`, `SchemaForm::value`, `schema_form_fields` | Hand-build form fields for an engine type that has a schema. |
| Editor colours, spacing, radii and type sizes | `gpui/ui/tokens.rs` | `crate::ui::tokens::*` | Write a colour literal in editor code. `scripts/hygiene.py` enforces this. |
| Editor icons | `gpui/ui/icon.rs` | `ui::Icon` | Call `svg()` elsewhere. `scripts/hygiene.py` enforces this. |

## Split ownership (to fix)

Each of these concerns has more than one owner today. New code uses the
first owner listed. The fix moves every caller to one owner and deletes the
other copies.

- **Edits of `materials.json`.** `steelgum/documents.rs` (`documents::edit`,
  through the registered material kind) and `steelgum/materials/edit.rs`
  (`save_material`) both validate and write the library.
- **Which files are game code.** `scripts/game_audit_scan.py`
  (`code_paths`) counts them for the game audit, and
  `steelgum/references/code.rs` (`code_files`) walks the same set for ID
  string literals. Each names the other; change both together.
- **Time-of-day lighting.** A scene's `environment` sun can follow a
  time of day (`steelgum/environment.rs`), and the manifest's
  `rendering.scenes` `day_cycle` (`steelgum/day_cycle.rs`) keyframes the
  sun, sky and ambient light by hour. `environment::resolve` is the one
  place that combines them, the cycle over the scene. The fix moves the
  cycle's keyframes into the scene's environment and its editor panel onto
  the scene, then deletes `day_cycle`.
