# Data formats: identity and versioning

This page is a plan for how Steelgum identifies records and versions files.
Built so far:

- Steps G1 to G4: the `identity` module, the project index,
  `file_edit::replace_many`, and the [schema keywords](#schema-keywords)
  with the migration context.
- Step V1: the [file header](#file-header) check, the registry's refusal of
  older authored files, and the [history checks](#kind-history) for schema
  snapshots and migration fixtures.
- Step P1: Steelgum's `steelgum.json` carries its project `uuid`, an
  optional field the version 1 loader accepts. Groundsector's manifest
  needs the same commit before its records migrate.
- Step F1: scenes are the kind `steelgum.scene` version 7, with the
  header, the scene `uuid`, object and group UUIDs, every in-scene
  reference stored as a UUID, and each object's collision layers in
  `blocks` instead of `solid`. See [Step F1 as built](#step-f1-as-built).
- Step F2, in part: see [Step F2 as built](#step-f2-as-built).
- Step F3: `.uid` sidecars (`steelgum.file-identity` version 1) with
  `--adopt-files`, surface materials version 2 and clip files version 2.
  See [Step F3](#step-f3) for what it leaves to other steps.
- Step F4, the header part (see [Step F4 status](#step-f4-status)):
  playtest routes, run history, player bindings, review flags, desktop
  settings, recent projects, the agent activity log and the game ledger
  carry `kind` and `version`, with their history in `schemas/`.
- Step F5: edit operations under UUID identity. See
  [Step F5 as built](#step-f5-as-built).
- Step F6, in part: `kinds::upgrade_project` with `steelgum --upgrade-project`,
  `steelgum_upgrade_project` and the editor's `project.upgrade`; routes,
  player bindings and interactable actions store UUIDs; the editor layout
  kind; `cargo dev write-fixture`. See [Step F6 as built](#step-f6-as-built).

- Step X1: exchange formats carry the header as the scope `Exchange` and
  accept only their current version (Jack's decision of 2026-12-05). See
  [Exchange formats](#exchange-formats).

F1 to F6 wait together on the `formats` integration branch for
the other format steps and the Groundsector upgrade.

Asset looks (`steelgum.asset-look`), sound banks, recipes, and camera and
character profiles carry the `kind` field from version 1.
The manifest and preview models carry the header and UUIDs from version 2
(step F2); surface materials, clips and sidecars from F3. The other format
steps add both to the remaining formats, in one migration.

### Step F1 as built

The plan below called the scene step version 6. Scene version 6 shipped
first, with movers, interactables, `activate` triggers, the environment and
lights, so the identity change is version 7.

- `steelgum.scene` is registered with `Location::Scenes` (every JSON file
  under `scenes/`, and only there) and `Unheaded::VersionOnly { through: 6 }`.
  `scene_kind.rs` owns the kind, `scene_migration.rs` the step to 7,
  `scene_identity.rs` the identity rules and `scene_directory.rs` the
  lookup of a scene file by its UUID.
- Version 7 adds the header and the scene `uuid`, gives objects and groups
  a `uuid` (records of kind `object`), and stores as UUIDs: group
  `members`, door and `activate` targets, structure `densities` keys and
  `bonds` ends, `material` (a material record), and a scene exit's `scene`
  (a scene record) and `arrival` (an object in that scene). The schema
  marks each with `x-steelgum-record` or `x-steelgum-ref`. Scenes hold no
  light anchors and the environment names no records; an interactable's
  `action` stays a label (see below).
- Version 7 replaces each object's `solid` flag with a required `blocks`
  list of collision layers from the closed set `movement` (characters and
  simulated bodies collide), `camera` (camera probes stop) and
  `projectiles` (fired things and hit rays stop). `[]` blocks nothing and
  any partial list is valid, such as `["camera"]` for a ceiling the camera
  stops at while the player jumps through it. A file may list the layers in
  any order; an unknown layer, the empty string or a layer listed twice is
  refused (by serde and by the schema's `enum` and `uniqueItems`), and
  Steelgum writes them in the enum's order so diffs stay stable. The format
  owner folded this into the unshipped version 7 rather than add version 8.
  `CollisionLayer` and `CollisionLayers` in `steelgum/collision_layers.rs`
  own the set; `Logic::blocks` and `Logic::set_blocks` own the layers an
  object blocks in play.
- Every loader (`Scene::from_json`, and `Scene::draft` between batch
  operations) checks the header first, so an older scene names
  `steelgum --upgrade-project`. A draft also checks UUID shape (through
  `Uuid` deserializing), that no UUID names two records or the scene, and
  that group members resolve. The full load also refuses door targets,
  `activate` targets and structure references that name no record.
  `steelgum_validate` reports a scene or record UUID that another scene
  file repeats.
- `edit_scene`, the one writer of scene edits, refuses a result in which a
  record that keeps its label, or the scene itself, has another UUID. Undo
  and redo pass through it too.
- Every create mints a UUIDv7: **Add Box**, `create_object`,
  `create_group`, **New Scene**. Every copy mints new UUIDs and remaps
  references inside the copied set: `duplicate_object`, **Duplicate**,
  `duplicate_group` (members, targets and structure pieces) and
  **Duplicate Current Scene** (the scene, every record, and exits that led
  back to the original).
- Scene operations keep taking labels. `BehaviorInput` in
  `scene_ops/input.rs` accepts a label or UUID for a target, an exit's
  scene (path or UUID) and arrival, and `material` a label or UUID; the
  scene stores the UUID. Group and selection arguments stay labels.
- The 6 to 7 step derives every UUID: the scene from `steelgum/file/PATH`,
  objects and groups from `steelgum/object/PATH/LABEL`, materials from
  `steelgum/material/LABEL`, and an exit's scene and arrival from the
  destination's path and label. It refuses a reference to a label the scene
  does not define, as version 6 did. It replaces `"solid": true` with every
  layer, `["movement", "bodies", "camera", "projectiles"]`, and `"solid": false` with
  `[]`. An object without a true or false `solid` is left as it is, and the
  version 7 checks report it as a broken field.
- The reference scanner reports each scene file as a `scene_file` record
  with its UUID, objects and groups with their UUIDs, and each in-scene
  reference with the UUID it stores and its target's label as `id`. The
  project index therefore resolves scenes, objects and groups by UUID.
  A rename changes only the label: one field in one file.
- `scenes/room.json` was raised by running the
  migration. Test scenes are written in older versions and raised by
  `scene_fixture::upgrade` (feature `test-support`), which runs the
  registered steps with the fixture project UUID; no test scene carries a
  hand-written UUID unless it tests a malformed one.
- `json_text::rewrite` now inserts a new member after the member before it
  in the written type's order, so migrated and edited files carry `kind`
  and `version` first and `uuid` after `id`.
- The F4 fields are filled: a playtest run's `inspect_uuid`, a new review
  flag's `object_uuid`, and the runner's telemetry `object_uuid`, read once
  per scene file. The editor finds an event's object by UUID first.

#### Scene history

Before F1 the scene loader read versions 1 to 6 and an edit raised the
version when it first needed a feature. That is replaced by registry steps:
1 to 2, 2 to 3, 3 to 4, 4 to 5 and 5 to 6 change nothing but the version,
because each of those versions only added optional members; 6 to 7 is the
identity step. Each step has fixtures in `schemas/steelgum.scene/`.

The snapshots `v1.json` to `v5.json` take a smaller faithful route than
rebuilding each Rust type from Git: `v6.json` was derived from the version
6 types, and each older snapshot is `v6.json` without the members the
version 6 reader's gates (`FIRST_GROUP_VERSION` and the others, removed in
F1) refused at that version. Those gates were the only difference between
the versions, so each snapshot describes exactly what the last engine that
read the version accepted. Git history (`git log -p` on `lib.rs`) agrees:
display names and behaviors predate version 2 inside version 1, and the
environment and lights joined version 6 before it shipped.

#### Left for later steps

- An interactable's `action` became an input action UUID in F6, still in
  version 7, which had not shipped (see [Step F6 as built](#step-f6-as-built)).
- Playtest route references became UUIDs in F6, and so did the manifest's
  references to scenes, objects and preview model files (see
  [Manifest references](#manifest-references)).
- F5 (built): label resolution in `steelgum_edit_document`, a UUID in
  `steelgum_find_references` and `steelgum_rename_id`, and `uuid` beside
  `id` in the tools' output.
- The runner and Groundsector's game code still move between scenes by
  path and arrival label; M1 switches the game code to the exit's UUIDs.

### Step F2 as built

- `steelgum.project` version 2 is a registered kind at `steelgum.json`.
  It requires the header and the project `uuid`. Input contexts and
  actions, screens, screen buttons and HUD labels carry a `uuid` beside
  their `id`. A context's `parent`, an action's `context` and a button's
  `target_screen` store UUIDs. The schema marks contexts, actions and
  screens as records and those three fields as references. The manifest
  loader checks that no UUID names two records.
- Version 1 described one button with a screen's `button_label` and
  `action`. That button had no entry to hold a UUID, so the step turns it
  into a `primary` button and version 2 drops both fields.
- The step from version 1 derives each UUID from the project UUID in the
  manifest itself, so it needs no other file. It refuses a manifest
  without one and a reference to a label nothing declares. Derived names:
  `steelgum/input_context/LABEL`, `steelgum/input_action/LABEL`,
  `steelgum/screen/LABEL`, `steelgum/screen_button/SCREEN/LABEL` and
  `steelgum/hud_label/SCREEN/LABEL`, where SCREEN is the screen's label.
- A gameplay binding's `requirement` names a collision layer, with the
  scene's `CollisionLayer` vocabulary: `{"blocks": "movement"}` or
  `{"passes": "movement"}`, and no requirement takes any object. The step
  from version 1 turns `solid` into the first, `non-solid` into the
  second, drops `any` (the old default), and refuses any other value. The
  format owner folded this into the unshipped version 2 alongside the
  scene's collision layers.
- `steelgum.preview-model` version 2 adds the header and the file's
  `uuid`, derived as `steelgum/file/PATH` from the project-relative path.
  Previews are found by the new `Location::Patterns`
  (`**/*.preview.json`, `**/previews/*.json`). Their step needs the
  project UUID, which it reads through `MigrationContext::project`. The
  history checks fill the context with a fixture project UUID.
- The door game's `input.json` is folded into Steelgum's `steelgum.json`,
  which `door_game::input()` reads.
- Steelgum's `steelgum.json` and the kinds' fixtures were made by running
  the migration steps, not by hand.

Left for later steps:

- References from the manifest to scenes, scene objects and preview
  model files became UUIDs in F6, still in the unshipped version 2 (see
  [Manifest references](#manifest-references)).
- Screen buttons and HUD labels have no `IdKind`, so their schemas carry
  no record mark and the reference index does not list them.
- The reference scanner reports a stored UUID with its target's label.
  Tools mint UUIDs for records added through `steelgum_edit_document`
  from F5.

### Step F6 as built

Jack's decisions for F6: strict; references store UUIDs only; loaders
refuse older versions; versions that have not shipped may change, so F6
extends the unshipped steps of `formats` rather than adding new versions.

**The upgrade.** `kinds::upgrade_project(root, dry_run)` in
`kinds/upgrade.rs` is the one owner of upgrading a project:

1. It reads `steelgum.json` first. Its `uuid` is the namespace of every
   derived UUID; a manifest without one is refused (`NoProjectUuid`). The
   manifest is raised first, and its upgraded `data_documents` and starting
   scene drive discovery. Before anything is planned, `FileIndex::load`
   reads every `.uid` sidecar; a project with an orphan, malformed or
   duplicate sidecar is refused (`BrokenSidecars`), naming every one, so
   the sidecars the upgrade derives never rest on a partial index.
2. `kinds/upgrade/discover.rs` finds every file of a registered authored
   kind by its `Location`: fixed paths, `playtests/`, the scene files,
   `**/*.clip.json`, `**/*.preview.json`, `**/previews/*.json`, `**/*.uid`
   and `data_documents` of a declared kind. Hidden folders and the folders
   no project scan reads, such as `target`, are skipped. A file two kinds
   claim is an error.
3. Scenes are raised before every other file, and their object and group
   labels become the `LabelIndex` in `MigrationContext::labels`, which
   later steps use to find the scene a label belongs to.
4. Each older file runs its migration chain. Each result must pass
   `Kind::load` (with `NamedFiles::Skip`, since the sidecars are written
   with the upgrade), and no record UUID may repeat across the project.
5. Each file reference that names a derived UUID no sidecar holds gets
   its sidecar, written by `identity::files::create_derived` with that UUID
   (`files::needed_sidecars` finds them).
6. The sidecars are created, then every changed file is written in one
   stale-checked `file_edit::replace_many` batch. If the batch fails, the
   sidecars are removed again. A dry run returns the same report and
   writes nothing.

The report (`ProjectUpgrade`) lists each file with its kind, `from`, `to`
and `new_uuids`, the sidecars, and the count of files already current. A
second run finds nothing to do. `Kind::write_text` writes each file:
`json_text::rewrite` of the original text, with new members placed where
the kind's type writes them (`Node::ordered_like` keeps fields a partial
type such as a route does not list). It replaces
`scene_migration::write_upgraded`.

Surfaces, all calling `upgrade_project`:

- `steelgum --upgrade-project [--project PATH] [--dry-run] [--json]`
  (`gpui/upgrade_cli.rs`).
- The MCP tool `steelgum_upgrade_project` with `dry_run`; Jack approved the
  verb `upgrade` on 2026-12-05. The same day he approved `adopt`, so
  `steelgum_adopt_assets` runs F3's `files::adopt_files`.
- The editor command `project.upgrade` (**Upgrade Project Files** in the
  palette), with optional `path` and `dry_run`. Without a path it upgrades
  the project that last failed to load, or the open project, then opens
  it. When a project fails to open, the editor runs a dry run and, if older
  files are the cause, says so in the status line and names the command.

**The game ledger** stays owned by Python.
`scripts/game_ledger_versions.py` owns its header, versions and migration
steps; `scripts/game_audit_ledger.py` owns what a current ledger holds and
imports the versions from it. The audit that reads, checks and writes the
ledger is Python, so porting the format to Rust would give it a second
owner, or make every audit run go through the Steelgum binary.

The upgrade must work from an installed Steelgum, which has no checkout.
So the versions module uses the standard library alone and imports no
other script, and the binary carries it with `include_str!`. The upgrade
pipes it to `PYTHON -I - --upgrade LEDGER` on standard input: no copy is
written to disk, so there is no temporary file to clean up or to execute
while it is still open. The module prints `{from, to, ledger}` and writes
nothing, and the upgrade writes the result in the same batch. A Python
test runs the module the same way, from standard input in an empty folder,
so an import of another script fails the tests.

Upgrading a project that has a ledger needs Python 3.8 or newer. Python
is registered with the dependency owner, `steelgum::dependencies`
(`DependencyId::Python`, the `game_ledger` feature): the upgrade finds it
through `dependencies::locate`, so a path set in Settings → Setup is used,
and a missing or older Python is refused with the install steps for the
OS. The editor's launch check lists it for a project with a ledger.

**References.** The unshipped versions now store UUIDs:

- `steelgum.playtest-route` version 2: `scene`, `expected_trigger`,
  `expected_door`, `expected_transitions[]` (`from`, `to`, `exit`,
  `arrival`) and every expectation's `object` and `scene`. The step from
  version 1 derives each UUID. A transition's exit belongs to `from`, its
  arrival to `to`, and an expectation's object to its `scene`. The expected
  trigger and door, and an expectation's object without a scene, could be
  in any scene the route reaches: the step takes the start scene when it
  defines the label, otherwise the one scene that does, and refuses a label
  no scene or several scenes define. `RouteInfo`, `RouteInfo::expectations`
  and the scripted route reader take UUIDs; `playtest::RouteNames` (from
  the project index) turns them into the paths and labels a running game
  reports, in the playtest job and the runner. `steelgum_validate`,
  `steelgum_find_references` and the dangling check report a route's
  references with their UUID and the target's label.
- `steelgum.scene` version 7: an interactable's `action` is the input
  action's UUID, derived as `steelgum/input_action/LABEL` like the
  manifest's. The runtime works in action UUIDs: `Available.action`,
  `Interacted.action` and the published `interaction.available` state
  carry the UUID; `InputMap::action_by_uuid` finds the binding.
- `steelgum.player-bindings` version 2 keys entries by input action UUID
  and gives each its `bindings` and a required `mode`, `hold` or `toggle`;
  the upgrade writes `hold`.
  Per-user files have no project, so the player's game passes its project
  UUID: `PlayerBindings::load(path, project)` calls
  `kinds::per_user::load_in_project`, and the step derives each key.

**Editor layout.** The sidebar widths, two bare numbers in
`sidebar-width.json` and `properties-width.json`, are now the per-user
kind `steelgum.editor-layout` version 2 in `layout.json` (`gpui/editor/layout.rs`).
Version 1 is the two old files read together. The widths are state, not
settings, so they stay in the state folder rather than joining
`steelgum.editor-settings` in the config folder.

**Fixtures.** `cargo dev write-fixture KIND FROM` writes one step's after
fixture from what the step makes of its before fixture, keeping its
layout (`kinds::history::write_after_fixture`). It runs only when asked.
The route, scene and player-binding snapshots and fixtures in `schemas/`
were regenerated this way, and the examples by the same derivation.
`kinds::history::FIXTURE_SCENES` is the fixture project's scene labels.
Tests write routes in version 1 and raise them with `scene_fixture::route`
and `scene_fixture::route_among`.

Also in F6:

- **Scenes live only under `scenes/`** (Jack, 2026-12-05). Scene discovery
  (`Location::Scenes`, `SceneDirectory`, `scene_paths`) lists that folder
  alone and never reads the manifest. `scene_directory::require_scene_folder`
  is the one rule: `read_scene`, the scene kind's check and the manifest's
  refuse a path anywhere else, naming `steelgum --upgrade-project`. The
  upgrade finds an older project's starting scene outside `scenes/` and
  the scene files beside it, moves each to `scenes/` under the same file
  name (`moved_from` in its report), and refuses a move onto an existing
  file. Migration steps derive UUIDs from the path a file had, so a moved
  scene keeps the identity every reference derives, and no reference to
  it changes. Steelgum's own example scenes now live in `scenes/`.

#### Manifest references

Jack decided on 2026-12-05 that the manifest names scenes, scene objects
and preview model files by UUID, in the unshipped `steelgum.project`
version 2:

```json
"scene": "7790b13a-c637-5c5c-a59b-ac7bd38ca7a2",
"gameplay_bindings": [{"scene": "7790b13a-c637-5c5c-a59b-ac7bd38ca7a2",
  "role": "exit-door", "object": "56a4e247-4452-51d9-9e86-8984b2c54330",
  "requirement": {"blocks": "movement"}}],
"rendering": {
  "editor_only_objects": ["17b7fb6f-6847-53fa-b112-1e6694d1ff0b"],
  "scenes": [{"scene": "7790b13a-c637-5c5c-a59b-ac7bd38ca7a2",
    "editor_camera_start": {"anchor": "17b7fb6f-6847-53fa-b112-1e6694d1ff0b", "offset": [0, 2, 0], "yaw_degrees": 0, "pitch_degrees": 5},
    "preview_models": [{"asset": "01900000-0000-7000-8000-0000000000e1", "objects": ["56a4e247-4452-51d9-9e86-8984b2c54330"]}]}]
}
```

- **Fields.** The starting `scene`, each gameplay binding's `scene` and
  `object`, `rendering.scenes[].scene`, `rendering.editor_only_objects`,
  the enclosure grid's seven objects, the editor camera's `anchor`, and
  each preview model's `objects` and `asset`. Each is marked
  `x-steelgum-ref` (`scene`, `object` or `preview_model`), so
  `steelgum_edit_document` turns a label or path written there into the
  UUID it names. Uniqueness rules (roles per scene, one rendering profile
  per scene, editor-only and preview objects listed once, seven distinct
  grid walls) hold on the UUIDs.
- **Lookups.** `ProjectManifest::starting_scene` (through
  `SceneDirectory::starting_scene`) gives the starting scene's file and
  names the UUID when no scene under `scenes/` has it;
  `ProjectRendering::scene` takes a scene UUID; objects resolve with
  `Scene::object_by_uuid`.
- **Preview model assets resolve through the file's own UUID.** A preview
  model file stores its `uuid` at the top, so a reference to it needs no
  `.uid` sidecar. `identity::kind_files::KindFiles` indexes every file of a
  patterned kind that stores its own UUID, and `ModelBinding::asset_path`
  resolves an asset through it. The `IdKind` `preview_model` keeps its UUID
  in the file (`UuidStorage::File`), and the reference index reports each
  preview model file as a `preview_model_file` record.
- **Migration.** The step from version 1 converts each path with
  `files::derive(project, path)` and each object label with
  `derived_object(project, scene path, label)`, both from the path the
  file had before the upgrade moved it. An `editor_only_objects` label
  applied to every scene, so it becomes one UUID for each scene that
  defines it; a label no scene defines, or an object label its scene does
  not define, is refused. A preview `asset` path becomes the UUID the
  preview model's own step derives from the same path. The labels come
  from `MigrationContext::labels`, so `upgrade_project` raises the scenes
  first, then the manifest, then the other files.
- **Rename is one field in one file.** With every manifest reference a
  UUID, `rename_id` changes the record's `id` in the file that defines it
  and nothing else. A label several scenes define needs the scene or the
  record's UUID.
- Steelgum's own `playtests/` were raised by running the upgrade.

### Step F4 status

| Kind | Version | Owner | Done | Waits for |
| --- | --- | --- | --- | --- |
| `steelgum.playtest-route` | 2 | `steelgum/playtest/route.rs` | Header; `RouteInfo::parse` and `route_body` refuse other versions; scenes and objects by UUID (F6) | none |
| `steelgum.playtest-run` | 2 | `steelgum/playtest/history.rs` | Header line; optional `result.inspect_uuid` | F1: the run fills `inspect_uuid` |
| `steelgum.player-bindings` | 2 | `steelgum/input/player.rs` | Header; keyed by input action UUID (F6); each entry's `bindings` and `mode` | none |
| `steelgum.review-flags` | 2 | `gpui/review_flags.rs` | Header; optional `object_uuid` | F1: a new flag stores the object's UUID |
| `steelgum.editor-settings` | 2 | `gpui/settings.rs` | Header | none |
| `steelgum.recent-projects` | 2 | `gpui/editor/recent.rs` | Header; `last-project.json` becomes version 1 of `projects.json` | none |
| `steelgum.agent-activity` | 2 | `gpui/agent_activity.rs` | Header line; the log is one document `{kind, version, entries}` | none |
| `steelgum.game-ledger` | 3 | `scripts/game_ledger_versions.py` | Header; `load` refuses versions 1 and 2; `--upgrade-project` runs its built-in copy's `--upgrade` (F6) | none |
| Telemetry packets | 1 (`steelgum.telemetry-packet`, exchange, X1) | `steelgum/telemetry.rs` | Header on every packet; optional `object_uuid` beside `object` | F1: the runner fills it |

Notes on the plan above:

- The reference rewrites need the project UUID (P1, read through
  `MigrationContext::project`), the label index (`MigrationContext::labels`,
  F6), and record UUIDs (F1, F2). Jack chose to extend the unshipped
  version 2 steps; F6 did so for routes and player bindings.
- The agent activity kind is version 2, not 4. Version 1 is the
  headerless log in `agent-activity-v3/`. The registry needs a contiguous
  chain from version 1, and the logs of the `-v1` and `-v2` folders lack
  the session data later entries require, so a chain through them would
  fabricate it. The folder names `agent-activity-v3`, `review-flags-v1`
  and `playtest-runs-v1` stay, so existing files stay where they are.
- The editor's kinds have their Rust types in the editor, so
  `gpui/local_kinds.rs` registers them and runs their history test;
  `kinds::history::EDITOR_KINDS` names them for the engine's `schemas/`
  check. The ledger has no Rust type: `history::SCRIPT_KINDS` names it,
  `history::check_files` checks its snapshots and fixtures, and the
  Python tests run its steps.

### Step F5 as built

Edit operations under UUID identity, on `formats-f5`.

- **Document edits** (`documents::edit` and `documents::plan`, so
  `steelgum_edit_document` and its dry run) settle identity in
  `documents/identity.rs` after the patch and before the kind's checks. The
  records and references come from `json_schema::identity::unsettled_sites`,
  the walker behind `Kind::identity_sites`, run on the kind's schema with a
  reference's UUID shape and a record's required `uuid` lifted, because the
  patched document still holds labels and new records. A game data
  document's own schema may mark records and references too.
  - A new record gets a UUIDv7 after its `id`. A new record that brings a
    `uuid`, a record that keeps its label but changes or loses its `uuid`
    (an `upsert` of a whole record without it), and two records with one
    UUID (a `copy`) are refused at the record's pointer.
  - A label in a reference field resolves in the patched document when its
    schemas define records of that kind, so one patch can add a context and
    an action in it; a project file by path through `files::read`; any
    other kind through `ProjectIndex::resolve`. The value, or a map key,
    is rewritten to the UUID.
  - A patch that changes a registered document's `kind` or `version` is
    refused, naming `steelgum --upgrade-project`.
  - The receipt's `identity` lists each record `minted` and each label
    `resolved` with `pointer`, `kind`, `id` and `uuid`; a dry run marks
    minted UUIDs provisional.
- **Find and rename.** `Query.id` and `RenameRequest.from` take a label or
  a UUID (`identity::Lookup`). A search by UUID matches places that store
  the UUID exactly and places that name the label within the record's
  kind and scene (`Search::matches`); the report gives `uuid` beside `id`.
  A rename is a label edit: references that store the UUID never change,
  so a material rename, and an object rename that only scenes name, change
  one field in one file. The plan's `records` gives each relabelled
  record's UUID. The key-rewriting path is gone, because every map key that
  names a record stores its UUID.
- **Scene deletes.** `dangling_references` takes each deleted record's
  label and UUID, so a reference in another scene that stores the UUID,
  such as an exit's arrival, is reported. Before F5 the label search missed
  it once the target was gone.
- **Batch scene operations.** A batch that deletes a record and makes
  another under the same label, or empties a group and makes it again, is
  refused at the operation that makes it, in a dry run too
  (`scene_identity::check_labels_kept`, run after each operation). Decision: the new record is a
  new record with a new UUID; it never takes the old one. A later batch may
  reuse the label.
- **Tool output.** `steelgum_edit_scene` (and `steelgum_edit_object`)
  replies give `created`, `changed`, `deleted` and `emptied_groups` as
  `{id, uuid}` and the `scene_uuid`; `steelgum_scene` gives `scene_uuid`;
  `steelgum_edit_object` gives `object_uuid`; `steelgum_materials` lists
  `objects_by_material` as each material's `id` and `uuid` with its
  objects' `id` and `uuid`; `steelgum_assign_material` gives `objects` as
  `{id, uuid}` and `material_uuid`; the reference tools and their CLI give
  `uuid` beside `id`. Objects, groups, materials, input records and screens
  already carry `uuid` in their serialized form.

Integration with F6, done on `formats`:

- Playtest routes and the manifest store UUIDs (F6), so a rename leaves
  them alone: `rename_id` writes the record's label, one field in one
  file. The multi-file rewrite, `RenameScenes` and `check_shared` are gone.
- `steelgum_edit_document` resolves labels in a route's `scene`,
  `expected_trigger`, `expected_door`, transitions and expectations
  through their `x-steelgum-ref` marks. A playtest document has no
  declared kind, so `documents/identity.rs` takes the route kind by the
  document's folder, beside any kind a game declares. An object label
  resolves across the project's scenes; a label several scenes define is
  refused with the candidates, and the UUID names one.
- Scene operations take an interactable as `InteractableInput`, the same
  type with the action by label or UUID; `scene_ops/input.rs` resolves a
  label among the actions the manifest's `input` section declares.
- Player binding keys are per-user files the runner writes, not edited
  through documents, so they need no label resolution.
- `dangling_references` searches with each deleted record's UUID, which
  matches the routes' stored UUIDs.
- Left for T1: `uuid` beside the window tools' selection and capture
  object IDs (`steelgum_status`, `steelgum_list_objects`'s
  `selected_object`, `steelgum_capture`'s `object_id`).

## Decisions

Jack decided the identity policy:

- Every persisted, referenceable record gets a UUID. Tools mint new ones as
  UUIDv7.
- The slug `id` stays, renameable and unique in its scope.
- References between records store the UUID only. Files hold no label
  beside a reference; tools and the **Changes** view show it.
- Tools generate UUIDs. Agents never type them.
- Tools accept a slug or a UUID and show both in their output.
- Keys are not records and get no UUID: schema and field keys such as the
  property `resistance`, choice values such as `"screen"`, settings keys,
  and runtime handles such as Bevy entities or `ActionId(usize)`.
- Screen buttons and HUD labels get UUIDs in the same migration as screens.
- Only referenced asset files get `.uid` sidecars.
  `steelgum --adopt-files PATH` mints sidecars for the rest.
- One integration branch carries every format change.

Jack decided the versioning policy on 2026-12-04, choosing the strictest
option each time:

1. Every Steelgum-owned persisted file carries a top-level
   `"kind": "<kind id>"` and `"version": N`. A missing kind or version is an
   error. Steelgum never assumes version 1. A file from a newer Steelgum is
   an error.
2. Every kind has a committed JSON Schema snapshot per version. A test
   fails when the current schema differs from the current version's
   snapshot, so a format change without a version bump and a migration
   fails the build.
3. Every kind has a contiguous migration chain from version 1 to the
   current one. Each step has a before and an after fixture, and a test
   checks that the step makes exactly the after fixture. An idempotence
   test checks that upgrading a current file changes nothing. A missing
   step or fixture fails.
4. Loaders refuse an older authored file with an error naming
   `steelgum --upgrade-project`. Nothing upgrades authored data in memory.
   `steelgum --upgrade-project`, `steelgum_upgrade_project` and
   `project.upgrade` rewrite
   every file of a project to the current version as one Git diff.
   Per-user files are the [one exception](#per-user-files).
5. The header lands together with the UUID change: one migration and one
   Groundsector upgrade.

## File header

Every file of a registered kind is a JSON object that starts with its
header:

```json
{"kind": "steelgum.scene", "version": 6, "uuid": "…", "objects": []}
```

- `kind` is a registered kind ID: `steelgum.NAME` for engine kinds, and
  `GAME.NAME` for a game's own kinds (see [Game kinds](#game-kinds)).
  Rust names an engine kind through a `kinds::KindId` constant, which
  checks the `steelgum.NAME` form when the build evaluates it.
- `version` is a whole number from 1.
- Tools write both fields first, `kind` before `version`.
- A `.uid` sidecar is a file of kind `steelgum.file-identity` too, so it
  carries the same header. It keeps the `.uid` extension, so folder scans
  for `*.json` skip it.
- A JSON Lines file (the agent activity log) starts with a header line. A
  playtest `.run` file's first line is its header.

`kinds::FileHeader::read` reads the header at the boundary, before anything
else looks at the document. It returns a `HeaderError`, each with the JSON
Pointer of the field at fault:

| Error | Pointer | Means |
| --- | --- | --- |
| `NotAnObject` | `` | The file is not a JSON object |
| `MissingKind`, `MalformedKind` | `/kind` | No `kind`, or not a string. The message names the upgrade command, because an older Steelgum wrote such files |
| `MissingVersion`, `MalformedVersion` | `/version` | No `version`, or not a whole number from 1 |
| `UnknownKind` | `/kind` | No registry here knows the kind |
| `WrongKind` | `/kind` | The file names another kind than its location or caller expects |
| `UnexpectedKind` | `/kind` | A version that shipped without `kind` stores one |
| `Older` | `/version` | An authored file at an older version. Names `steelgum --upgrade-project` |
| `Newer` | `/version` | A file from a newer Steelgum. Asks for an update |

### Files from before the header

Every format shipped so far lacks `kind`, and some lack `version`. A
kind's `UNHEADED` constant records which of its shipped versions stored
less:

| `Unheaded` | Means |
| --- | --- |
| `None` | Every version stores the full header. New kinds use this |
| `VersionOnly { through: N }` | Versions 1 to N stored `version` but no `kind` |
| `Bare { through: N }` | Version 1 stored neither field; versions 2 to N stored `version` only |

This is a description of shipped formats, not a default. A loader still
refuses every such file, because it is older than the current version.
The record only lets the error name the file's real version, and lets the
upgrade command read it. A playtest route found in `playtests/` with no
header is version 1 because that is the only shape routes ever shipped
in, and only the upgrade command reads it.

## The kind registry

`crates/steelgum/src/kinds.rs` is the single owner of kinds, versions,
schemas, migrations and their history. Every Steelgum file format becomes a
registered kind. A kind declares:

| Constant | Means |
| --- | --- |
| `ID`, `LABEL`, `DESCRIPTION` | Stable ID and text for agents |
| `VERSION` | The current version |
| `LOCATION` | A fixed project path (`Fixed`), declared in `data_documents` (`Declared`), or files found by name with glob patterns (`Patterns`: `**/*.clip.json` for clips, `**/*.uid` for sidecars, `**/*.preview.json` and `**/previews/*.json` for preview models). Scenes and routes get theirs in their format step. Per-user files are `UserState`, and exchange files `Exchange` with the channel they travel on |
| `SCOPE` | `Authored`, `PerUser` or `Exchange` |
| `UNHEADED` | Which shipped versions stored less than the header |
| `migrations()` | One step per version from 1 to `VERSION - 1` |
| `check()` | Rules a schema cannot state |
| `named_files()` | Every project file a document reads, with its JSON Pointer, as the document stores it: a path relative to the project or to the assets folder (`FileRef::Path`), or a file UUID (`FileRef::Uuid`) that `ProjectFiles` resolves. Every kind answers, even with an empty list (clips, sidecars, per-user and exchange files name none), so `project::copy_closure` cannot miss a kind's files |

Registration fails when:

- the ID is not `steelgum.NAME`, or is registered twice;
- a migration step is repeated, points past the current version, or is
  missing for any version from 1 (the chain is contiguous);
- the type has no required `version` field, or a headed kind has no
  required `kind` field, or an unheaded current version declares one;
- `UNHEADED` lists versions outside 1 to `VERSION`;
- an exchange kind is not `Unheaded::None`, has a migration, or pairs
  `Scope::Exchange` and `Location::Exchange` with anything else;
- the derived schema uses a keyword Steelgum's checker does not validate.

Registration replaces the schemas of `kind` and `version` with constants,
so the snapshot of a version also fixes its header.

| Operation | Who calls it | Does |
| --- | --- | --- |
| `Kind::load` | Every loader: tools, the editor, the watcher, typed `kinds::load` | Accepts only the current version, then checks the schema and rules. Never upgrades |
| `Kind::require_current` | Parsers that check the header before their own deserializing, such as `MaterialLibrary::parse` | The header part of `load` |
| `Kind::stored_version` | The upgrade command, the history checks | The version a file stores, including unheaded ones |
| `Kind::upgrade` | Only the upgrade command, the history checks and `upgrade_per_user` | Runs every migration step from the stored version, writes the header, checks nothing |
| `Kind::step` | The history checks, `upgrade` | Runs one step and writes its header |
| `Kind::upgrade_per_user` | Owners of per-user files | Upgrades and checks a per-user file. Refuses an authored kind |
| `Kind::read_exchange`, `Kind::read_exchange_text`, `kinds::read_exchange` | Owners of exchange files | Accepts only the current version, checks the schema and decodes the document. Refuses a kind that is not an exchange kind |
| `KindRegistry::identify` | Readers of a file of unknown kind | Finds the kind a full header names |

### Per-user files

Per-user files (settings, recent projects, review flags, player bindings,
playtest run history, the agent activity log) keep the exception
`docs/identity.md` allowed, made strict:

- They carry `kind` and `version` like every other file, and have the same
  snapshots, migration chain and fixtures.
- Their owner loads them through `kinds::per_user::load`, or
  `per_user::load_in_project` for a file keyed by one project's records,
  such as player bindings. An older file is
  upgraded, written back at once with `file_edit`, and reported: an editor
  notice, CLI output or an MCP note. It is never kept upgraded only in
  memory.
- A newer file is an error, as everywhere.

The reason for the exception: these files live in one person's state or
config folder, outside every project. `steelgum --upgrade-project` cannot
reach them, and no Git diff reviews them, so refusing them would strand
the user with no tool to fix the file. They hold no records other files
refer to, so upgrading one changes no other file.

### Exchange files

Exchange files pass between Steelgum programs during one run and are never
kept: see [Exchange formats](#exchange-formats) for the list.

- They carry `kind` and `version` from version 1 (`Unheaded::None`). A
  game binary can be built from another Steelgum revision than the editor,
  so the header is what tells the reader.
- Their owner reads them through `Kind::read_exchange`, which accepts only
  the current version. Any other version, and a file without `kind`, is
  `HeaderError::OtherBuild`: "is steelgum.capture-results version 2, but
  this Steelgum build (0.1.1) reads only steelgum.capture-results version
  1. A different Steelgum build wrote it: rebuild both programs from the
  same Steelgum". It names the stored version, this build's crate version
  and the version it reads, and never the upgrade command, since nothing
  upgrades these files.
- They have no migrations, and `schemas/<kind>/` keeps only the snapshot
  of the current version and `example.json`. A format change raises the
  version, deletes the old snapshot and writes the new one. The schema's
  `$comment` (`kinds::header::EXCHANGE_COMMENT`) marks the kind for the
  `kind-history` hygiene rule, which reads it from the snapshot.
- Writers fill the header from the kind's constants through the owner's
  constructor (`ShotList::new`, `CaptureResults::new`,
  `PrintedReport::new`, `TelemetryPacket::line`, `GameDeclaration`'s
  default), never as hand-written JSON.

## Game kinds

Jack decided on 2026-12-05 that game-owned data documents declare a kind
in the game's own namespace and carry `version`, a schema history and
migrations like engine kinds. `crates/steelgum/src/kinds/game.rs` owns
them. A game defines a kind without Rust: `steelgum.json` (version 2)
names the game and its kinds, and the kind's schema is a committed file
in the game's own `schemas/` folder.

```json
"game": {
  "id": "groundsector",
  "kinds": [{"id": "groundsector.arsenal-catalogue", "version": 1}]
},
"data_documents": [
  {"id": "arsenal-catalogue", "label": "Arsenal catalogue",
   "path": "assets/arsenal/catalogue.json",
   "kind": "groundsector.arsenal-catalogue"}
]
```

- **Namespace.** `game.id` uses lowercase letters, digits, `-` and `_`.
  A game kind's ID is `<game id>.<NAME>`. The `steelgum` namespace belongs
  to the engine: the game ID `steelgum` and a game kind `steelgum.NAME`
  are refused.
- **Every data document names a registered kind.** `data_documents[].kind`
  is required: an engine kind whose location is `Declared` (such as
  `steelgum.sound-bank`), or a kind `game.kinds` declares. An undeclared
  kind is refused with the fix: declare it under `game.kinds` with its
  schema at `schemas/<id>/v1.json`. The game's former JSON `schema` path
  is gone, and so is a data document on the `playtests` folder.
- **Schema.** The kind's current schema is
  `schemas/<kind id>/v<version>.json` in the project: the snapshot is the
  format. Its top-level `title` and `description` are the kind's label and
  description for agents. It must state the header exactly as the registry
  writes it for engine kinds: `kind` and `version` listed in `required`,
  `"kind": {"const": "<id>", "description": "The document kind. Every
  Steelgum file names its kind."}` and `"version": {"const": 1,
  "description": "The document version. Steelgum reads only this version;
  `steelgum --upgrade-project` raises older files."}`. The registration
  error prints both values. The schema uses only the keywords Steelgum
  checks, like every kind's.
- **Header.** Every file of a game kind starts with
  `"kind": "<id>", "version": 1`. A file without it is refused with
  `needs the header "kind": "<id>", "version": 1 as its first fields. Add
  both to the file`. Game kinds never shipped without the header, so
  there is nothing for the upgrade to add.
- **Registry.** `KindRegistry::project(root, game)` builds a project's
  registry: the engine's kinds first, then the game's, each read from its
  schema. Every tool that meets a data document uses it: document reads,
  edits and plans (`documents::project_kinds`), `steelgum_documents`, the
  project watcher, validation and the project upgrade.
- **Loading.** A game reads its data through `documents::load(root, ID)`,
  which resolves the data document, refuses any version but the current
  one, and checks the schema, the same check every tool runs.
- **History.** Validation (`steelgum_validate`, `--check-project`) runs
  `kinds::history::check` on each game kind against the game's
  `schemas/` folder: the snapshots from `v1.json`, the fixtures of every
  step, and `example.json`, a current document that loads.
- **Upgrade.** `steelgum --upgrade-project` builds the registry from the
  upgraded manifest, finds every file of a game kind through its
  `data_documents` entries, and checks each with `Kind::load`. A game
  document without its header stops the upgrade with the message above.

### Migrations: deferred

A game kind stays at version 1. A migration step today is a Rust function,
and a game must not need Rust beyond its plugin's registration, so the
strict answer is data-only migrations: JSON transforms that the engine
runs, stored as files in the kind's history folder beside their fixtures.
They are not built yet, and they are a Tool request in
[Agent interface](agent-interface.md). Until then `game.kinds[].version`
above 1 is refused, and a game kind's format cannot change without
breaking its documents.

## Kind history

Each kind keeps its history in `schemas/<kind id>/`: at the repository
root for engine kinds, and in the game's project folder for game kinds:

| File | Holds |
| --- | --- |
| `v<N>.json` | The JSON Schema of version N, as the registry derived it while N was current. Never edited after it reaches `dev`; see [Frozen versions](#frozen-versions) |
| `v<N>-to-v<N+1>.before.json` | A document of version N |
| `v<N>-to-v<N+1>.after.json` | Exactly what the step to N+1 makes of it |
| `example.json` | A document of the current version |

`kinds::history::check` compares one kind with its folder. The tests in
`crates/steelgum/src/kinds/history_tests.rs` run it for every engine kind,
and project validation runs it for every game kind.

### The snapshot test

`every_engine_kind_matches_its_committed_history` fails when:

- the schema derived from the Rust type differs from `v<current>.json`. A
  format change therefore needs a new version, a migration step with
  fixtures, and a new snapshot;
- any snapshot from `v1.json` to `v<current>.json` is missing, unreadable,
  or not a schema Steelgum can check;
- `v<current + 1>.json` exists.

To snapshot a new version, run the test once with
`STEELGUM_WRITE_SCHEMAS=1`. It writes only a missing snapshot of a current
version, through `file_edit::create_new`, and never replaces a committed
one. Review the new file and commit it.

### The migration chain tests

For each step from 1 to the current version, the same test fails when:

- either fixture is missing;
- the before fixture is not of version N, or does not match `v<N>.json`;
- the after fixture does not match `v<N+1>.json`;
- `Kind::step` on the before fixture does not give the after fixture
  exactly. The failure prints what the step made.

`cargo dev write-fixture KIND FROM` writes the after fixture of the step
from version FROM as the step makes it, keeping the before fixture's
layout and key order. Review the diff before committing it.

The example must be a current document that `Kind::load` accepts: it
matches the current schema and keeps the kind's own rules, checked at a
path where the kind keeps its files, with named files skipped. And
`Kind::upgrade` must return it unchanged with no `migrated_from`. That is
the idempotence test.

A migration step sees a `MigrationContext`: the document's path and the
project UUID, which every derived UUID needs. The UUID is private: a step
reads it only through `MigrationContext::project`, which refuses a missing
one. `MigrationContext::in_project` and `MigrationContext::without_project`
build the two cases. The manifest's own step reads the `uuid` stored in the
manifest it migrates, since that file is the UUID's source. On fixtures the
path is `fixture.json` and the project is
`kinds::history::FIXTURE_PROJECT`. Per-user files have no
project UUID. The upgrade command (step F6) fills it from the manifest's
`uuid` (step P1) and adds the old label index; the identity migration's
fixtures then live in a fixture project, as [The test](#the-test) below
describes, and the per-kind fixtures hold the result for one file of that
project.

### Other checks

- `every_schemas_folder_is_a_registered_kind`: a folder in `schemas/`
  with no registered kind fails.
- `only_listed_kinds_lack_the_header_at_their_current_version`: the list
  `NOT_YET_HEADED` names the kinds whose current version predates the
  header. It has been empty since F3 raised `steelgum.surface-materials` to
  version 2. It only shrinks: the test fails if the list and the registry
  disagree.
- Hygiene rule `kind-history` (`scripts/hygiene_schemas.py`) checks every
  folder's layout without building: contiguous snapshots, both fixtures of
  every step, an example, and no stray files.
- Hygiene rule `frozen-version` (the same file) keeps every version that
  is on `dev` as `dev` has it. See [Frozen versions](#frozen-versions).

### Frozen versions

Jack decided on 2026-12-06 that a format version is frozen once it
reaches `dev`. Until then, the branch that introduces it may change its
snapshot and fixtures in place. After that, a format change needs a new
version with a migration step.

The hygiene rule `frozen-version` (`hygiene_schemas.frozen_versions`)
enforces it, so `scripts/verify.py`, `cargo dev land` and CI all run it.
The details are the coordinator's defaults of 2026-12-06, not Jack's
words:

- **On dev** means the file is in the base commit's tree. The base is
  `git merge-base HEAD dev`, or `origin/dev` when there is no local `dev`
  (as in CI, whose verify job checks out with `fetch-depth: 0`). On a
  `dev` commit the base is HEAD itself, so committed files pass.
- If neither `dev` nor `origin/dev` exists, or HEAD shares no history
  with it, the rule fails and says how to fetch it. It never skips.
- **Frozen files:** every `v<N>.json` in the base, and every step fixture
  `v<M>-to-v<N>.before.json` or `.after.json` whose target `v<N>.json` is
  in the base. Each must stay byte-identical to the base copy, compared
  as Git blobs, so the line-ending conversion of a checkout is not a
  change. Byte identity is the strictest choice: snapshots and fixtures
  are written by tools (`STEELGUM_WRITE_SCHEMAS=1`,
  `cargo dev write-fixture`), so even a reformat is an edit of a version
  other branches already rely on.
- Deleting a frozen file fails too. `example.json` is exempt, since it
  always holds the current version. New versions, steps and fixtures are
  free until they reach `dev`.
- **Exchange kinds** follow the same rule. They keep only their current
  snapshot, so a frozen snapshot may be deleted once a higher one
  replaces it, but never changed.
- The check reads the working tree, so an uncommitted edit fails as well.

A failure names every offending file in one hygiene report:

```text
frozen-version: schemas/steelgum.panel/v1.json: changed, but version 1 is already on dev and frozen. Add version 3 with a migration step instead.
frozen-version: schemas/steelgum.panel/v2.json: was deleted, but version 2 is already on dev and frozen. Restore it: git checkout 31ef7c782d2e -- schemas/steelgum.panel/v2.json
```

To fix it, restore the frozen file from `dev`
(`git checkout $(git merge-base HEAD dev) -- schemas/KIND/`), then make
the change as a new version: raise the kind's version, add the migration
step, write the new snapshot with `STEELGUM_WRITE_SCHEMAS=1`, add the
before fixture and write the after fixture with `cargo dev write-fixture`.

Game kinds follow the same rule in a game repository against its `main`.
The rule takes the root and the branch, but no game check runs it yet:
see **Tool requests** in [Agent interface](agent-interface.md).

## The upgrade command

One operation, `kinds::upgrade_project(root, dry_run)` (step F6, built;
see [Step F6 as built](#step-f6-as-built)), raises every file of a project
to its current version:

1. Find every Steelgum file by location: `steelgum.json`, `scenes/`,
   `materials.json`, `playtests/`, `*.clip.json`, `*.preview.json` and
   `previews/*.json`, `.uid` sidecars, `data_documents` entries of an
   engine kind or a game kind, and `steelgum-game-ledger.json`.
2. Read each file's stored version with `Kind::stored_version`.
3. Run the identity migration for the UUID change, then `Kind::upgrade` on
   every file that is still older.
4. Validate the whole result with `Kind::load` and the identity rules.
5. Write every changed file in one stale-checked `file_edit::replace_many`
   batch, keeping unchanged text.

The report lists each file with its kind, old and new version, and the
records that got UUIDs. A second run changes nothing.

It is reached three ways, all calling the one operation:

- `steelgum --upgrade-project PATH [--dry-run]`;
- the MCP tool `steelgum_upgrade_project` (verb `upgrade`, approved
  2026-12-05);
- the editor command `project.upgrade`, offered when a project fails to
  load because of older files.

## Recipes

`steelgum.recipe` (version 1, `Unheaded::None`, `Location::Declared`,
`Scope::Authored`) is one content step Steelgum runs in headless Blender.
`steelgum/recipe.rs` owns the format and its validation, which need no
Blender; `crates/steelgum-blender` runs it. A recipe names one step type
from the engine-owned `Step` enum, tagged by `type`, and its typed
parameters:

```json
{
  "kind": "steelgum.recipe", "version": 1,
  "label": "Supply crate blockout", "timeout_seconds": 120,
  "step": {
    "type": "blockout",
    "output": "assets/models/crate.glb",
    "materials": [{"id": "wood", "base_color": [0.32, 0.2, 0.1], "metallic": 0.0, "roughness": 0.8}],
    "parts": [
      {"id": "body", "shape": {"kind": "box", "size": [1.0, 0.6, 0.6]},
       "translation": [0.0, 0.3, 0.0], "rotation_degrees": [0.0, 0.0, 0.0],
       "material": "wood", "bevel": {"width": 0.02, "segments": 2},
       "booleans": [{"operation": "difference", "part": "handle-slot"}], "shading": "flat"},
      {"id": "handle-slot", "parent": "body", "shape": {"kind": "box", "size": [1.2, 0.06, 0.25]},
       "translation": [0.0, 0.18, 0.0], "rotation_degrees": [0.0, 0.0, 0.0],
       "material": "wood", "shading": "flat"}
    ]
  }
}
```

| Step | Reads | Writes |
| --- | --- | --- |
| `blockout` | nothing | One GLB: box, cylinder, cone, sphere and torus parts in a hierarchy, with transforms, ordered booleans (a part a boolean names is a tool and is not written), bevels and flat or smooth shading |
| `uv_unwrap` | A model | The model with one shared UV layout: `smart_project` (angle limit) or `seams` (seams on edges sharper than an angle) |
| `bake` | A model with UVs; for `high_poly`, a detailed model | PBR maps (`base_color`, `roughness`, `metallic`, `normal`, `ambient_occlusion`) from the model's own materials or the high-poly model's shape, and optionally the model using them |
| `decimate` | A model | The model with a share of its triangles |
| `lods` | A model | One model per level, each keeping fewer triangles than the one before |
| `procedural_texture` | Nothing for a tileable `plane`; a model with UVs for `mesh` | PBR maps of `camo`, `metal`, `fabric` or `rubber`, with optional `wear` (edge scuffs, scratches, dirt), at a chosen size and seed; plane maps tile seamlessly. Optionally the model using them |
| `decal` | A model with UVs; image decals' PNGs | A new base colour map with text or images laid over it, placed by UV rectangle or by a projector in model space, and the model using it |
| `render_preview` | A model | A PNG from a named view, shaded or as a white silhouette, on a transparent or flat background |

Coordinates use the glTF frame (metres, +Y up, -Z forward); colours are
linear RGB from 0 to 1. The kind's check reports, each at its JSON Pointer:
paths that are not project-relative or of the wrong type (`.glb` models,
`.png` images), an output that is also an input or written twice, a missing
input (when named files are checked), repeated or invalid part and material
IDs, unknown materials, parents and boolean parts, parent loops, a written
part under a tool part, a blockout with only tools, levels of detail that do
not shrink, a map baked twice, edge scuffs or ambient occlusion on a plane,
`high_poly` bakes of roughness or metallic, and colours outside 0 to 1.

The step scripts ship inside `crates/steelgum-blender/scripts/` and are
built into Steelgum, so a recipe version and its scripts change together.
A run passes two exchange files, written fresh in its work folder and both
headed: `steelgum.recipe-job` (the recipe, a map from each project path it
names to the absolute file to read or write, the previews folder and the
result path) and `steelgum.recipe-result` (`succeeded` with `outputs`,
`previews` and `notes`, or `failed` with `error`). Either side refuses any
version but 1.

## Inventory

Every file Steelgum owns, with its target kind. "Now" is the stored
version; "none" means the file has no `version`. Groundsector counts come
from Groundsector `365ac68`.

### Authored project files

| File | Owner | Kind ID | Now | Target | `Unheaded` | Groundsector files | Step |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `steelgum.json` | `steelgum/project.rs` | `steelgum.project` | 1 | 2 (also adds `game`; every data document names a kind) | `VersionOnly { through: 1 }` | 1 | F2, with game kinds |
| `scenes/*.json` | `steelgum/lib.rs`, `steelgum/scene_kind.rs` | `steelgum.scene` | 6 (reads 1 to 6) | 7 | `VersionOnly { through: 6 }` | 3 (two at 2, one at 5) | F1 |
| `materials.json` | `steelgum/materials.rs` | `steelgum.surface-materials` | 1 | 2 | `VersionOnly { through: 1 }` | 1 | F3 |
| `playtests/*.json` | `steelgum/playtest.rs` | `steelgum.playtest-route` | none | 2 | `Bare { through: 1 }` | 7 | F4 |
| `*.preview.json`, `previews/*.json` | `steelgum/rendering/model.rs` | `steelgum.preview-model` | none | 2 | `Bare { through: 1 }` | 33 | F2 |
| `*.clip.json` | `steelgum/animation/file.rs` | `steelgum.animation-clip` | 1 | 2 | `VersionOnly { through: 1 }` | 0 | F3 |
| `*.uid` sidecars | `steelgum/identity/files.rs` (new) | `steelgum.file-identity` | new | 1 | `None` | 24 (the referenced textures) | F3 |
| `looks/*.json` | `steelgum/look.rs` | `steelgum.asset-look` | 1 (headed) | 2 (file references become file UUIDs) | `None` | 0 | F3 |
| `data_documents` of a registered kind | that kind | its own ID | its own | its own | its own | 0 | with the kind |
| `data_documents` of a game kind | the game's `schemas/<id>/` | `GAME.NAME` | 1 | 1 | `None` | 0 (the arsenal catalogue switches next) | game kinds |
| Sound banks | the audio port | `steelgum.sound-bank` | new | 1 | `None` | 0 | lands before F1 to F4 (see the work plan) |
| Camera profiles | the camera port (`steelgum/camera.rs`) | `steelgum.camera-profile` | new | 4 (version 2 gave shoulder rigs `fallback`, and version 1 shoulder rigs upgrade to `{"kind": "pull_in"}`; version 3 gave shoulder rigs `converge_seconds` and `hide_subject_metres` and joint eyes `when_missing`, and version 2 files upgrade to 0, 0 and `error`, which keep their behaviour; version 3 also added `mount` eyes and `facing` and `eye` orbit centres, and gave orbit rigs `framing_offset`, `distance_limits_metres` and `pull_in`, which version 2 files get as 0, the distance at both ends and `none`; and gave overlay lenses `eyepiece`, which version 2 files get as `square`; version 4 gave shoulder rigs a `pivot` eye point, which version 3 files get as `{"kind": "subject"}`, and added `midpoint` and `subject_point` eyes) | `None` | 0 | born headed at version 1, with `schemas/steelgum.camera-profile/` |
| Character profiles | `steelgum/character.rs` (porting item 8) | `steelgum.character-profile` | 3 (headed) | 3 | `None` | 0 | version 2 adds tier `directions`, `controls.tier_locks` and `drains`; the step from 1 gives every tier `any` direction, no locks and no drains. Version 3 adds `look.free_look`; the step from 2 writes `none` on a free look. No format step changes it |
| Recipes | `steelgum/recipe.rs` | `steelgum.recipe` | 1 (headed) | 1 | `None` | 0 | built |
| Locomotion profiles | `steelgum/animation/locomotion.rs` (porting item 11) | `steelgum.locomotion-profile` | 1 (headed) | 1 | `None` | 0 | built |
| Rig maps | `steelgum/animation/retarget.rs` (porting item 11) | `steelgum.rig-map` | 2 (headed) | 2 | `None` | 0 | version 2 adds the `hand`, `forearm` and `finger` drivers; a version 1 map upgrades unchanged |
| Hold profiles | `steelgum/animation/hold.rs` (porting item 11) | `steelgum.hold-profile` | 1 (headed) | 1 | `None` | 0 | built |
| Hold frames | `steelgum/animation/hold.rs` (porting item 11) | `steelgum.hold-frames` | 1 (headed) | 1 | `None` | 0 | built; names each item's model |
| `steelgum-game-ledger.json` | `scripts/game_ledger_versions.py` | `steelgum.game-ledger` | 2 | 3 | `VersionOnly { through: 2 }` | 1 | F4 |
| `examples/door-game/input.json` | `examples/door-game/src/lib.rs` | none: moves into the example's `steelgum.json` `input` block and is deleted | none | removed | n/a | 0 | F2 |

Preview models and clip files are Steelgum's own JSON formats, so they
carry their identity inside the file as a top-level `uuid`, like scenes
and `steelgum.json`. Only foreign files (PNG, GLB, WAV, game data JSON)
get `.uid` sidecars. Groundsector's 57 referenced files are therefore 33
previews with an inner `uuid` and 24 textures with sidecars.

### Per-user files

| File | Owner | Kind ID | Now | Target | `Unheaded` | Step |
| --- | --- | --- | --- | --- | --- | --- |
| Player bindings | `steelgum/input/player.rs` | `steelgum.player-bindings` | 1 | 2 (keyed by action UUID, with a binding mode) | `VersionOnly { through: 1 }` | F4 |
| Playtest run history (`.run` header line) | `steelgum/playtest/history.rs` | `steelgum.playtest-run` | none | 2 (object UUIDs beside labels) | `Bare { through: 1 }` | F4 |
| Review flags | `gpui/review_flags.rs` | `steelgum.review-flags` | 1 | 2 (object UUIDs beside labels) | `VersionOnly { through: 1 }` | F4 |
| Desktop settings (`settings.json`) | `gpui/settings.rs` | `steelgum.editor-settings` | none | 2 | `Bare { through: 1 }` | F4 |
| Recent projects (`projects.json`, `last-project.json`) | `gpui/editor/recent.rs` | `steelgum.recent-projects` | none | 2 | `Bare { through: 1 }` | F4 |
| Agent activity log (`agent-activity-v3/`) | `gpui/agent_activity.rs` | `steelgum.agent-activity` | folder name only (3) | 4 (header line; the folder version folds into it) | `Bare { through: 1 }`, read from the `-v3` folder as version 3 | F4 |

### Exchange formats

These files and streams pass between Steelgum processes during one run. A
game binary can be built from another Steelgum revision than the editor, so
a mismatch is real. They are not stored, so there is nothing to migrate.

Jack decided on 2026-12-05 to give them the header as the scope
`Exchange` (step X1, built; see [Exchange files](#exchange-files)). Every
one is a registered kind at version 1 with its `schemas/` folder.

| Format | Kind ID | Owner | Writer, reader and channel | Before X1 |
| --- | --- | --- | --- | --- |
| Telemetry packets | `steelgum.telemetry-packet` | `steelgum/telemetry.rs` | Game runner to editor, one line per packet on standard error after `STEELGUM_TELEMETRY ` | No header |
| Game declaration | `steelgum.game-declaration` | `steelgum/declaration.rs` | Game runner to editor and `steelgum_verify_game`, standard output of `--describe` | `version` 1 only |
| Capture shot list | `steelgum.capture-shot-list` | `steelgum/capture/shot_list.rs` | Editor to game runner, `shots.json` in the capture folder; version 2 adds a shot's `visibility` and `focus` | `version` 1 or 2 |
| Capture results | `steelgum.capture-results` | `steelgum/capture/results.rs` | Game runner to editor, `capture-results.json` in the capture folder; version 2 adds each screenshot's `capture_frame_ms`, `warnings` and `visibility` | `version` 1 only |
| Playtest report | `steelgum.playtest-report` | `steelgum/playtest/report.rs` (`PrintedReport`) | Game runner to editor, standard output of `--playtest` | No header |
| Render job | `steelgum.render-job` | `gpui/studio/request.rs` | Editor to its own render process, `render-job.json` | No header |
| Render result | `steelgum.render-result` | `gpui/studio.rs` | Render process to editor, `render-result.json` | No header |
| Animation strip job | `steelgum.animation-strip-job` | `gpui/studio/animation.rs` | Editor to its own render process, `animation-strip-job.json` | No header |
| Recipe job | `steelgum.recipe-job` | `steelgum/recipe/exchange.rs` | Editor to a recipe step script in headless Blender (`crates/steelgum-blender/scripts/steelgum_recipe.py`), `job.json` in the run's work folder | Headed, version 1, not registered |
| Recipe result | `steelgum.recipe-result` | `steelgum/recipe/exchange.rs` | Recipe step script to editor, the job's `result` file | Headed, version 1, not registered |
| `cargo dev land` lock and queue tickets | `steelgum.land-claim` | `tools/steelgum-dev/src/land/claim.rs` | Between `cargo dev` processes, the lock and queue files | Headed, version 1; stays outside the registry |

The land claim carries `kind` and `version` because `cargo dev` processes
built from different revisions share one lock. A claim of another kind or
version is reported as unreadable and waited on, never guessed at or
removed. It belongs to the development tool, not the engine, so it stays
outside the kind registry and has no `schemas/` snapshot; the machine's
verify slot files (`scripts/verify_slots.py`) are the same kind of runtime
record.

The three studio kinds are editor kinds, registered in
`gpui/local_kinds.rs` and listed in `kinds::history::EDITOR_KINDS`. The
render process is the same executable started again, so a mismatch there
needs a rebuild between the two starts, but the rule is the same.

**Telemetry carries the header on every packet.** A packet is one JSON
line of at most 8 KiB, and a runner writes a few per tick: the scene
events of that tick and, at most every sixth tick, the HUD values. The
header adds about 50 bytes to each, which is cheap at that rate. A
session-start packet would save those bytes but make every later line
depend on one the reader might miss: the editor starts reading a game's
standard error at launch, but a reader that restarts, filters lines or
reads a log afterwards would lose the header and could not tell a packet
from another build. Every packet therefore reads on its own, the first
line of a game from another build is refused with the rebuild error, and
the editor logs that refusal once per reason instead of once per tick.
The reader checks the header with `Kind::require_current` and the
packet's own limits (`Packet::problem`) rather than the whole schema, so
the per-tick cost stays a single decode.

**The playtest report keeps its stored shape.** Playtest run history
(`steelgum.playtest-run`, per-user) stores the `Report` inside each run.
The runner prints `PrintedReport`, which is the report with the header
flattened beside its fields, and the reader keeps the `Report`, so the run
history format did not change.

**The runner capture interface is gone.** `--capture-interface` printed a
version 2 capture interface for editors that predated the game
declaration, and the editor fell back to it, and then to a version 1 shot
list in a visible window, for runners that predated the declaration. Both
fallbacks read another build's format, which X1 refuses, so the flag, its
parser, the version 1 shot list and the `steelgum_play` result fields
`interface_version` and `interface_note` were removed. The editor derives
the capture interface from the declaration, and a runner that cannot print
one is told to rebuild.

The posed geometry the editor writes for a render job (`Piece::Posed`) is
a static preview model file, read by `StaticModel::parse`, so it follows
the preview model format rather than a kind of its own.

### Not Steelgum's

- `.mcp.json` belongs to the MCP client. Groundsector's is excluded.
- Nothing a game ships as data. Game data files such as Groundsector's
  `assets/arsenal/catalogue.json` become [game kinds](#game-kinds): the
  game owns the format in its namespace, and Steelgum checks it like its own.

Groundsector has 41 files with no `version`: 7 playtest routes, 33
preview models and `.mcp.json`. All but `.mcp.json` get the header in the
migration.

## Record identity

### Which records get a UUID

A record gets a UUID when all three hold:

1. It is an entry in authored project data, or a project file.
2. Other authored data or per-user state refers to it, or tools address it
   by its own `id`.
3. Its `id` is not a key. A key is a name that game code or a schema uses
   as a field name, a choice, a setting or an event key.

Game code that looks a record up by its label, such as
`scene.object("rover-start")` or `map.action_by_label("jump")`, keeps working. That
is a lookup by label in one scope, not a reference stored in data.

### Records

Counts come from Groundsector `bedd4d7`. "Refs" counts the typed places
that name a record of the type. The reference scanner in
`crates/steelgum/src/references/scan.rs` walks the same places.

| Record | Defined in | Current ID and scope | References to it | Groundsector records / refs | UUID |
| --- | --- | --- | --- | --- | --- |
| Project | `steelgum.json` | None | None today. Its UUID is the namespace for migrated IDs | 1 / 0 | Yes |
| Scene object | scene `objects[]` | `id`, shared with groups per scene | group members, door target, exit arrival, structure densities and bonds, gameplay binding object, editor-only objects, enclosure grid walls, camera anchor, preview model objects, playtest `expected_trigger`, `expected_door`, `expected_transitions[].exit` and `.arrival` | 210 / 326 (all object and group refs) | Yes |
| Scene group | scene `groups[]` | `id`, shared with objects per scene | group members (nesting), the same manifest places as objects | 43 / in the row above | Yes |
| Scene file | `scenes/*.json` | project-relative path | starting scene, exit `scene`, gameplay binding `scene`, `rendering.scenes[].scene`, route `scene`, `expected_transitions[].from` and `.to` | 3 / 12 | Yes, inside the file |
| Surface material | `materials.json` `materials[]` | `id`, project | object `material` | 8 / 118 | Yes |
| Preview model file | `*.preview.json`, `previews/*.json` | path | preview model `asset` | 33 / 33 | Yes, inside the file |
| Other project file (models, textures, clips, audio) | `assets/` | project-relative path | material textures, clip `skeleton` and attachment `asset` | 24 referenced textures / 24 | Yes, by sidecar, when first referenced |
| Input context | `input.contexts[]` | `id`, project | context `parent`, action `context` | 5 / 47 | Yes |
| Input action | `input.actions[]` | `id`, project | per-user player bindings; planned HUD prompts and playtest steps | 45 / 0 in the project | Yes |
| Screen | `screens[]` | `id`, project | button `target_screen` | 3 / 2 | Yes |
| Screen button | `screens[].buttons[]` | `id`, per screen | Tools and the editor address it | 7 / 0 | Yes |
| HUD label | `screens[].hud_labels[]` | `id`, per screen | Tools and the editor address it | 3 / 0 | Yes |
| Screen action | `screen_actions[]` | `id`, project | screen and button `action` | 4 / 5 | No. A verb the game implements, so a choice value |
| HUD value key | `hud_labels[].binding.key` | key the game publishes | none | 0 / 1 | No. A runtime event key |
| Object property declaration | `object_properties[]` | `id`, project | keys of object and group `properties` | 4 / 56 | No. A schema field key |
| Game setting | `game_settings[]` | `id`, project | game code | 1 / 0 | No. A settings key |
| Gameplay binding | `gameplay_bindings[]` | `role`, per scene | game code reads the role | 2 / 0 | No. The role is a key. Its `scene` and `object` fields become UUID references |
| Data document entry | `data_documents[]` | `id`, project | game code and tools load it by `id` | 0 / 0 | No. A registry key. Its `path` and `folder` stay locations |
| Registered kind | `kinds.rs`, `kinds/game.rs` | `steelgum.NAME`, or `GAME.NAME` for a game kind | `data_documents[].kind`, every file's `kind` | n/a | No. A schema name |
| Playtest route | `playtests/*.json` | path | tools run it by path; local history | 7 / 0 | No. Nothing in the project refers to it. Its references move to UUIDs |
| Animation clip file | `*.clip.json` | path | none in data yet | 0 / 0 | Yes, inside the file |
| Render, day cycle and pause menu settings | `steelgum.json` | none | none | n/a | No. Settings, not records |
| Game data records (Groundsector's arsenal catalogue: 9 calibres, 15 weapons, 6 attachments and more) | game JSON | `id`, game-owned | game code, untyped | 88 / untyped | Not now. They get UUIDs when the data becomes a registered kind that declares its records |
| Playtest history, review flags | per-user state | route path, object `id` | the editor's **Inspect** and flag selection | local | No UUID of their own. New entries store the object's UUID beside its label |
| Player bindings | per-user file | keyed by action `id` | none | local | No UUID of their own. Version 2 keys entries by action UUID |
| Telemetry packets, capture shot lists | runtime | object `id` | none | runtime | No. Packets carry the object UUID beside its label |

Two gaps in today's reference scanner turn up in this inventory:

- `expected_transitions` in a playtest route is a Steelgum type
  (`RouteTransition` in `playtest.rs`), but the scanner does not report its
  scenes and objects. Groundsector's `connected-rooms` route uses it.
- Game-owned route fields, such as Groundsector's `training.standing_pieces`
  list of nine shack pieces, name objects with no type. They stay labels
  until a game registers a route schema that marks them as references.

`rendering.editor_only_objects` applied to every scene. Groundsector's 26
labels match 28 objects, because some labels exist in two scenes. The
migration writes one UUID per matching object (built in F6).

### Field name

Each record keeps `id` as its label and gains `uuid` beside it:

```json
{"id": "west-wall", "uuid": "01938a4e-7c2f-7b31-9d4e-5a6b7c8d9e0f", "center": [0, 1, 0]}
```

Keeping `id` as the label avoids renaming a field in fifteen record types,
in every document, in game code such as `object.id`, and in agent habits.
`uuid` says exactly what the field holds. The cost is that `id` is no
longer the identity; this page and the schema descriptions say so. Tools
write `uuid` directly after `id` in new records.

### String form

- The canonical RFC 9562 text form: 36 characters, lowercase hexadecimal,
  hyphens at 8-4-4-4-12. No braces, no `urn:uuid:` prefix.
- The parser accepts only that form, so text equality is identity equality
  and a search for the string finds every use.
- Accepted versions are 7, which tools mint, and 5, which the migration
  derives. The nil and max UUIDs are rejected.
- A label must not have the canonical UUID form. Tool input then reads a
  UUID-shaped string as a UUID and anything else as a label, with no
  guessing.

### References

A reference stores the UUID alone, as a string where it is a string today.
Map keys that name records, such as a structure's `densities`, become UUID
keys. The JSON shape of every reference field stays the same.

A readable label beside each reference was rejected: every reference field
would change shape, AGENTS.md forbids a fallback the label could serve, and
checking label agreement would turn every rename back into an edit of every
file. The price is a less readable raw Git diff.

Where a record names both a scene and an object in it, such as a gameplay
binding or a scene exit, both fields stay. Both hold UUIDs, and validation
checks that the object belongs to that scene.

### Files

- Steelgum's own JSON formats carry their identity inside the file as a
  top-level `uuid`: scenes, `steelgum.json` (the project UUID), clips and
  preview models.
- Every other file gets a `.uid` sidecar of kind `steelgum.file-identity`:
  `color.png` has `color.png.uid`, which holds
  `{"kind": "steelgum.file-identity", "version": 1, "uuid": "…"}`.
- `identity::project_files::ProjectFiles` is the one resolver of a file
  UUID, whichever way the file keeps it: a model binding's `asset`, a
  material's texture and a preview model's texture image all resolve
  through it. A sidecar's own `uuid` names the file beside it, never the
  sidecar.
- A preview model in a project names each texture image by file UUID,
  `{"kind": "asset", "file": "…"}`; its kind check refuses a `file` or
  `gltf` image path. A preview model Steelgum writes for one render job,
  read with `StaticModel::parse`, may still name images by path.

A sidecar may also record the file's provenance:

```json
{
  "kind": "steelgum.file-identity",
  "version": 1,
  "uuid": "01a2421a-2bcd-7f3c-b60b-49c1773f6c02",
  "provenance": {
    "source": "https://example.com/packs/brick-textures",
    "author": "Example Studio",
    "licence": "LicenseRef-Example-Store-Standard",
    "purchase": "order 10423",
    "imported": "2026-12-05"
  }
}
```

- `source`, `author`, `licence` and `imported` are required, and
  `purchase` is left out when the file was not bought. Text fields may
  not be empty. Unknown fields are refused.
- `licence` is an SPDX license expression: identifiers from the SPDX
  License List joined by `AND`, `OR` and `WITH` an exception, with
  parentheses, or `LicenseRef-` followed by letters, digits, `.` and `-`
  for a licence the list lacks, such as a store's own. The identifiers
  are checked against the list committed beside
  `identity/files/provenance.rs` (SPDX License List 3.29.0, retired
  identifiers left out), with the exact spelling the list uses.
- `imported` is a real calendar date written `YYYY-MM-DD`.
- The schema validator has no `pattern`, so the licence and date are
  checked in code whenever a sidecar loads.
- Provenance is optional, so files adopted before it existed still load.
  `steelgum_validate` warns (`no_provenance`) about each file some record
  references by UUID whose sidecar has none. Adopted files nothing
  references get no warning.
- `files::set_provenance(root, file, provenance)` writes it: it mints the
  sidecar when the file has none, otherwise it keeps the UUID and replaces
  the provenance, refusing a sidecar that changed since it was read.
  `files::provenance(root, file)` reads it.

`identity/files.rs` owns sidecars. `files::identify` reads a file's UUID
or writes its sidecar with a new UUIDv7, `files::derive` gives the
migration's UUIDv5 from the project UUID and `steelgum/file/PATH`, and
`FileIndex::load` reads every sidecar in the project, refusing an invalid
or orphaned one and two with one UUID. A sidecar loaded with named files
skipped, as the project upgrade loads it, is not checked for its file. A file never gets a sidecar when it
is a `.uid` file, hidden, or one of Steelgum's own formats: a name ending
`.clip.json` or `.preview.json`, a `.json` file in a `previews` folder, in
the top-level `scenes` or `playtests` folder, `steelgum.json`,
`materials.json`, or any JSON file whose header names a registered kind.

Sidecars are chosen over a registry in `steelgum.json` because parallel
branches adding assets never conflict on them, `steelgum.json` is already
the most edited file, and Godot 4.4 (`.uid`) and Unity (`.meta`) chose
sidecars for the same reasons.

A file gets its sidecar when a tool first makes it referenceable:
**Import Asset** (built: `steelgum_import_asset`, which also records the
file's provenance), a tool that sets a texture (built: `steelgum_edit_material`
through `save_material`), or the migration.
`steelgum --adopt-files [--project PATH] [--dry-run] [--json] FOLDER`
(built in F3, calling `files::adopt_files`) mints sidecars for a whole
folder. Its MCP tool waits for approval of the `adopt` verb.

### Asset import and provenance

Provenance lives in the `.uid` sidecar above, not in a second per-file
record. A file's identity and its origin move, copy and delete together,
and a separate `steelgum.asset-provenance` sidecar kind would double the
files a move must carry and the rules that keep them in step, so that kind
was considered and dropped.

`steelgum::assets::import::import_asset` (`steelgum_import_asset`,
`steelgum --import-asset`, the `assets.import` editor command) calls
`files::set_provenance` for every file it copies, a model's buffers and
images included, with the `imported` date the caller gives
(`YYYY-MM-DD`). The date is required on every surface and has no default,
so a sidecar never records a guessed day; the editor's import form shows
today's date for the person to keep or change. A bought file uses a
`LicenseRef-` licence, such as `LicenseRef-Fab-Standard`, with `purchase`
naming the store and the order or receipt. `steelgum::assets::set_provenance`
records or corrects the provenance of a file already in the assets folder
(`steelgum_import_asset` with `asset` in place of `file`), keeping its UUID
and reporting the provenance it replaced.

Paths that tell Steelgum where to look are locations, not references, and
stay paths: `assets`, `runner.manifest`, and `data_documents[].path`,
`folder` and `schema`. Running games still load scenes by path; the
identity index turns a scene UUID into its path.

### Validation

Validation runs project-wide, because UUIDs are unique across the whole
project and every record type. `steelgum_validate`, `cargo dev
verify-game`, Play and every write check:

- **Header**: every [header error](#file-header) above.
- **Missing**: a record or Steelgum-format file with no `uuid`, or a
  referenced file with no sidecar.
- **Malformed**: a `uuid` that is not canonical, not version 5 or 7, or
  nil or max, at its JSON Pointer.
- **Duplicate**: two records with the same UUID, naming both files and
  pointers. A copied file and its copied sidecar fail this way.
- **Duplicate label** in one scope, and **label shape**: a label in UUID
  form.
- **Dangling**: a reference to a UUID no record has, with file, pointer
  and reference kind. There is no lookup by label after that.
- **Wrong kind**: a reference to a record of another kind.
- **Orphan sidecar**: a `.uid` file whose file is missing.
- **No provenance** (a warning): a referenced file whose sidecar records
  no provenance.

### Immutability

A UUID never changes after it is minted.

- Typed tools never write a `uuid` field of an existing record. A
  `steelgum_edit_document` patch that replaces, removes, moves or copies
  onto a `uuid` member is rejected before anything is written. The kind's
  schema marks which members are identities.
- A created record must not bring its own UUID; the tool mints one.
- Every typed edit compares the record UUIDs before and after. A record
  that keeps its label and scope but changes UUID is rejected.
- `steelgum_validate` with `against: "HEAD"` (or a named revision) reports
  each label whose UUID changed through a hand edit or merge. CI runs it
  against the merge base.
- The same applies to `kind` and `version`: only the upgrade command
  writes a new version, and an edit that changes either is rejected.

### Copies

Every copy mints new UUIDs: **Duplicate** in Objects, `duplicate_object`
and `duplicate_group` in `steelgum_edit_scene`, **Duplicate Current
Scene**, and a copied asset. References inside the copied set are remapped
to the new UUIDs; references to records outside it keep theirs.

### Ownership

`crates/steelgum/src/identity.rs` (with `identity/index.rs` and, from F3,
`identity/files.rs`) owns record identity. `kinds.rs` (with
`kinds/header.rs` and `kinds/history.rs`) owns file kinds and versions.
[Ownership](ownership.md) lists their entry points.

## Tool changes

Every tool argument that names a record takes one string: a canonical UUID
is looked up by UUID and must be of the argument's kind; anything else is a
label in the argument's scope. A label that matches nothing, or several
records, fails and lists what it searched or found.
`steelgum_edit_document` resolves labels written into reference fields to
UUIDs before checking and writing. Every tool that reports a record gives
`id` and `uuid` together. Dry runs that create records return provisional
UUIDs marked `"provisional": true`.

| Tool or command | Change |
| --- | --- |
| `steelgum_scene`, `steelgum_project`, `steelgum_list_objects`, `steelgum_materials`, `steelgum_documents` | Show `uuid` beside `id`; references show the target's label; documents show `kind` and `version` |
| `steelgum_edit_scene`, `steelgum_edit_object` | Accept a label or UUID for every record argument; create and duplicate operations mint and remap; reject `uuid` in operations |
| `steelgum_edit_document` | Resolve labels in reference fields; mint `uuid` for created records; reject edits of `uuid`, `kind` and `version`; refuse older documents (built in V1) |
| `steelgum_assign_material`, `steelgum_edit_material` | Accept a label or UUID; mint material and texture identities |
| `steelgum_find_references`, `steelgum --find-references` | Accept a label or UUID; report both |
| `steelgum_rename_id`, `steelgum --rename-id` | Becomes a label edit: one `id` field in one file |
| `steelgum_validate` | Reports every header and identity rule; `against` compares identity with a Git revision |
| `steelgum --upgrade-project`, the MCP tool (name needs approval) and `project.upgrade` (new) | [The upgrade command](#the-upgrade-command) |
| `steelgum --adopt-files PATH` (new) | Mints sidecars for files in a folder |
| `steelgum_run_playtest`, `steelgum_play` | Shot fields and route results name objects by label or UUID |
| Editor: **Add Box**, **Duplicate**, **Duplicate Current Scene**, **New Scene**, **New Screen**, **Import Asset** | Mint UUIDs, headers and sidecars through the same engine operations |
| Editor: delete an asset | Deletes its sidecar too, and refuses while a reference names it |
| Editor: Properties | Shows the label as editable and the UUID read-only, with a copy button |

`steelgum_rename_id` keeps its name and arguments and still refuses a used
label or a UUID-shaped one, reports untyped matches in game data, and warns
for record types game code reads by label. Moving a file becomes
`steelgum_move_file` (planned; `move` also needs approval as a verb),
which moves the file and its sidecar together.

## Migration

### The format changes

One project-wide migration raises every authored format at once, and adds
the header to each:

| Kind | Now | After | Change |
| --- | --- | --- | --- |
| `steelgum.scene` | 6 | 7 | Header; top-level `uuid`; object and group `uuid`; members, door and `activate` targets, exit scene and arrival, structure density keys and bond ends, and `material` become UUIDs; `solid` becomes the collision layer list `blocks` (built, F1) |
| `steelgum.project` | 1 | 2 | Header; project `uuid`; `uuid` on input contexts and actions, screens, buttons and HUD labels; a required `mode` (`hold`) on every input action; a binding `requirement` of `solid` or `non-solid` becomes `{"blocks": "movement"}` or `{"passes": "movement"}`; every object, scene and file reference becomes a UUID; `game` added and every data document must name a kind (the step refuses one without) |
| `steelgum.surface-materials` | 1 | 2 | Header; material `uuid`; texture paths become file UUIDs; record and reference marks |
| `steelgum.animation-clip` | 1 | 2 | Header; file `uuid`; `skeleton` and attachment `asset` become file UUIDs |
| `steelgum.preview-model` | none | 2 | Header; file `uuid` |
| `steelgum.playtest-route` | none | 2 | Header; `scene`, `expected_trigger`, `expected_door` and `expected_transitions` become UUIDs |
| `steelgum.file-identity` | new | 1 | Sidecars for referenced foreign files |
| `steelgum.game-ledger` | 2 | 3 | Header |
| Per-user kinds | as listed | as listed | Header; upgraded on load |

A scene cannot be upgraded alone, because the identity migration needs the
project UUID and the other files: `editor_only_objects`, for example, needs
every scene to find its matches.

F1 replaced the scene loader's in-memory reading of versions 1 to 6 with
migration steps 1 to 6, each with fixtures (see
[Scene history](#scene-history)). The same holds for any other kind with
shipped versions older than its registry entry.

### Deterministic IDs for existing records

Records that exist at migration time get a UUIDv5:

```
uuid = v5(namespace = project UUID, name = "steelgum/KIND/SCOPE/LABEL")
```

For example `steelgum/object/scenes/ground.json/door` or
`steelgum/file/assets/textures/concrete/color.png`. Objects and groups use
the kind `object`, because they share one label space.

Several agents work on Groundsector in parallel branches. With derived
UUIDs every branch writes the same bytes for the same records, so merges do
not conflict, and each file's references follow from labels alone. The
project UUID must be the same on every branch before records migrate. It
is minted once as UUIDv7 and committed to `dev` by itself (step P1). The
migration refuses a project without it. After the migration, tools mint
only UUIDv7.

### The test

`identity/migration_tests.rs` runs the upgrade on a fixture project that
has two scenes with the same label in each, nested groups, a structure, a
door and an exit, an editor-only label that matches two scenes, materials
with textures, input contexts and actions, screens with buttons and HUD
labels, gameplay bindings, preview models, a clip, two routes and a
ledger. It checks:

- the output against stored expected files, byte for byte;
- that a second run gives the same bytes, and a run at another path too;
- that every reference resolves to the record it named before;
- that running it on migrated files changes nothing;
- that a project without a UUID is refused.

### Groundsector

Groundsector depends on Steelgum `dev` by path, so it breaks the moment the
new loaders land. Its upgrade is one commit made right after the engine
merge:

1. `steelgum --upgrade-project ../groundsector --dry-run`, and review the
   report: 48 files get the header (`.mcp.json` excluded); 253 objects and
   groups, 3 scenes, 8 materials, 33 previews, 24 sidecars, 45 actions,
   5 contexts, 3 screens and 10 buttons and labels get UUIDs; the untyped
   route fields stay labels.
2. Run it, then `cargo dev verify-game ../groundsector` and every playtest
   route.
3. Update the game code that reads references as labels: `campaign.rs`,
   `logic.rs`, `scene_telemetry.rs` and `playtest.rs` pass door targets
   and exit arrivals to `scene.object`. They switch to the lookup by UUID,
   a few changed lines within the ledger's limit.

## Enforcement

- **Header**: `Kind::load` refuses anything but the current version.
  `NOT_YET_HEADED` only shrinks.
- **History**: the snapshot and migration chain tests above, and hygiene's
  `kind-history`.
- **Exhaustive record table**: `identity/index.rs` maps every `IdKind` to
  "has a UUID, scope" with a `match` and no wildcard.
- **Kinds declare identity** with the schema keywords below. Registration
  fails when a marked record does not require `id` and `uuid`.
- **Hygiene**: `scripts/hygiene.py` fails when `uuid::` appears in Rust
  code outside `crates/steelgum/src/identity*`, and when a `.uid` file has
  no file beside it (step E1).
- **Fixtures**: Steelgum's own `steelgum.json`, `examples/door-game` and
  the clip fixtures in `steelgum-model` validate in `verify.py`.
- **Tests per rule**: each validation rule, each copy operation, each edit
  path that must reject a `uuid` change, and the label edit have a test.

### Schema keywords

Built in step G4, in `crates/steelgum/src/json_schema/identity.rs`. Any
schema `json_schema::check_schema` accepts may use them.

| Keyword | Goes on | Means |
| --- | --- | --- |
| `"x-steelgum-record": "KIND"` | An object schema that requires a string `id` and a string `uuid` | Each value is a record of KIND |
| `"x-steelgum-ref": "KIND"` | A schema whose `type` allows `"string"`, directly or through its `$ref` | Each string value names a record of KIND |
| `"x-steelgum-ref": "KIND"` in `propertyNames` | The key schema of a map | Each key names a record of KIND |

KIND is a record kind (`IdKind`) name: `object`, `material`, `scene`,
`asset`, `input_action`, `input_context`, `screen` and the rest in
`references/kinds.rs`. Record kinds are not file kinds: a file's `kind`
holds a registered kind ID such as `steelgum.scene`. `check_schema`
rejects an unknown KIND, a record mark on a kind that keeps no UUID beside
its `id`, a reference to a key kind, a malformed record schema, a reference
on a schema that holds no strings, both keywords on one schema, and any
other `x-` keyword.

```rust
#[derive(Serialize, Deserialize, JsonSchema)]
#[schemars(extend("x-steelgum-record" = "material"))]
struct SurfaceMaterial {
    id: String,
    uuid: Uuid,
    #[schemars(extend("x-steelgum-ref" = "asset"))]
    normal: Option<String>,
}
```

`Kind::identity_sites(value)` lists every record and reference in a
document with its JSON Pointer, role and KIND. The migration (F6) uses it
instead of per-format walks. F3 connects it to `ProjectIndex`, when surface
materials become the first marked kind.

## Work plan

Order:

1. **Done**: G1 to G4 and V1 on `dev`.
2. **Before the format steps**: the audio and scene environment ports
   (ports 4 and 5: the scene environment block and lights, the new
   `steelgum.sound-bank` kind at version 1, the audio runtime) land on
   `dev` first. The sound-bank kind is born with the full header
   (`Unheaded::None`), its `schemas/steelgum.sound-bank/` history and an
   example. The integration branch `formats` starts from that `dev`, so
   F1 changes the scene format including the environment block once.
3. The character port (porting item 8) adds the
   `steelgum.character-profile` kind at version 1 with the full header
   and its `schemas/steelgum.character-profile/` history. It changes no
   scene or manifest format: the door game's profile is a new
   `data_documents` entry, and its room's floor became solid data. The
   character gaps for Groundsector's switch raise the kind to version 2,
   with the migration step from 1 and its fixtures.
4. **P1** lands on `dev` by itself.
5. **F1 to F4** run in parallel on `formats`, then **F5** and **F6**.
6. **T1** and **M1** follow at once; **E1** and **X1** after.

Steps on `formats` build and pass their own tests, but Groundsector breaks
from F1 on, so `formats` merges to `dev` only as a whole, followed by M1.

| Step | Work | Files | Needs | Parallel with |
| --- | --- | --- | --- | --- |
| V1 (done) | File header, `Scope`, `Unheaded`, loaders refuse older versions, `upgrade_per_user`, history checks, `kind-history` hygiene, materials v1 snapshot | `kinds.rs`, `kinds/header.rs`, `kinds/history.rs`, `kinds/*_tests.rs`, `documents.rs`, `documents/rules.rs`, `documents/migration_tests.rs`, `materials.rs`, `materials/kind.rs`, `reload.rs`, `steelgum-bevy/src/live_reload.rs`, `schemas/steelgum.surface-materials/`, `scripts/hygiene_schemas.py` | G4 | done |
| P1 | Commit a project `uuid` to Steelgum's and Groundsector's `steelgum.json`, as a field the version 1 loader accepts | `project.rs`, `steelgum.json`, Groundsector `steelgum.json` | G1 | none; lands first |
| F1 (built) | Scene kind `steelgum.scene` version 7: register scenes as a kind with a folder location, header, model `Uuid` fields, scene `uuid`, minting in create paths; migration steps 1 to 6 with fixtures replacing the in-memory upgrade; snapshots v1 to v6 | `lib.rs`, `scene_groups.rs`, `scene_structures.rs`, `scene_links.rs`, `scene_create.rs`, `scene_rotation.rs`, `compatibility/scenes.rs`, scene tests, `schemas/steelgum.scene/` | P1, ports 4 and 5 | F2, F3, F4 |
| F2 | Manifest kind `steelgum.project` version 2 and preview models `steelgum.preview-model` version 2: input, screens, buttons, HUD labels, gameplay bindings, rendering references; previews with header and `uuid`; door-game `input.json` folded into its manifest | `project.rs`, `input.rs`, `project_screen.rs`, `gameplay_bindings.rs`, `rendering.rs`, `rendering/model.rs`, `project_controls.rs`, `project_tests.rs`, `input/tests.rs`, `gpui/studio/posed.rs`, `examples/door-game/src/lib.rs`, `examples/door-game/input.json`, `schemas/steelgum.project/`, `schemas/steelgum.preview-model/` | P1 | F1, F3, F4 |
| F3 | Files and materials: `identity/files.rs` with `steelgum.file-identity` sidecars; materials version 2 (removes it from `NOT_YET_HEADED`); clip version 2 | `identity/files.rs`, `identity.rs`, `materials.rs`, `materials/edit.rs`, `materials/assign.rs`, `materials/kind.rs`, `materials/tests.rs`, `animation/file.rs`, `kinds/history_tests.rs`, `crates/steelgum-model/fixtures/*.clip.json`, `schemas/steelgum.surface-materials/`, `schemas/steelgum.file-identity/`, `schemas/steelgum.animation-clip/` | P1 | F1, F2, F4 |
| F4 | Playtest and per-user files: routes version 2, observed routes, run history, player bindings version 2, telemetry object UUID, review flags, desktop settings, recent projects, agent activity log, game ledger version 3 | `playtest.rs`, `playtest/observed_route.rs`, `playtest/history.rs`, `input/player.rs`, `telemetry.rs`, `gpui/review_flags.rs`, `gpui/settings.rs`, `gpui/editor/recent.rs`, `gpui/agent_activity.rs`, `scripts/game_audit_ledger.py`, its tests, `schemas/steelgum.playtest-route/`, `schemas/steelgum.playtest-run/`, the per-user `schemas/` folders, `schemas/steelgum.game-ledger/` | P1 | F1, F2, F3 |
| F5 | Edit operations: copy remapping, rejecting `uuid`, `kind` and `version` edits, resolving labels in reference fields, label edits in `rename_id` | `scene_ops.rs`, `scene_ops/apply.rs`, `scene_edit.rs`, `documents.rs`, `documents/check.rs`, `json_patch.rs`, `references/rename.rs`, tests | F1 to F4 | F6 |
| F6 | The upgrade: `kinds::upgrade_project` with the identity migration (`identity/migrate.rs`), its fixture project test, `--upgrade-project`, `--adopt-files`; migrate Steelgum's own fixtures | `kinds/upgrade.rs`, `identity/migrate.rs`, `identity/migration_tests.rs`, `gpui/main.rs`, a new `gpui/upgrade_cli.rs`, `steelgum.json`, `scenes/room.json` | F1 to F4, G3 | F5 |
| T1 | MCP and editor surfaces: input resolution, `id` plus `uuid` output, the upgrade MCP tool (after the verb is approved) and `project.upgrade` command, Properties UUID display, asset sidecars on import and delete | `gpui/live_bridge/*`, `gpui/editor/assets.rs`, `gpui/editor/object_rename.rs`, `gpui/editor/object_references.rs`, `gpui/editor/deletion.rs`, `gpui/editor/workspace/commands/project.rs`, `docs/agent-interface.md` | F5, F6 | none |
| M1 | Groundsector upgrade and its game code switch to UUID lookups | Groundsector `scenes/`, `steelgum.json`, `materials.json`, `playtests/`, `assets/**/*.preview.json`, `assets/**/previews/*.json`, `assets/**/*.uid`, `steelgum-game-ledger.json`, `src/campaign.rs`, `src/logic.rs`, `src/scene_telemetry.rs`, `src/playtest.rs` | F1 to F6 on `dev` | none |
| E1 | Hygiene rules for `uuid::` and orphan sidecars, `validate --against`, CI against the merge base | `scripts/hygiene.py`, `steelgum_validate` code, CI workflow | F6 | T1, M1 |
| X1 (built) | Exchange formats with the header as the scope `Exchange`; the runner capture interface removed | `capture.rs`, `capture/shot_list.rs`, `capture/results.rs`, `declaration.rs`, `telemetry.rs`, `gpui/studio.rs`, `gpui/studio/animation.rs`, `kinds.rs` | F4, Jack's decision | E1 |

F1 to F4 touch separate files and can run as four sub-agents at once. Each
writes its own `schemas/` folders and test fixtures; F6 brings them
together in the fixture project. Two shared files need care:

- `kinds.rs` `register_engine_kinds`: each step adds one line for its
  kinds. The lines do not touch, so the merge is mechanical.
- `kinds/history_tests.rs` `NOT_YET_HEADED`: only F3 edits it.

Documentation lands with each step: `architecture.md` for the formats,
`input-actions.md` for input UUIDs and player bindings, and
`agent-interface.md` for tool input and output.

### Step F3

Built: `identity/files.rs` with the `steelgum.file-identity` kind,
`--adopt-files`, `steelgum.surface-materials` version 2 and
`steelgum.animation-clip` version 2, each with snapshots, a step with
fixtures and an example. Material and file records carry their UUIDs into
the reference scanner and the project index.

Left to other steps, with the reason:

- **Asset looks version 2** (file paths become file UUIDs) and the clip's
  `skeleton` and attachment `asset` as file UUIDs. An attachment asset may
  be a preview model, which keeps its UUID inside the file from F2, so the
  file lookup needs F2's preview identity first. Both land as their next
  version after F2: looks version 2, clips version 3.
- **Sound banks** stay at version 1, as the inventory says. Their event
  IDs are names game code and scene events emit and match by pattern, not
  records, so they carry no UUID. Their clip paths are file references like
  a look's and become file UUIDs in the same later version as looks.
- **Sidecars for migrated textures.** The materials step rewrites texture
  paths to `files::derive(project, path)`. The identity migration (F6) must
  write each referenced file's sidecar with that same UUID, or the upgraded
  library fails to load with "names no project file".
- **The project UUID.** Steps read it only through
  `MigrationContext::project`; F6 fills the context from the manifest's
  `uuid` (P1).
- **Minting in `steelgum_edit_document`** (done in F5): a material added
  by a document patch gets a minted `uuid`, and must not bring one.
- **File UUIDs in `steelgum_edit_document`** (done on
  `preview-model-write`): a new file of a kind whose schema requires a
  top-level `uuid` (preview models, clips) gets a minted UUIDv7 after its
  header and must not bring one, and an edit never changes or removes an
  existing file's `uuid`. Files of a kind found by name patterns are
  documents by path, and a kind's `TextLayout` keeps bulk geometry compact.
  Every kind states its `EngineKind::LAYOUT`; there is no default, so a new
  kind chooses indented or compact text on purpose.
- **The `adopt` MCP tool**: `steelgum_adopt_assets`, built in F6 after Jack
  approved the verb.

## Risks

- **Large coordinated change.** F1 to F6 cannot merge one by one without
  breaking Groundsector several times. The integration branch keeps the
  break to one moment, followed by M1.
- **Reconstructed snapshots.** Scene versions 1 to 5 predate the registry,
  so F1 rebuilds their schemas from Git history. A mistake there makes a
  fixture disagree with its schema, which the history test reports.
- **Raw diffs are harder to read.** References become opaque in `git diff`.
  Tools and the **Changes** view label them.
- **Sidecars can be left behind** by a file manager or `git mv`.
  Validation reports it with both paths, and `steelgum_move_file` moves
  both.
- **Game code still reads labels.** The label edit warns, and porting game
  code into data removes the cause over time.

## Open questions for Jack

1. **The upgrade tool's verb.** Approved 2026-12-05, with `adopt`.
2. **Scene locations.** Decided 2026-12-05: scenes live only under
   `scenes/`, and the manifest's scene, object and preview model
   references are UUIDs. See [Manifest references](#manifest-references).
3. **Exchange formats.** Decided 2026-12-05: yes. Built as step X1.
4. **Game-owned data documents.** Decided 2026-12-05: yes. Every data
   document names a registered kind, and a game's own data uses a kind in
   the game's namespace. See [Game kinds](#game-kinds).

