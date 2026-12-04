# Record identity

This page is a plan. Steps G1 to G4 are built: the `identity` module, the
project index, `file_edit::replace_many`, and the
[schema keywords](#schema-keywords) with the migration context. No project
format stores a UUID yet.

Every persisted record that other data can refer to gets a required,
immutable UUID as its identity. The readable `id` it has today, such as
`"west-wall"`, stays as a label. A person or agent can rename the label at
any time, and references keep working, because they store the UUID.

Jack decided the policy:

- Every persisted, referenceable record gets a UUID. Tools mint new ones as
  UUIDv7.
- The slug `id` stays, renameable and unique in its scope.
- References between records store the UUID.
- Tools generate UUIDs. Agents never type them.
- Tools accept a slug or a UUID and show both in their output.
- Keys are not records and get no UUID: schema and field keys such as the
  property `resistance`, choice values such as `"screen"`, settings keys,
  and runtime handles such as Bevy entities or `ActionId(usize)`.
- Existing data moves by one versioned migration with a test, including
  Groundsector.

This page applies that policy to the current data, and orders the work.

## Which records get a UUID

A record gets a UUID when all three hold:

1. It is an entry in authored project data, or a project file.
2. Other authored data or per-user state refers to it, or tools address it
   by its own `id`.
3. Its `id` is not a key. A key is a name that game code or a schema uses
   as a field name, a choice, a setting or an event key.

Game code that looks a record up by its label, such as
`scene.object("rover-start")` or `map.action("jump")`, keeps working. That
is a lookup by label in one scope, not a reference stored in data.

## Inventory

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
| Other project file (models, textures, previews, clips, audio) | `assets/` | project-relative path | material textures, preview model `asset`, clip `skeleton` and attachment `asset` | 157 files, 57 referenced (24 textures, 33 previews) / 57 | Yes, by sidecar, when first referenced |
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
| Data document entry | `data_documents[]` | `id`, project | game code and tools load it by `id` | 0 / 0 | No. A registry key. Its `path`, `folder` and `schema` stay locations |
| Registered kind | `kinds.rs` | `steelgum.NAME` | `data_documents[].kind` | n/a | No. A schema name |
| Playtest route | `playtests/*.json` | path | tools run it by path; local history | 7 / 0 | No. Nothing in the project refers to it. Its references move to UUIDs |
| Animation clip file | `*.clip.json` | path | none in data yet | 0 / 0 | Yes, inside the file, when something refers to it |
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

`rendering.editor_only_objects` applies to every scene. Groundsector's 26
labels match 28 objects, because some labels exist in two scenes. The
migration writes one UUID per matching object.

## Format

### Field name

Each record keeps `id` as its label and gains `uuid` beside it:

```json
{"id": "west-wall", "uuid": "01938a4e-7c2f-7b31-9d4e-5a6b7c8d9e0f", "center": [0, 1, 0]}
```

Keeping `id` as the label avoids renaming a field in fifteen record types,
in every document, in game code such as `object.id`, and in agent habits.
`uuid` says exactly what the field holds. The cost is that `id` is no longer
the identity. This page and the schema descriptions say so.

The alternative, `"id": "<uuid>"` with a new `"slug"` field, would make the
identity field correct by name but churn every format and every caller.
Objects already have a display `name`, so it would also leave three name-like
fields.

Tools write `uuid` directly after `id` in new records.

### String form

- The canonical RFC 9562 text form: 36 characters, lowercase hexadecimal,
  hyphens at 8-4-4-4-12. No braces, no `urn:uuid:` prefix.
- The parser accepts only that form, so text equality is identity equality
  and a search for the string finds every use.
- Accepted versions are 7, which tools mint, and 5, which the migration
  derives. The nil and max UUIDs are rejected.
- A label must not have the canonical UUID form. The current label rule
  (lowercase letters, digits, `-` and `_`) allows it, so validation adds
  that rejection. Tool input then reads a UUID-shaped string as a UUID and
  anything else as a label, with no guessing.

### References

A reference stores the UUID alone, as a string where it is a string today:

```json
{"id": "door-trigger", "uuid": "…", "behavior": {"kind": "open_door_on_enter", "target": "01938a4e-…", "lift": 2.5}}
```

Map keys that name records, such as a structure's `densities`, become UUID
keys. The JSON shape of every reference field stays the same, so schemas
change only in their format and description.

A readable label beside each reference, as in
`{"uuid": "…", "id": "west-wall"}`, was considered and rejected:

- Every reference field would change shape, from a string to an object.
- AGENTS.md forbids fallbacks, so the label could never resolve anything.
  It could only be checked for agreement, which turns every label rename
  back into an edit of every file that names the record. That is the cost
  UUIDs remove.
- Readability belongs in the tools. Every tool output, the **Changes**
  view and the semantic scene review show the label beside each UUID.

The price is a less readable raw Git diff for references. Jack confirmed
this choice (see [Decisions](#decisions)).

Where a record names both a scene and an object in it, such as a gameplay
binding or a scene exit, both fields stay. Both hold UUIDs, and validation
checks that the object belongs to that scene.

### Files

Files are referenceable records too.

- **Steelgum's versioned JSON formats** carry their identity inside the
  file, as a top-level `uuid`: scenes, `steelgum.json` (the project UUID)
  and animation clip files.
- **Every other file** gets a sidecar beside it: `color.png` has
  `color.png.uid`, which holds one line, the UUID. This covers GLB, PNG and
  WAV files, preview mesh files and game data JSON.

A sidecar is chosen over a registry in `steelgum.json` or a separate
`assets.json` because:

- Several agents add assets at the same time. Sidecars never conflict in a
  merge. A registry conflicts whenever two branches add entries next to each
  other, and UUIDv7 order puts every new entry at the end.
- `steelgum.json` is already the most edited file in Groundsector.
- Godot 4.4 moved script and shader identity into `.uid` sidecars, and
  Unity uses `.meta` sidecars, for the same reasons.

A sidecar holds only the UUID. Import settings or other per-file data, if
ever needed, get their own versioned format then. The `.uid` extension
keeps sidecars out of folder scans that look for `*.json`.

A file gets its sidecar when a tool first makes it referenceable:
**Import Asset**, a tool that sets a texture or preview model, or the
migration. A file that nothing references needs no sidecar.
`steelgum --adopt-files PATH` mints sidecars for a whole folder when a
person wants that.

Paths that tell Steelgum where to look are locations, not references, and
stay paths: `assets`, `runner.manifest`, and `data_documents[].path`,
`folder` and `schema`.

Running games still load scenes by path. The identity index (below) turns a
scene UUID into its path, and the editor still passes `--scene PATH` to a
runner.

## Validation

Validation runs project-wide, because UUIDs are unique across the whole
project and across every record type. `steelgum_validate`, `cargo dev
verify-game`, Play and every write check these rules:

- **Missing**: a record or Steelgum-format file with no `uuid` is an
  error. A referenced file with no sidecar is an error.
- **Malformed**: a `uuid` that is not canonical, is not version 5 or 7, or
  is nil or max, is an error at its JSON Pointer.
- **Duplicate**: two records with the same UUID are an error naming both
  files and pointers. A copied file and its copied sidecar fail this way.
- **Duplicate label**: two labels in one scope are an error, as today.
- **Label shape**: a label in UUID form is an error.
- **Dangling**: a reference to a UUID that no record has is an error with
  the file, pointer and reference kind. There is no lookup by label after
  that.
- **Wrong kind**: a reference to a record of another kind, such as a door
  target that is a material, is an error.
- **Orphan sidecar**: a `.uid` file whose file is missing is an error.

### Immutability

A UUID never changes after it is minted.

- Typed tools never write a `uuid` field of an existing record. A
  `steelgum_edit_document` patch whose operation replaces, removes, moves or
  copies onto a `uuid` member is rejected before anything is written. The
  kind's schema marks which members are identities.
- A created record must not bring its own UUID. The tool mints one. A
  `uuid` supplied in a create operation or a JSON patch `add` of a new record
  is rejected.
- Every typed edit compares the record UUIDs in the file before and after.
  If a record keeps its label and scope but its UUID changes, the edit is
  rejected as an identity change. The existing stale check
  (`file_edit::replace_unchanged`) still rejects edits against a changed
  file.
- Hand edits and merges bypass the tools. `steelgum_validate` with
  `against: "HEAD"` (or a named revision) compares the identity sets and
  reports each label that now has a different UUID. CI runs it against the
  merge base.

### Copies

Every copy mints new UUIDs: **Duplicate** in Objects, `duplicate_object`
and `duplicate_group` in `steelgum_edit_scene`, **Duplicate Current Scene**,
and a copied asset. References inside the copied set are remapped to the
new UUIDs. References from the copy to records outside it keep their UUIDs.
Duplicating a scene therefore gives it a new scene UUID, new object and group
UUIDs, and exits that pointed to the scene itself now point to the copy,
as they do today with paths.

## Ownership

One new module owns identity: `crates/steelgum/src/identity.rs`, with
`identity/index.rs` and `identity/files.rs`. Its register row reads:

| Concern | Owner | Use | Never elsewhere |
| --- | --- | --- | --- |
| Record UUIDs and labels: format, minting, migration IDs, resolution and file sidecars | `steelgum/identity.rs` (with `identity/index.rs`, `identity/files.rs`) | `identity::Uuid`, `Uuid::mint`, `Uuid::derive`, `Uuid::parse`, `identity::valid_label`, `Lookup::parse`, `ProjectIndex::load`, `ProjectIndex::resolve`, `files::read_sidecar`, `files::write_sidecar` | Call the `uuid` crate, parse or mint a UUID, check label characters, or read a `.uid` file. |

- `identity::Uuid` is a newtype with strict serde. Model types hold it, not
  `String`.
- `Uuid::mint()` makes a UUIDv7. `Uuid::derive(project, kind, scope,
  label)` makes the migration's UUIDv5. `scope` is `None` for a label that
  is unique in the whole project, such as a material or a file path.
- `valid_label` replaces the crate-private `valid_id` in `lib.rs`. The
  "Stable ID format" row in [Ownership](ownership.md) moves to this module.
- `ProjectIndex` lists every record with its UUID, label, kind, scope, file
  and pointer, and every reference. It is built by the typed traversal in
  `references/scan.rs`, which stays the only walker of the model.
- `references.rs` keeps finding references and label edits, and uses the
  index.

The module depends on no Bevy type, so editor, CLI, MCP and runners share
it.

## Tool changes

### Input

Every tool argument that names a record takes one string:

1. A canonical UUID is looked up by UUID. The record's kind must match the
   argument.
2. Anything else is a label, looked up in the argument's scope: a scene for
   objects and groups, the screen for buttons, the project otherwise.
3. A label that matches nothing fails with the scope it searched. A label
   that matches records in several scopes, such as `player-start` with no
   `scene`, fails and lists the candidates with their scenes and UUIDs.

`steelgum_edit_document` knows from the kind's schema which fields are
references. It resolves a label written there to the UUID before checking
and writing, so an agent can patch `/gameplay_bindings/0/object` with
`"rover-start"` and the file stores the UUID. The receipt shows both.

### Output

Every tool that reports a record gives `id` and `uuid` together. A reference
in a report gives the UUID it stores, the label it resolves to now, and the
file and pointer, as `steelgum_find_references` does today. Dry runs that
create records return provisional UUIDs, marked `"provisional": true`,
because the real call mints its own. Within one batch, new records are named
by label.

### Tools

| Tool or command | Change |
| --- | --- |
| `steelgum_scene`, `steelgum_project`, `steelgum_list_objects`, `steelgum_materials`, `steelgum_documents` | Show `uuid` beside `id`; references show the target's label |
| `steelgum_edit_scene`, `steelgum_edit_object` | Accept a label or UUID for every record argument; create and duplicate operations mint and remap; reject `uuid` in operations |
| `steelgum_edit_document` | Resolve labels in reference fields; mint `uuid` for created records; reject edits of `uuid` members |
| `steelgum_assign_material`, `steelgum_edit_material` | Accept a label or UUID; mint material and texture identities |
| `steelgum_find_references`, `steelgum --find-references` | Accept a label or UUID; report both; untyped matches search for both strings |
| `steelgum_rename_id`, `steelgum --rename-id` | Becomes a label edit (below) |
| `steelgum_validate` | Reports every identity rule; `against` compares identity with a Git revision |
| `steelgum_upgrade_project`, `steelgum --upgrade-project` (new) | Runs the format migration with `dry_run`; generic, for later format upgrades too |
| `steelgum --adopt-files PATH` (new) | Mints sidecars for files in a folder |
| `steelgum_run_playtest`, `steelgum_play` | Shot fields and route results name objects by label or UUID |
| Editor: **Add Box**, **Duplicate**, **Duplicate Current Scene**, **New Scene**, **New Screen**, **Import Asset** | Mint UUIDs and sidecars through the same engine operations |
| Editor: delete an asset | Deletes its sidecar too, and refuses while a reference names it |
| Editor: Properties | Shows the label as editable and the UUID read-only, with a copy button |

### Renames become label edits

`steelgum_rename_id` keeps its name and its `dry_run` and `expected`
arguments, and covers every record type with a UUID: objects, groups,
materials, input actions and contexts, screens, buttons and HUD labels.
Because references hold UUIDs, the edit changes one `id` field in one file.
It still:

- refuses a label already used in the scope, and a label in UUID form;
- reports untyped matches of the old label in game data and game-owned
  route fields, unchanged;
- warns when the record is a type game code commonly reads by label
  (objects, input actions, screens), because Steelgum cannot change code.

Moving a file becomes a separate operation, `steelgum_move_file` (planned),
which moves the file and its sidecar together. References need no rewrite.

## Migration

### Versions

One project-wide migration raises every format at once:

| Format | Now | After | Change |
| --- | --- | --- | --- |
| Scene | 5 | 6 | Top-level `uuid`; object and group `uuid`; members, door target, exit scene and arrival, structure density keys and bond ends, and `material` become UUIDs |
| `steelgum.json` | 1 | 2 | Project `uuid`; `uuid` on input contexts and actions, screens, buttons and HUD labels; every object, scene and file reference becomes a UUID |
| Surface materials (`steelgum.surface-materials`) | 1 | 2 | Material `uuid`; texture paths become file UUIDs |
| Animation clip | 1 | 2 | File `uuid`; `skeleton` and attachment `asset` become file UUIDs |
| Playtest route | none | 2 | A `version` field (a route without one is version 1); `scene`, `expected_trigger`, `expected_door` and `expected_transitions` become UUIDs |
| Player bindings (per user) | 1 | 2 | Entries keyed by action UUID |
| Playtest history, review flags (per user) | current | next | Entries store object UUIDs beside labels |

Loaders reject the older versions with an error that names
`steelgum --upgrade-project`. They do not upgrade in memory. A scene cannot
be upgraded alone, because the migration needs the project UUID and the
other files: `editor_only_objects`, for example, needs every scene to find
its matches. Per-user files are the exception. They upgrade on load,
because they hold no references for other files, and an unknown action is
reported as a `PlayerBindingIssue`, as today.

Every `kinds.rs` migration step receives a `MigrationContext`. Today it
holds the document's project-relative path, which is the scope of the
document's labels. The project UUID and the `ProjectIndex` of the old
labels join it so a registered kind upgrades with the same IDs as the rest
of the project. Step P1 adds both fields: no project stores a UUID until
then, and every `MigrationContext` caller would have to invent one.

### Deterministic IDs for existing records

Records that exist at migration time get a UUIDv5:

```
uuid = v5(namespace = project UUID, name = "steelgum/KIND/SCOPE/LABEL")
```

For example `steelgum/object/scenes/ground.json/door` or
`steelgum/file/assets/textures/concrete/color.png`. Objects and groups use
the kind `object`, because they share one label space.

This is chosen over minting UUIDv7 during the migration:

- Several agents work on Groundsector in parallel branches. If each branch
  runs the migration, random UUIDs would give the same record a different
  identity on each branch, and every merge would conflict on every record.
  With derived UUIDs, every branch writes the same bytes for the same
  records.
- Each file's references can be computed from labels alone, without
  reading the target file, so the migration is simple and testable.
- RFC 9562 defines version 5 and the `uuid` crate implements it. A custom
  UUIDv8 hash would add nothing here.

The project UUID must be the same on every branch before records migrate.
It is minted once as UUIDv7 and committed to `dev` by itself (see the work
plan). The migration refuses a project without it.

After the migration, tools mint only UUIDv7. Version 5 UUIDs stay valid
forever, but only the migration makes them.

### The operation

`identity::migrate(root, dry_run)`:

1. Loads every file at its old version, with the project UUID.
2. Derives a UUID for every record and every referenced file.
3. Rewrites each file at its new version with the layout-preserving JSON
   rewrite, and plans a sidecar for every referenced foreign file.
4. Validates the whole result with the rules above.
5. Writes every file in one stale-checked batch, and puts back the files
   already written if one write fails. This is the rename's existing
   multi-file write, moved to `file_edit`.

Game-owned untyped fields keep their labels and are listed in the report so
a person can see them.

### The test

`identity/migration_tests.rs` runs the migration on a fixture project that
has two scenes with the same label in each, nested groups, a structure, a
door and an exit, an editor-only label that matches two scenes, materials
with textures, input contexts and actions, screens with buttons and HUD
labels, gameplay bindings, preview models, a clip and two routes. It checks:

- the output against stored expected files, byte for byte;
- that a second run on the same input gives the same bytes (determinism);
- that a run on a copy of the project at a different path gives the same
  bytes;
- that every reference resolves to the record it named before;
- that running it on migrated files changes nothing;
- that a project without a UUID is refused.

### Groundsector

Groundsector depends on Steelgum `dev` by path, so it breaks the moment the
new loaders land. Its migration is one commit made right after the engine
merge:

1. `steelgum --upgrade-project ../groundsector --dry-run`, and review the
   report: 253 objects and groups, 3 scenes, 8 materials, 57 sidecars,
   45 actions, 5 contexts, 3 screens, 10 buttons and labels, and the
   untyped route fields left as labels.
2. Run it, then `cargo dev verify-game ../groundsector` and every playtest
   route.
3. Update the game code that reads references as labels. `campaign.rs`,
   `logic.rs`, `scene_telemetry.rs` and `playtest.rs` read door targets
   and exit arrivals and pass them to `scene.object`, which looks up
   labels. They switch to the lookup by UUID. This is a few changed lines,
   not new code. The ledger stays within its limit. Doors and scene links
   are already in the porting plan to move into Steelgum.

## Enforcement

- **Exhaustive record table.** `identity/index.rs` maps every `IdKind` to
  "has a UUID, scope" with a `match` and no wildcard. A new `IdKind` cannot
  compile without a decision.
- **Kinds declare identity.** A registered kind's schema marks its records
  with `x-steelgum-record: "KIND"` and the fields that name records with
  `x-steelgum-ref: "KIND"` (see [Schema keywords](#schema-keywords)).
  Registration fails when a marked record does not require `id` and `uuid`.
  The same keywords later let a game's own schema make its references
  typed, which retires the untyped matching for that data.
- **Hygiene.** `scripts/hygiene.py` fails when `uuid::` appears in Rust
  code outside `crates/steelgum/src/identity*`, and when a `.uid` file in
  the repository has no file beside it.
- **Fixtures.** Steelgum's own `steelgum.json`, `examples/door-game` and
  the clip fixture in `steelgum-model` validate in `verify.py`.
- **Tests per rule.** Each validation rule has a test with the error it
  names. Each copy operation has a test that the copy has new UUIDs and its
  internal references point inside the copy. Each edit path has a test that
  a `uuid` change is rejected. Label edits have a test that no other file
  changes.

### Schema keywords

Built in step G4, in `crates/steelgum/src/json_schema/identity.rs`. Any
schema `json_schema::check_schema` accepts may use them: a registered
kind's derived schema or a game's own data schema.

| Keyword | Goes on | Means |
| --- | --- | --- |
| `"x-steelgum-record": "KIND"` | An object schema that requires a string `id` and a string `uuid` | Each value is a record of KIND. `id` is its label and `uuid` its identity. |
| `"x-steelgum-ref": "KIND"` | A schema whose `type` allows `"string"`, directly or through its `$ref` | Each string value names a record of KIND. |
| `"x-steelgum-ref": "KIND"` in `propertyNames` | The key schema of a map, such as a structure's `densities` | Each key names a record of KIND. |

KIND is a record kind name: `object`, `material`, `scene`, `asset`,
`input_action`, `input_context`, `screen`, and the other `IdKind` names in
`references/kinds.rs`. `check_schema` rejects, with the schema path:

- a KIND that is not an `IdKind` name, listing the accepted names;
- a record mark on a KIND whose records do not keep their UUID in an entry
  beside their `id` (`index::kind_identity` decides). A key has no UUID. A
  scene keeps its UUID at the top of its own file, labelled by its path. A
  project file keeps it in a `.uid` sidecar. These are named only by
  references;
- a reference to a key KIND, such as `screen_action` or `game_setting`,
  because a reference stores a UUID and a key has none. References to
  `scene` and `asset` are accepted: they hold the scene file's own UUID or
  the file's sidecar UUID;
- a record schema whose `type` is not `"object"`, or that does not require
  string `id` and `uuid` fields;
- a reference on a schema that does not hold strings;
- both keywords on one schema;
- any other `x-` keyword.

A Rust kind sets the keywords with schemars:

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

A record's `uuid` field is typed `identity::Uuid`. Its schema is a string
with `format: "uuid"` and a length of 36, which the record check accepts.
Loading the value through serde runs `Uuid::parse`.

`Kind::identity_sites(value)` and `json_schema::identity::sites(schema,
value)` list every record and reference in a document with its JSON
Pointer, its role (record, reference or reference key) and its KIND. The
migration (step F6) will use them instead of per-format walks.
`ProjectIndex` does not read kind documents through `identity_sites` yet:
it is built only from the typed scan in `references/scan.rs`. Step F3
connects them, when surface materials become the first marked kind.

No engine kind is marked yet. Surface materials gain the marks with their
`uuid` field in version 2 (step F3), because a record mark requires `uuid`.

## Work plan

Steps G1 to G4 change no file format. Each one merges to `dev` by itself.
Steps F1 to F6 change formats together. They are built on an integration
branch, `identity`, each as its own reviewed commits that build and pass
their tests, and merge to `dev` together. Step M1 follows at once.

| Step | Work | Files | Needs | Parallel with |
| --- | --- | --- | --- | --- |
| G1 | `identity` module: `Uuid` newtype, strict parse and serde, `mint` (v7), `derive` (v5), `valid_label` with the UUID-shape rule, `Lookup::parse`. Add the `uuid` crate. Move the ownership row. | `Cargo.toml`, `crates/steelgum/Cargo.toml`, `crates/steelgum/src/identity.rs`, `identity/tests.rs`, `lib.rs`, `docs/ownership.md` | none | G3, G4 |
| G2 | `ProjectIndex` and resolution by label or UUID; exhaustive record table; `Reference` gains `uuid`; scan `expected_transitions` | `identity/index.rs`, `references.rs`, `references/scan.rs`, `references/kinds.rs`, `references_tests.rs` | G1 | G3, G4 |
| G3 | Move the rename's multi-file write and rollback into `file_edit::replace_many` | `file_edit.rs`, `references/rename.rs` | none | G1, G2, G4 |
| G4 | Kind identity keywords (`x-steelgum-record`, `x-steelgum-ref`) and `MigrationContext` | `kinds.rs`, `kinds/tests.rs`, `json_schema.rs`, `documents/migration_tests.rs`, `materials/kind.rs` | none | G1, G2, G3 |
| P1 | Commit a project `uuid` to Steelgum's `steelgum.json` and Groundsector's, as a manifest field the version 1 loader accepts | `project.rs`, `steelgum.json`, Groundsector `steelgum.json` | G1 | G2 to G4 |
| F1 | Scene version 6: model, validation, `Uuid` fields, scene UUID, minting in create paths | `lib.rs`, `scene_groups.rs`, `scene_structures.rs`, `scene_links.rs`, `scene_create.rs`, `compatibility/scenes.rs`, scene tests | G1, G2 | F2, F3, F4 |
| F2 | Manifest version 2: input, screens, buttons, HUD labels, gameplay bindings, rendering references | `project.rs`, `input.rs`, `project_screen.rs`, `gameplay_bindings.rs`, `rendering.rs`, `rendering/model.rs`, `project_controls.rs`, `project_tests.rs`, `input/tests.rs` | G1, G2 | F1, F3, F4 |
| F3 | Files and materials: `identity/files.rs` sidecars; materials version 2; clip version 2 | `identity/files.rs`, `materials.rs`, `materials/edit.rs`, `materials/assign.rs`, `materials/kind.rs`, `animation/file.rs`, `materials/tests.rs` | G1, G4 | F1, F2, F4 |
| F4 | Routes version 2, observed routes, playtest history, player bindings version 2, telemetry object UUID, review flags | `playtest.rs`, `playtest/observed_route.rs`, `playtest/history.rs`, `input/player.rs`, `telemetry.rs`, `apps/steelgum-gpui/src/review_flags.rs` | G1, G2 | F1, F2, F3 |
| F5 | Edit operations: copy remapping, rejecting `uuid` edits, resolving labels in reference fields, label edits in `rename_id` | `scene_ops.rs`, `scene_ops/apply.rs`, `scene_edit.rs`, `documents.rs`, `documents/check.rs`, `json_patch.rs`, `references/rename.rs`, tests | F1 to F4 | F6 |
| F6 | The migration (`identity/migrate.rs`), its test, `--upgrade-project`, `--adopt-files`; migrate Steelgum's own fixtures and test strings | `identity/migrate.rs`, `identity/migration_tests.rs`, `apps/steelgum-gpui/src/main.rs`, a new CLI module, `steelgum.json`, `examples/door-game/scenes/room.json`, `crates/steelgum-model/fixtures/column.clip.json` | F1 to F4, G3 | F5 |
| T1 | MCP and editor surfaces: input resolution, `id` plus `uuid` output, `steelgum_upgrade_project`, Properties UUID display, asset sidecars on import and delete | `apps/steelgum-gpui/src/live_bridge/*`, `editor/assets.rs`, `editor/object_rename.rs`, `editor/object_references.rs`, `editor/deletion.rs`, `docs/agent-interface.md` | F5, F6 | none |
| M1 | Groundsector migration and its game code switch to UUID lookups | Groundsector `scenes/`, `steelgum.json`, `materials.json`, `playtests/`, `assets/**.uid`, `src/campaign.rs`, `src/logic.rs`, `src/scene_telemetry.rs`, `src/playtest.rs` | F1 to F6 on `dev` | none |
| E1 | Hygiene rules, `validate --against`, CI against the merge base | `scripts/hygiene.py`, `steelgum_validate` code, CI workflow | F6 | T1, M1 |

F1 to F4 touch separate formats and can run as four sub-agents at once.
Tests in one of them that build a whole project may need fixtures from
another. Each step writes its own fixtures, and F6 brings them together.

Documentation lands with each step: `architecture.md` for the formats,
`input-actions.md` for input UUIDs and player bindings, and
`agent-interface.md` for tool input and output.

## Risks

- **Large coordinated change.** F1 to F6 cannot merge one by one without
  breaking Groundsector several times. The integration branch keeps the
  break to one moment, followed by M1.
- **Raw diffs are harder to read.** References become opaque in `git diff`.
  The editor's **Changes** view and tool outputs label them, but a person
  reading a raw diff on GitHub sees UUIDs.
- **Sidecars can be left behind.** Moving a file in a file manager or with
  `git mv` without its sidecar breaks identity. Validation reports it with
  both paths, and `steelgum_move_file` moves both.
- **Game code still reads labels.** Renaming a label that Groundsector code
  uses still breaks the game. The label edit warns, and porting game code
  into data removes the cause over time.

## Decisions

Jack answered the open questions:

1. **References store the UUID only.** Files hold no label beside a
   reference. Tools and the **Changes** view show the label.
2. **Screen buttons and HUD labels get UUIDs now**, in the same migration
   as screens, so `screens` needs no second migration.
3. **Only referenced asset files get `.uid` sidecars.**
   `steelgum --adopt-files PATH` mints sidecars for the rest when a person
   wants them.
4. **One integration branch and one migration** carry every format change
   (steps F1 to F6), followed at once by the Groundsector migration.
