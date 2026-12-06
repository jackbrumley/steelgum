# Registries

This page is a plan. Step R1, the registry types, is in progress; nothing
else on it is built yet. It replaces Steelgum's
hand-kept lists of operations, editor commands, command lines, MCP tools,
owners and hygiene rules with registries: one definition per item, kept
beside the code that owns it. Tables, tool lists and documentation are
generated from the definitions and checked against them.

Jack approved the direction on 2026-12-05, taking the strictest option on
each point:

1. An operation registry, Steelgum's equivalent of the routes in Midfield
   Labs. Each engine operation declares one definition beside its owning
   code. The hand-written capability coverage table is deleted; coverage
   follows from the definitions.
2. The MCP tool list, `readOnlyHint`, the editor command palette,
   `steelgum --help` and the documentation tables are generated from the
   registry. Each has a `--check` mode that `scripts/verify.py` runs.
3. Operations, editor commands, hygiene rules and owner concerns get UUIDs.
   Document kinds keep their namespaced string IDs, such as
   `steelgum.scene`, because every file stores them.
4. [Ownership](ownership.md) and [Hygiene](hygiene.md) are generated from
   data. Every owner links to the hygiene rules that enforce it. The split
   ownership list only shrinks.
5. `steelgum --describe --json` dumps every registry. A stable-ID check
   fails when a committed UUID disappears or changes meaning, compared with
   the last commit.

Rust code refers to a UUID through a typed constant, never a raw string
with a label comment.

## Why

Today the same facts live in several places that tests keep in step after
the fact:

| List | Where | What it repeats |
| --- | --- | --- |
| Capability coverage | `gpui/capabilities/table.rs` `OPERATIONS`, checked by `gpui/editor/workspace/capability_coverage.rs` | Every operation, its owner as free text, and the names of the tools, commands and command lines that run it |
| Surfaces without an operation | `gpui/editor/workspace/capability_coverage/exemptions.rs`, `SURFACES_WITHOUT_OPERATION` | Every editor command and command line that runs no operation, by name |
| MCP tools | `gpui/live_bridge/mcp.rs`, `project_tools.rs`, `project_tools/*.rs`, `authoring_tools.rs`, `editor_tools.rs`, `mcp_supervisor` | Each tool's name, description, schema and a hand-set `readOnlyHint` |
| Available tools | [Agent interface](agent-interface.md#available-tools) | Each tool again, with whether it needs a window |
| Tool naming | [Agent interface](agent-interface.md#tool-naming) | Verbs and nouns as Markdown that a test parses |
| `cargo dev` commands | `tools/steelgum-dev/src` usage text | Read back by parsing the usage strings |
| Ownership | [Ownership](ownership.md) | Owner paths and entry points as prose; `scripts/hygiene_owners.py` repeats owner paths |
| Hygiene rules | [Hygiene](hygiene.md) and `scripts/hygiene*.py` | Each rule's ID and description, written twice |

A test can say that two lists disagree, but not which one is right. A
registry has one definition per item, so there is nothing to disagree with.

## Where definitions live

Each registry has one shape, defined once. Each item has one definition,
beside the code that implements it.

| Registry | Shape defined in | Definitions live in | ID |
| --- | --- | --- | --- |
| Operations | `steelgum/registry.rs` | the owning module, in any crate | `OperationId` (UUID) |
| Editor commands | `gpui/editor/workspace/commands.rs` | the command tables in `gpui/editor/workspace/commands/` | `CommandId` (UUID) |
| MCP tools | `gpui/live_bridge/tool.rs` | each tool group (`project_tools`, `authoring_tools`, `editor_tools`, the window tools in `mcp.rs`, and `mcp_supervisor`) | the tool name, built from the vocabulary |
| Tool vocabulary | `gpui/live_bridge/naming.rs` | the same file | the word |
| `steelgum` command lines | `gpui/cli.rs` | `cli::COMMANDS` and `live_bridge::LIVE_COMMANDS` | the flag |
| `cargo dev` command lines | `tools/steelgum-dev/src/commands.rs` | the same file | the command word |
| Document kinds | `steelgum/kinds.rs` (exists) | each kind's module, registered in `kinds::engine` and `gpui/local_kinds.rs` | the kind ID string |
| Owner concerns | `docs/registry/ownership.json` | the same file | UUID |
| Hygiene rules | `scripts/hygiene_rules.py` | the same file, beside the rule modules | UUID, plus the readable rule ID |

`steelgum/` means `crates/steelgum/src/` and `gpui/` means
`apps/steelgum-gpui/src/`, as in [Ownership](ownership.md).

Owner concerns are data, not Rust, because their owners span four Cargo
workspaces and the Python scripts. No single Rust binary links all of them.
Jack chose this on 2026-12-05: see [decision 3](#decisions).

## Identifiers

### UUIDs

Operations, editor commands, owner concerns and hygiene rules carry a
UUIDv7. The UUID is the identity. The readable name (`scene.edit`,
`panel.objects`, `staged-file-write`) is for people and may change, with a
recorded rename (see [Stable IDs](#stable-ids)).

A new UUID comes from `cargo dev mint-uuid`, which prints
`identity::Uuid::mint()`. Nobody types or derives one by hand.

`identity` owns UUIDs, so the typed IDs wrap `identity::Uuid`. Step R1 adds
one constructor there:

```rust
impl Uuid {
    /// Parse a version 7 UUID written in source. A malformed, uppercase,
    /// nil or non-version-7 UUID, or one with the wrong variant bits,
    /// fails the build, because this runs at compile time in a `const` or
    /// `static` item.
    pub const fn parse_const(text: &'static str) -> Self { /* uuid::Uuid::try_parse */ }
}
```

The label and UUID shape checks in `identity` (`valid_label` and the
canonical-form check) are `const fn`s, so the typed IDs share identity's
rules rather than copying them.

Each registry has its own ID type, so an operation ID cannot be passed
where a command ID belongs:

```rust
// steelgum/registry/ids.rs
pub struct OperationId(Uuid);
pub struct CommandId(Uuid);

impl OperationId {
    pub const fn new(text: &'static str) -> Self {
        Self(Uuid::parse_const(text))
    }

    pub const fn uuid(self) -> Uuid { self.0 }
}
```

Code names every UUID through a constant:

```rust
pub const PANEL_OBJECTS: CommandId = CommandId::new("01938a5e-7c1d-7b40-9e2f-4a6c0d8b1e23");
```

The hygiene rule `uuid-literal` fails a UUID-shaped string literal in Rust
anywhere except as the argument of an `*Id::new` in a `const` or `static`
item. Test code is exempt, because fixtures hold UUIDs. In Python, a UUID
literal may appear only as a module-level constant.

### Kind IDs

Kinds keep their string IDs. Step R1 makes them typed too:

```rust
// steelgum/kinds/id.rs, used as `kinds::KindId`
pub struct KindId(&'static str);

impl KindId {
    /// Fails the build unless the ID is `steelgum.NAME`, where NAME is a
    /// label (`identity::valid_label`).
    pub const fn new(id: &'static str) -> Self { /* const check */ }
    /// The ID as files store it.
    pub const fn as_str(self) -> &'static str { self.0 }
}

// steelgum/lib.rs, beside SCENE_VERSION
pub const SCENE_KIND: KindId = KindId::new("steelgum.scene");

// steelgum/scene_kind.rs
impl EngineKind for SceneDocument {
    const ID: KindId = crate::SCENE_KIND;
    // …
}
```

`KindId` lives in `kinds`, beside `ENGINE_NAMESPACE`, because `kinds` owns
the kind ID rule. Every `EngineKind::ID` is a `KindId` (built in R1), as
are the named kind constants (`SOUND_BANK_KIND`, `RECIPE_KIND`,
`CAMERA_PROFILE_KIND`, `CHARACTER_PROFILE_KIND`, `SCENE_KIND`). Code that
compares with or stores the text calls `as_str()`. `KindRegistry::register`
no longer checks the namespace at run time, because no unchecked ID can
reach it. A game's own kinds are declared in `steelgum.json` without a
Rust type, so they stay strings. Kind history (the snapshots in
`schemas/`) keeps kind IDs stable, so they need no UUID.

## Operations

An operation is one thing Steelgum does that a person or an agent can ask
for: read a scene, apply a scene batch, rename an ID, run a playtest. It is
the unit that capability coverage counts.

### Shape

```rust
// steelgum/registry.rs
pub struct Operation {
    pub id: OperationId,
    /// Readable name, `area.verb`, such as `scene.edit`.
    pub name: &'static str,
    /// One or two sentences for agents and the generated tables.
    pub description: &'static str,
    /// The code that owns it, from `steelgum::here!()`.
    pub owner: Owner,
    pub reads: &'static [Data],
    pub writes: &'static [Data],
    pub access: Access,
    pub needs: &'static [Need],
    pub idempotent: bool,
    /// Whether the operation can check a request and report the change
    /// without writing.
    pub dry_run: bool,
    /// Which kinds of surface must reach it.
    pub reach: Reach,
    pub docs: DocsAnchor,
    /// Earlier readable names, for the stable-ID check.
    pub renamed_from: &'static [&'static str],
}

/// The package and module of a definition. `steelgum::here!()` fills it
/// in at the definition, so it cannot drift when code moves. The macro is
/// exported at the crate root, as `#[macro_export]` requires; it expands
/// `env!("CARGO_PKG_NAME")` in the calling crate.
pub struct Owner {
    pub package: &'static str, // env!("CARGO_PKG_NAME")
    pub module: &'static str,  // module_path!()
}

/// What the operation may change. Exactly one.
pub enum Access {
    ReadOnly,
    /// Project files, with the stale check (`file_edit`).
    AuthoredWrite,
    /// Per-user state: history, flags, settings, captures.
    PerUserWrite,
}

/// What the operation needs to run. Any number.
pub enum Need {
    /// An open editor window.
    Window,
    /// Builds the game or starts another process.
    BuildOrProcess,
    /// Reaches the network.
    Network,
}

/// Data an operation reads or writes.
pub enum Data {
    Kind(KindId),
    /// Any registered kind the caller names, as `steelgum_documents` does.
    AnyKind,
    /// Files and state that are not Steelgum kinds.
    Foreign(Foreign),
}

pub enum Foreign {
    Gltf, Wav, Image, GameSource, GitStatus, WindowState, ReleaseSite,
}

pub enum Reach {
    /// MCP and a human surface (an editor command or a command line).
    Everywhere,
    /// A person only, with the reason. A decision, not a gap.
    PeopleOnly(&'static str),
}

/// A heading on a page in `docs/`, as its GitHub anchor. `new` is a
/// `const fn` that fails the build unless the page is labels separated by
/// `/` ending in `.md` and the anchor is a label without `#`. The hygiene
/// rule `docs-anchor` checks that the heading exists.
pub struct DocsAnchor { page: &'static str, anchor: &'static str }

/// A day written in source. `new` is a `const fn` that fails the build
/// for a day that does not exist or a year outside 2025 to 9999.
pub struct Date { year: u16, month: u8, day: u8 }

/// A removed item of any registry, so its ID is never reused.
pub struct Retired<Id> {
    pub id: Id,
    pub name: &'static str,
    pub on: Date,
    pub reason: &'static str,
}
```

R1 builds these types in `steelgum/registry.rs`, with the IDs in
`registry/ids.rs`, `Date` in `registry/date.rs` and `DocsAnchor` in
`registry/docs_anchor.rs`.

`Owner` holds the package and module rather than `file!()`, because
`file!()` gives paths relative to whichever workspace compiled the crate.
The hygiene scripts map a package to its folder with `cargo metadata`, and
a module path to its file.

The approved list named one "effect class" with six values. It is split
into `access` (exactly one of read-only, authored write, per-user write)
and `needs` (any of window, build or process, network), because an
operation can need a window and write per-user state at once. Jack chose
this on 2026-12-05: see [decision 2](#decisions).

### A definition

```rust
// steelgum/references.rs
pub mod operations {
    use crate::kinds::EngineKind;
    use crate::materials::MaterialLibrary;
    use crate::registry::{Access, Data, DocsAnchor, Foreign, Operation, OperationId, Reach};
    use crate::{SCENE_KIND, here};

    pub static RENAME: Operation = Operation {
        id: OperationId::new("01938a5e-0000-7000-8000-000000000000"),
        name: "references.rename",
        description: "Rename an object, group or material and every typed reference to it in one validated edit.",
        owner: here!(),
        reads: &[Data::Kind(SCENE_KIND), Data::Kind(MaterialLibrary::ID), Data::Foreign(Foreign::GameSource)],
        writes: &[Data::Kind(SCENE_KIND), Data::Kind(MaterialLibrary::ID)],
        access: Access::AuthoredWrite,
        needs: &[],
        idempotent: false,
        dry_run: true,
        reach: Reach::Everywhere,
        docs: DocsAnchor::new("agent-interface.md", "references-and-safe-renames"),
        renamed_from: &[],
    };
}

pub const OPERATIONS: &[&Operation] = &[&operations::FIND, &operations::RENAME];
```

Definitions are `static` items, so a surface can hold `&'static Operation`
and read its access directly.

### Collecting them

There is no global mutable registry and no link-time collection (such as
the `inventory` crate). Collection is explicit:

- Each owning module exports `pub const OPERATIONS: &[&Operation]`.
- Each crate has one function that joins its modules' lists:
  `steelgum::registry::operations()`, `steelgum_model::operations()`,
  `steelgum_update::operations()`.
- `gpui/registry.rs` joins the crates' functions with the desktop crate's
  own modules (`studio`, `game_capture`, `review_flags`, `live_bridge`,
  `mcp_supervisor` and the editor)
  in `registry::operations()`. This is the one complete list.

Two checks catch a definition left out of a list:

- The Rust test `registry::surfaced_operations_are_listed` fails when a
  surface runs an operation that `registry::operations()` does not return.
- The hygiene rule `registry-unlisted` scans the Rust sources for every
  `OperationId::new("…")` and `CommandId::new("…")` and fails when its UUID
  is missing from `docs/generated/registries.json`. Because `uuid-literal`
  allows a UUID only inside such a constructor, every definition is found.

## Surfaces

A surface is how someone reaches an operation: an MCP tool, an editor
command or a command line. Each surface declares, at its own definition,
which operations it runs, or why it runs none. The type requires the
field, so a surface without one does not compile.

The approved list put the surfaces on the operation at first. Operations
live in engine crates that cannot name the desktop editor's commands or
tools, so the binding sits on the surface and the registry joins the two.
`steelgum --describe --json` still lists each operation with its surfaces.
Jack chose this on 2026-12-05: see [decision 1](#decisions).

```rust
// gpui/registry.rs
pub enum Purpose {
    /// The operations this surface runs. Never empty.
    Runs(&'static [&'static Operation]),
    /// Changes only what the open window shows.
    WindowOnly(WindowOnly),
    /// Started by Steelgum itself, never by a person or agent.
    Internal(&'static str),
    /// Prints usage.
    Help,
}

/// Why a command changes no project data. Each variant carries the
/// sentence the generated coverage table shows.
pub enum WindowOnly {
    Navigation, View, PlaySession, Playback, Studio, SwitchProject, Undo, ReviewRequest,
}
```

The `WindowOnly` variants are today's reason constants in
`capability_coverage/exemptions.rs` (`NAVIGATION`, `VIEW`, `PLAY_SESSION`,
`PLAYBACK`, `STUDIO`, `SWITCH_PROJECT`, `UNDO`), plus `ReviewRequest` for
`review.save_flag`.

### MCP tools

```rust
// gpui/live_bridge/tool.rs
pub struct McpTool {
    pub name: ToolName,
    pub runs: &'static [&'static Operation],
    /// One line for the Available tools table.
    pub summary: &'static str,
    /// The client-facing description.
    pub description: &'static str,
    pub input_schema: fn() -> Value,
}

// gpui/live_bridge/authoring_tools.rs
pub static EDIT_SCENE: McpTool = McpTool {
    name: ToolName::new(Some(verbs::EDIT), Noun::Kind(IdKind::Scene)),
    runs: &[&steelgum::scene_ops::operations::APPLY],
    summary: "A batch of object and group operations against one scene revision …",
    description: "…",
    input_schema: edit_scene_schema,
};
```

Generated from the operations each tool runs:

- `readOnlyHint`: true when every operation is `Access::ReadOnly`.
- `idempotentHint`: true when every operation is idempotent.
- `openWorldHint`: true when any operation needs `Need::Network`.
- The sentence "Needs a running Steelgum window." at the end of the
  description, when any operation needs `Need::Window`.

No tool writes its own annotations. `tools/list` is built from the tool
groups' `TOOLS` lists, and dispatch looks the name up in the same lists,
so a tool cannot be listed without a handler or handled without a listing.

`ToolName` is built from typed vocabulary words (see
[Tool vocabulary](#tool-vocabulary)), so a name outside the vocabulary
does not compile.

### Editor commands

```rust
// gpui/editor/workspace/commands/table.rs
pub(in crate::editor) const PANEL_OBJECTS: CommandId = CommandId::new("…");

Command::new(
    PANEL_OBJECTS,
    "panel.objects",
    "Open Objects",
    Purpose::Runs(&[&steelgum::scene_links::operations::READ]),
    project_open,
    |view, _, _, cx| { view.open_panel(Tool::Objects, cx); Ok(()) },
)
```

- The readable name (`panel.objects`) stays the agent-facing ID for
  `steelgum_run_command`, which also accepts the UUID.
  `steelgum_list_commands` reports both.
- Editor code runs a command through its constant:
  `invoke_command(PANEL_OBJECTS, …)`. The hygiene rule
  `command-name-literal` fails a string literal equal to a registered
  command name anywhere in `gpui/` outside the command tables.
- `commands::all()` chains the tables' slices directly. The `LazyLock`
  in `commands.rs` goes.
- The command palette already lists `commands::all()`. It gains nothing
  but the shared check that the committed dump is current.

### Command lines

`cli::CliCommand` gains `purpose: Purpose`. `steelgum --live`
subcommands become rows of a `live_bridge::LIVE_COMMANDS` table, each with
its word, usage, purpose and parser, instead of a `match` in `parse_cli`.
`steelgum --help` and `steelgum --live --help` print from these tables, as
`--help` already does.

`cargo dev` is a separate binary that the desktop crate cannot link. Its
dispatch moves into a table in `tools/steelgum-dev/src/commands.rs`, each
row with its words, usage line and purpose. `cargo dev describe --json`
dumps it. `steelgum-dev` already depends on `steelgum`, so its rows name
operations such as `steelgum::verify_game::operations::VERIFY` through the
same typed statics.

## Tool vocabulary

The closed verb and noun tables move from Markdown into
`gpui/live_bridge/naming.rs`. The Markdown tables in
[Tool naming](agent-interface.md#tool-naming) become generated output.

```rust
pub struct Word {
    pub word: &'static str,
    pub meaning: &'static str,
    /// The date Jack approved the word.
    pub approved: Date,
}

pub mod verbs {
    pub static EDIT: Word = Word {
        word: "edit",
        meaning: "Change or create project data, validated, with a stale check",
        approved: Date::new(2026, 12, 4),
    };
}

pub mod nouns { /* ANIMATION_STRIP, COMMAND, DOCUMENT, … */ }

/// Words no name may start with, and the word to use instead.
pub static NOT_VERBS: &[(&str, &str)] = &[("add", "edit"), /* … */];

pub enum Noun {
    Word(&'static Word),
    /// An ID kind the identity index registers.
    Kind(IdKind),
    /// Either of the above, returning many: adds `s`.
    Many(&'static Noun),
}

pub struct ToolName {
    pub verb: Option<&'static Word>,
    pub noun: Option<Noun>,
}
```

- A tool name is `steelgum_`, the verb, then the noun, as now. The type
  only accepts a `Word` from `verbs` or `nouns` and an `IdKind`, so an
  unapproved word does not compile.
- `approved` is a required field, so a word cannot exist without a date.
  Adding a word still needs Jack's explicit approval; agents ask.
- The hygiene rule `tool-vocabulary` fails a verb or noun that no tool
  uses, a noun that is also an `IdKind`, a word in both `NOT_VERBS` and a
  table, a name that starts with a `NOT_VERBS` word, a write tool with no
  verb, and a name over 64 characters with the client's
  `mcp__steelgum__` prefix.
- `steelgum_server` keeps its exemption from the verb rule, now a field
  on the tool (`naming_exemption: Some(reason)`) rather than a separate
  list, and `tool-vocabulary` fails it when the exemption is no longer
  needed.
- Editor command names (`area.name`) stay outside the vocabulary for now.

## Owner concerns

`docs/registry/ownership.json` holds every concern of
[Ownership](ownership.md):

```json
{
  "version": 1,
  "groups": [
    {"key": "authored-project-data", "title": "Authored project data"}
  ],
  "concerns": [
    {
      "uuid": "01938a5e-…",
      "group": "authored-project-data",
      "concern": "Writing authored files: stale-checked atomic replacement, …",
      "owners": [
        {"path": "crates/steelgum/src/file_edit.rs"}
      ],
      "use": ["file_edit::replace_unchanged", "file_edit::replace_many", "file_edit::create_new"],
      "never": "Replace or create an authored file with `fs::write` …",
      "tests": [],
      "review_only": null
    }
  ],
  "retired": []
}
```

- `owners` has one entry per owner. A concern with two or more owners is a
  split, and its first owner is the one new code uses. The split list of
  today's page becomes these concerns, with `split_fix` holding the
  sentence on how the split ends.
- Hygiene rules name the concerns they enforce (below). `tests` names Rust
  tests that enforce the concern, such as `kinds::history_tests`.
- `review_only` holds the reason when neither a rule nor a test can
  enforce the concern, such as "Semantic scene comparison".

## Hygiene rules

`scripts/hygiene_rules.py` declares every rule, beside the modules that
implement them:

```python
STAGED_FILE_WRITE = Rule(
    uuid=STAGED_FILE_WRITE_ID,         # a module-level UUID constant
    id="staged-file-write",
    catches="A temporary file published with `.persist(` …",
    fix="Write an authored file through `steelgum::file_edit` …",
    ledgered=False,
    enforces=(concerns.FILE_WRITES, concerns.LOCAL_STATE_WRITES),
    renamed_from=(),
)
```

- `hygiene.py` reads `LEDGERED_RULES` and the rule list from `RULES`
  instead of its own tuple.
- `enforces` is functional, not decoration. A rule that exempts its
  owner's files reads the owner paths from the concern. The path constants
  in `scripts/hygiene_owners.py`, `hygiene_rust.py` (`user-folder-owner`)
  and similar go, so an owner moves in one place.
- `concerns` is a module that loads `ownership.json` and exposes each
  concern UUID as a named constant, generated by
  `scripts/registry_docs.py --write` and checked like other generated
  output.

## The dump

`steelgum --describe --json` prints every registry as one JSON document.
This matches what a game binary's `--describe` does for its own interface.

```json
{
  "kind": "steelgum.registries",
  "version": 1,
  "operations": [
    {"uuid": "…", "name": "references.rename", "description": "…",
     "owner": {"package": "steelgum", "module": "steelgum::references"},
     "reads": [{"kind": "steelgum.scene"}], "writes": […],
     "access": "authored_write", "needs": [], "idempotent": false,
     "dry_run": true, "reach": "everywhere",
     "docs": "agent-interface.md#references-and-safe-renames",
     "renamed_from": [],
     "surfaces": {"mcp": ["steelgum_rename_id"], "editor": [],
                  "cli": ["steelgum --rename-id"]}}
  ],
  "commands": [{"uuid": "…", "name": "panel.objects", "title": "Open Objects",
                "shortcuts": [], "arguments": [], "purpose": {"runs": ["…"]}}],
  "mcp_tools": [{"name": "steelgum_rename_id", "runs": ["…"], "summary": "…",
                 "description": "…", "annotations": {…}, "input_schema": {…}}],
  "cli": [{"binary": "steelgum", "flags": ["--rename-id"], "usage": "…",
           "purpose": {"runs": ["…"]}}],
  "kinds": [{"id": "steelgum.scene", "version": 7, "scope": "authored", …}],
  "vocabulary": {"verbs": […], "nouns": […], "not_verbs": […]},
  "retired": {"operations": […], "commands": […]},
  "owners": {…},
  "hygiene_rules": […]
}
```

- `surfaces` is derived by joining each surface's `Purpose`; it is not
  stored on the operation.
- `owners` and `hygiene_rules` are embedded with `include_str!` from
  `docs/registry/ownership.json` and `docs/generated/hygiene-rules.json`,
  so the released binary describes them without a repository.
- The format carries the `kind` and `version` header like every Steelgum
  format. It is an exchange format in the sense of
  [Data formats](data-formats.md#exchange-formats): not stored in a game,
  no migrations.

### How hygiene reads Rust registries

Hygiene reads a committed file, `docs/generated/registries.json`, not a
live `steelgum --describe --json`:

- `hygiene.py` runs first in `verify.py`, before any build, and in
  `--headless-only` runs where the desktop app does not build at all.
- The pre-push hook verifies in a fresh worktree, where building the
  desktop app first would add a full compile to every hygiene run.
- A committed file makes every registry change visible in the Git diff,
  including a changed input schema or `readOnlyHint`.

The committed file holds the sections the `steelgum` binary owns:
operations, commands, MCP tools, `steelgum` command lines, kinds,
vocabulary and retired IDs. It leaves out `owners` and `hygiene_rules`,
whose sources are already committed data, so editing them never needs a
desktop build.

`docs/generated/cargo-dev.json` holds `cargo dev describe --json`, the
same way.

## Generated outputs

| Output | Generated by | Written to | Checked by |
| --- | --- | --- | --- |
| MCP `tools/list`, with annotations and window notes | `live_bridge::tools()` from the tool groups, at runtime | the MCP reply | `steelgum --describe --json --check docs/generated/registries.json` |
| Editor command palette and `steelgum_list_commands` | `commands::all()`, at runtime | the window | the same `--check` |
| `steelgum --help` and `steelgum --live --help` | `cli::COMMANDS` and `LIVE_COMMANDS`, at runtime | standard output | the same `--check` (usage lines are in the dump) |
| `docs/generated/registries.json` | `steelgum --describe --json --write docs/generated/registries.json` | the repository | the same `--check`, in `verify.py`'s desktop phase |
| `cargo dev` usage and `docs/generated/cargo-dev.json` | `cargo dev describe --json --write …` | the repository | `cargo run --locked -p steelgum-dev -- describe --json --check docs/generated/cargo-dev.json`, in every `verify.py` mode |
| `docs/generated/hygiene-rules.json` and `scripts/concerns.py` | `python3 scripts/registry_docs.py --write` | the repository | `python3 scripts/hygiene.py` (rule `generated-out-of-date`) |
| [Agent interface](agent-interface.md): **Available tools**, **Verbs**, **Nouns**, **Not verbs**, **Capability coverage**, and new **Editor commands** and **Command lines** tables | `scripts/registry_docs.py` | between generated markers | `generated-out-of-date` |
| [Ownership](ownership.md): the concern tables and the split list | `scripts/registry_docs.py` | between generated markers | `generated-out-of-date` |
| [Hygiene](hygiene.md): the rules table | `scripts/registry_docs.py` | between generated markers | `generated-out-of-date` |

A generated section sits between two marker lines:

```markdown
<!-- generated by scripts/registry_docs.py: available-tools -->
| Tool | Needs a window | Purpose |
…
<!-- end of generated section: available-tools -->
```

Prose outside the markers stays hand-written. `--write` replaces only what
lies between them; `--check` fails on any difference and names the
command that fixes it.

`registry_docs.py` generates every Markdown table, from the committed JSON
files and `RULES`, so a docs change never needs a build.

## Checks

### At compile time

| What fails to build | Why |
| --- | --- |
| A malformed UUID in an `*Id::new` | `Uuid::parse_const` panics in a const context |
| A kind ID that is not `steelgum.NAME` | `KindId::new` checks it in a const context |
| A surface without a `Purpose`, or an MCP tool without `runs` | required fields |
| A tool name word outside the vocabulary | `ToolName` takes only `Word` statics and `IdKind` |
| A vocabulary word without an approval date | required field |
| An operation without access, reach, dry-run or docs anchor | required fields |

### Rust tests and `--check`

| Check | Where | Catches |
| --- | --- | --- |
| `registry::ids_are_unique` | `gpui/registry.rs` | A UUID used twice across operations and commands, or a readable name used twice in one registry |
| `registry::surfaced_operations_are_listed` | `gpui/registry.rs` | A surface that runs an operation missing from `registry::operations()` |
| `registry::kinds_are_registered` | `gpui/registry.rs` | A `Data::Kind` that neither `kinds::engine` nor `local_kinds` registers |
| `registry::runs_is_not_empty` | `gpui/registry.rs` | `Purpose::Runs(&[])` |
| `commands::shortcuts_map_to_one_command_each` | exists | Two commands on one chord |
| `steelgum --describe --json --check` | `verify.py`, desktop phase | A committed dump that no longer matches the binary |
| `cargo dev describe --json --check` | `verify.py`, every phase | The same for `cargo dev` |

### Hygiene rules

New rules, all in `scripts/hygiene_registry.py` and
`scripts/hygiene_ids.py`. "Ledgered" means the rule's findings are counted
in `scripts/hygiene_ledger.json`, whose counts only fall (see
[The ledger](hygiene.md#the-ledger)).

| Rule ID | Catches | Ledgered |
| --- | --- | --- |
| `uuid-literal` | A UUID string literal in Rust outside an `*Id::new` in a `const` or `static` item, or in Python outside a module-level constant. Test code is exempt | No |
| `registry-unlisted` | A UUID in an `OperationId::new` or `CommandId::new` that the dump does not contain | No |
| `registry-ids-stable` | See [Stable IDs](#stable-ids) | No |
| `command-name-literal` | A string literal equal to a registered command name in `gpui/` outside the command tables | No |
| `operation-surface-gap` | An operation with `Reach::Everywhere` that no MCP tool runs, or that no editor command or command line runs. Counted against the operation's owner file | Yes |
| `operation-gap-request` | A gap without a row in [Tool requests](agent-interface.md#tool-requests) that names the operation's readable name in backticks | No |
| `operation-reach-stale` | An operation with `Reach::PeopleOnly` that an MCP tool runs | No |
| `write-without-dry-run` | An operation with `Access::AuthoredWrite` and `dry_run: false` | Yes |
| `operation-owner-unregistered` | An operation whose owner module's file is not an owner path of any concern | No |
| `docs-anchor` | An operation's docs anchor that names no heading on its page | No |
| `tool-vocabulary` | See [Tool vocabulary](#tool-vocabulary) | No |
| `owner-path` | A concern owner path that does not exist, or a `use` entry point that no owner file defines (`fn`, `struct`, `enum`, `trait`, `const`, `static` or `type` with that name) | No |
| `owner-unenforced` | A concern with `review_only` set: no hygiene rule enforces it and it names no test. Counted against `docs/registry/ownership.json` | Yes |
| `split-ownership` | A concern with more than one owner. Counted against `docs/registry/ownership.json` | Yes |
| `rule-enforces-unknown` | A rule whose `enforces` names a concern that does not exist or is retired | No |
| `generated-out-of-date` | A generated file or section that differs from what `registry_docs.py` writes | No |

The three ledgered owner and operation rules make these lists shrink only:

- **Split ownership.** The count starts at 3 (`materials.json` edits, game
  code files, time-of-day lighting). A new split fails.
- **Unenforced concerns.** A new concern must ship with a rule or a test.
  Jack chose this on 2026-12-05: see [decision 4](#decisions).
- **Coverage gaps.** Today's `MISSING_SURFACES` entries that start `Gap:`
  become the starting counts. A new operation must ship with both
  surfaces or a recorded reason (`Reach::PeopleOnly`).
- **Writes without a dry run.** A new authored write must support
  `dry_run`.

`app.update` is the one `Reach::PeopleOnly` operation today: installing an
update replaces the binary that serves the agent.

### Stable IDs

`registry-ids-stable` compares the IDs in the committed registries with
the base revision. The base is `HEAD` when the working tree changes a
registry file, otherwise `HEAD`'s first parent. The pre-push hook verifies
each pushed commit on a clean checkout, so every commit is compared with
its parent. A repository without the files in the base revision passes.

The rule reads, from the base and from the working tree:

- operations, commands and retired IDs from `docs/generated/registries.json`;
- concerns and retired concerns from `docs/registry/ownership.json`;
- hygiene rules from `docs/generated/hygiene-rules.json`.

It fails when:

- a UUID in the base is neither defined nor retired now;
- a UUID moved to another registry (an operation UUID became a command);
- a readable name changed and the new definition does not list the old
  one in `renamed_from`;
- a retired UUID is defined again, or one UUID appears in two registries.

A removed item moves to its registry's retired list, with its UUID, last
name, the date and the reason:

```rust
pub static RETIRED: &[Retired<OperationId>] = &[Retired {
    id: OperationId::new("…"),
    name: "look.read",
    on: Date::new(2026, 12, 20),
    reason: "Now document.read on kind steelgum.asset-look",
}];
```

Document kinds are not in this check. Kind history already keeps their IDs
and versions: [Kind history](data-formats.md#kind-history).

## Migration

Each list today becomes a registry, then the list is deleted.

| Today | Becomes | Step |
| --- | --- | --- |
| `capabilities/table.rs` `OPERATIONS` | `Operation` statics in the owning modules. The free-text owner becomes `here!()` | R2, R5 |
| `MISSING_SURFACES`, `Gap:` reasons | `operation-surface-gap` ledger counts, with their Tool requests rows | R7, R8 |
| `MISSING_SURFACES`, `app.update` | `Reach::PeopleOnly` on the operation | R2 |
| `SURFACES_WITHOUT_OPERATION` | `Purpose::WindowOnly`, `Purpose::Internal` and `Purpose::Help` on each command and command line | R5, R6 |
| `NAMING_EXEMPTIONS` | `naming_exemption` on `steelgum_server` | R5 |
| `capability_coverage.rs` and `capability_coverage/` tests | compile-time types, the `registry::*` tests and the hygiene rules above | R7 |
| Parsing `cargo dev` usage text | `cargo dev describe --json` and `cargo-dev.json` | R6 |
| `steelgum --live` `match` in `parse_cli` | `LIVE_COMMANDS` | R6 |
| Hand-set MCP `annotations` and "Needs a running Steelgum window." | generated from operations | R5 |
| String tool-name constants (`PROJECT_TOOL`, …) and name `match` dispatch | `McpTool` statics and table dispatch | R5 |
| Command string IDs in editor code | `CommandId` constants | R6 |
| `commands.rs` `LazyLock` | `all()` chaining slices | R6 |
| **Available tools**, **Verbs**, **Nouns**, **Not verbs** Markdown | generated sections | R9 |
| `docs/ownership.md` tables and split list | `ownership.json` and generated sections | R3 |
| Owner paths in `hygiene_owners.py`, `hygiene_rust.py` and `hygiene_output.py` | concern lookups | R4 |
| `docs/hygiene.md` rules table and `LEDGERED_RULES` tuple | `RULES` and a generated section | R4 |

Some mappings in today's table change meaning when each surface must run
the operation it names:

- `studio.select_asset` and `studio.select_clip` pose a clip live; they do
  not run `animation.strip`. They become `WindowOnly::Studio`.
  `animation.strip` keeps its MCP tool and command line.
- `look.read` and `look.save` run `steelgum::look::load` and `save`. Their
  MCP tools are `steelgum_documents` and `steelgum_edit_document`, which
  list both operations in `runs`.
- `panel.scenes` and `panel.objects` open panels that read the project and
  the scene, so they run `project.read` and `scene.read`, as today.

Every existing operation, command, concern and rule gets its UUID in the
step that moves it. The first commit of `registries.json` is the baseline
for the stable-ID check.

## Work plan

Each step fits one sub-agent and ends with a commit that builds and passes
`python3 scripts/verify.py`. Steps on one line of **Runs with** can run at
the same time in separate worktrees.

| Step | Needs | Runs with | Does | Files |
| --- | --- | --- | --- | --- |
| R1 (in progress) | none | none | Registry types: `Uuid::parse_const`, `OperationId`, `CommandId`, `KindId`, `Operation`, `Access`, `Need`, `Data`, `Foreign`, `Reach`, `Owner` and `here!()`, `DocsAnchor`, `Retired`, `Date`. Every kind's `ID` becomes a `KindId`. `cargo dev mint-uuid`. Unit tests of the const checks | `steelgum/identity.rs`, `steelgum/registry.rs` and `registry/ids.rs`, `registry/date.rs`, `registry/docs_anchor.rs` (new), `steelgum/kinds/id.rs` (new), `steelgum/lib.rs`, `steelgum/kinds.rs`, `kinds/registry.rs` and each kind's module in every workspace, `gpui/capabilities/table.rs`, `tools/steelgum-dev/src/main.rs` and `mint_uuid.rs` (new) |
| R2 | R1 | R3 | Operation definitions in the engine crates, one `OPERATIONS` per owning module and one `operations()` per crate: `project`, `references`, `scene_links`, `scene_ops`, `documents`, `materials`, `assets`, `look`, `compatibility`, `verify_game`, `playtest`, `job`, `identity::files`, `steelgum_model`, `steelgum_update` | those modules in `crates/steelgum/src`, `crates/steelgum-model/src/lib.rs`, `crates/steelgum-update/src/lib.rs` |
| R3 | none | R1, R2 | `docs/registry/ownership.json` from today's page with minted UUIDs; `scripts/registry_data.py` loader with validation; `scripts/registry_docs.py` writing [Ownership](ownership.md)'s generated sections and `scripts/concerns.py`; rules `owner-path`, `split-ownership` and `generated-out-of-date`, with tests | `docs/registry/ownership.json`, `docs/ownership.md`, `scripts/registry_data.py`, `scripts/registry_docs.py`, `scripts/concerns.py`, `scripts/hygiene_registry.py`, `scripts/hygiene.py`, `scripts/hygiene_ledger.json`, `scripts/test_registry_*.py` |
| R4 | R3 | R2 | `scripts/hygiene_rules.py` with every rule's UUID, `catches`, `fix`, `ledgered` and `enforces`; `hygiene.py` reads it; rules take owner paths from concerns; `hygiene-rules.json` and [Hygiene](hygiene.md)'s rules table generated; rules `rule-enforces-unknown` and `owner-unenforced` | `scripts/hygiene_rules.py`, `scripts/hygiene.py`, `scripts/hygiene_owners.py`, `scripts/hygiene_rust.py`, `scripts/hygiene_output.py`, `scripts/registry_docs.py`, `docs/hygiene.md`, `docs/generated/hygiene-rules.json`, `scripts/hygiene_ledger.json`, tests |
| R5 | R2 | R6 | MCP: `McpTool`, `ToolName`, the vocabulary in `naming.rs`, every tool group as `McpTool` statics with table dispatch, generated annotations; desktop-crate operations (`studio`, `game_capture`, `review_flags`, `live_bridge`, `mcp_supervisor`, `editor::project_changes`, `editor::workspace::commands`) and `gpui/registry.rs` `operations()` | `gpui/live_bridge/tool.rs` and `naming.rs` (new), `gpui/live_bridge/mcp.rs`, `project_tools.rs`, `project_tools/*.rs`, `authoring_tools.rs`, `editor_tools.rs`, `gpui/mcp_supervisor.rs` and its relay, `gpui/studio.rs`, `gpui/review_flags.rs`, `gpui/registry.rs` (new) |
| R6 | R2 | R5 | Editor commands get `CommandId` and `Purpose`, callers use the constants, `LazyLock` goes; `CliCommand` gets `Purpose`; `LIVE_COMMANDS`; the `cargo dev` command table and `cargo dev describe --json [--write | --check]` with `docs/generated/cargo-dev.json`; `verify.py` runs its check | `gpui/editor/workspace/commands.rs`, `commands/*.rs`, every `invoke_command` caller, `gpui/cli.rs`, `gpui/live_bridge.rs`, `tools/steelgum-dev/src/*.rs`, `scripts/verify.py`, `docs/generated/cargo-dev.json` |
| R7 | R4, R5, R6 | none | `steelgum --describe --json [--write PATH | --check PATH]`; the `registry::*` tests; commit `docs/generated/registries.json`; `verify.py` runs the check; delete `capability_coverage.rs` and its folder, and the hand-kept `OPERATIONS` in `capabilities/table.rs` (`steelgum_list_capabilities` reads the registry instead) | `gpui/registry.rs`, `gpui/registry/describe.rs` (new), `gpui/cli.rs`, `gpui/editor/workspace.rs`, `gpui/editor/workspace/capability_coverage*` (deleted), `gpui/capabilities.rs`, `gpui/capabilities/table.rs`, `scripts/verify.py`, `docs/generated/registries.json` |
| R8 | R7 | R9 | Hygiene over the dumps: `uuid-literal`, `registry-unlisted`, `registry-ids-stable`, `command-name-literal`, `operation-surface-gap` with its starting ledger, `operation-gap-request`, `operation-reach-stale`, `write-without-dry-run` with its ledger, `operation-owner-unregistered`, `docs-anchor`, `tool-vocabulary`, with tests | `scripts/hygiene_registry.py`, `scripts/hygiene_ids.py` (new), `scripts/hygiene_rules.py`, `scripts/hygiene.py`, `scripts/hygiene_ledger.json`, `scripts/test_hygiene_registry.py`, `scripts/test_hygiene_ids.py` |
| R9 | R7 | R8 | Generated sections in [Agent interface](agent-interface.md): Available tools, Verbs, Nouns, Not verbs, Capability coverage, Editor commands, Command lines; rewrite the prose around them for the new checks | `scripts/registry_docs.py`, `docs/agent-interface.md`, `apps/steelgum-gpui/README.md` |
| R10 | R8, R9 | none | Bring [Agent guidelines](../AGENTS.md), [Ownership](ownership.md) and this page up to date as built; record the rules in [Hygiene](hygiene.md) | `AGENTS.md`, `docs/registries.md`, `docs/ownership.md`, `docs/hygiene.md` |

Parallel groups: R1 with R3; then R2 with R4; then R5 with R6; then R8
with R9. R7 and R10 run alone.

The capability coverage test keeps running on `capabilities/table.rs` until R7 deletes
it, so R2, R5 and R6 add definitions beside the old table without removing
it. R7 removes the coverage test and R8 adds its replacement rules, so R7
and R8 reach `dev` in the same push.

## Decisions

Jack answered "go" to every recommendation on 2026-12-05:

1. **Surfaces declare the binding.** Each surface declares the operations
   it runs (`Purpose::Runs`). Operations live in engine crates, which
   cannot name the desktop editor's commands or tools, so the binding sits
   beside the handler that calls the operation. `steelgum --describe
   --json` and the generated tables show the joined view.
2. **Access plus needs, not one effect class.** An operation has two
   fields: `access`, exactly one of read-only, authored write and per-user
   write, and `needs`, any of window, build or process, and network.
   `steelgum_run_command` needs a window and can write; `steelgum_play`
   builds the game and writes per-user captures.
3. **Owner concerns are one data file.** They live in
   `docs/registry/ownership.json`, because owners span the root, desktop,
   Bevy and door game workspaces and the Python scripts, and no one binary
   links them all. `owner-path` and `operation-owner-unregistered` keep it
   honest.
4. **A new concern ships with a hygiene rule or a test.** `owner-unenforced`
   is ledgered, so today's review-only concerns are the ceiling and the
   count only falls. Raising it needs Jack's approval, with the reason no
   check can enforce the concern.
