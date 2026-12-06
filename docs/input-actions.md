# Input actions

Games read named actions such as `jump` or `fire` rather than physical keys.
The project manifest declares each action and its default bindings. The
player can rebind actions, and those changes are stored outside the project.
Steelgum validates the declarations when the manifest loads. The
`steelgum_project` MCP tool returns them with the rest of the manifest.

## Authored actions

`steelgum.json` takes an optional `input` section:

```json
"input": {
  "contexts": [
    {"id": "gameplay", "uuid": "6b259fef-b23c-54ff-b560-382a9f7f7ec6", "label": "Gameplay"},
    {"id": "on-foot", "uuid": "a76b3c9c-f5d1-5088-afa2-e034a6f702ff", "label": "On foot",
     "parent": "6b259fef-b23c-54ff-b560-382a9f7f7ec6"}
  ],
  "actions": [
    {"id": "fire", "uuid": "41d81ca6-1221-5dbf-96a1-da7e659e91a2", "label": "Fire",
     "context": "6b259fef-b23c-54ff-b560-382a9f7f7ec6", "bindings": ["MouseLeft"], "mode": "hold"},
    {"id": "jump", "uuid": "c491fcc9-3b59-5ca9-8ffb-2fa74bbf016e", "label": "Jump",
     "context": "a76b3c9c-f5d1-5088-afa2-e034a6f702ff", "bindings": ["Space", "Shift+KeyJ"],
     "mode": "hold"}
  ]
}
```

- **Action and context IDs** are labels: unique in the project and
  renameable. Game code looks an action or context up by its label. The
  `label` field is the name a controls screen shows.
- **UUIDs** are each record's identity (see [Data formats](data-formats.md)).
  An action's `context` and a context's `parent` store the UUID of the
  context they name, so renaming a context changes nothing else. Tools mint
  UUIDs; never type one. The `steelgum.project` version 2 migration gave
  existing contexts and actions UUIDs derived from the project UUID and
  their labels.
- **Bindings** name a physical input. Keys use the W3C `code` names, which
  identify a key's position regardless of keyboard layout: `KeyW`, `Digit1`,
  `Space`, `ShiftLeft`, `ArrowUp`, `F5`, `Numpad0`. Mouse buttons are
  `MouseLeft`, `MouseRight`, `MouseMiddle`, `MouseBack` and `MouseForward`.
  The mouse wheel is `WheelUp` (away from the player) and `WheelDown`.
  A binding can require modifiers, written before the input: `Ctrl+KeyS`,
  `Shift+Tab`. `Ctrl`, `Alt`, `Shift` and `Super` each accept the left or
  right key. An action has up to four bindings. An empty list leaves the
  action unbound.
- **Mode** is required: `hold` presses the action while a binding is held,
  and `toggle` latches it from one press to the next (see
  [Player bindings](#player-bindings)). It is the game's default; a player's
  bindings file can override it per action. The `steelgum.project` version 2
  migration wrote `hold` for every action. Agents change it with
  `steelgum_edit_document` on `steelgum.json`, for example
  `{"op": "replace", "path": "/input/actions/1/mode", "value": "toggle"}`;
  no editor command or CLI edits it yet.
- **Contexts** group actions that are live together. The game chooses one live
  context at a time. Actions in that context and in its parents are live. A
  context's parent must be declared before it.

Validation rejects, with the IDs involved:

- unknown key or modifier names, and a modifier combined with a modifier key
- duplicate or invalid action and context IDs, and empty labels
- an action that names an undeclared context, or a parent declared later
- more than four bindings, or the same binding listed twice in one action
- the same binding on two actions whose contexts can be live together. The
  same key may appear in contexts that never overlap, such as `KeyC` for
  crouch on foot and observe in a vehicle.

The `input` section is optional. It has been part of the manifest kind
`steelgum.project` since version 2; a version 1 manifest is refused until
`steelgum --upgrade-project` raises it.

## Resolving actions

A binding with modifiers takes precedence over a binding of the same input
with fewer modifiers. Holding Shift and pressing Tab triggers
`menu-previous` and not `menu-next`. Without such a chord, held modifiers do
not block a plain binding, so sprint with Shift still moves with `KeyW`.

An action is pressed while any of its bindings is held. `just_pressed` is
true in the frame one of its inputs goes down, including a press and release
within one frame. `just_released` is true in the frame it stops. Each mouse
wheel step is such a press and release: it triggers `just_pressed` once and
never holds the action. Bevy runners fire at most one step per frame, so a
fast flick moves one step. Smooth scrolling, as touchpads report it, steps
once per 50 pixels of travel, and reversing direction starts a new step. Changing the
live context releases actions that leave it. An input that is already held
when its action becomes live presses the action without `just_pressed`, so
the Escape that opens a menu does not also trigger the menu's Escape action.

## Action values, axes and look

Every action has a value from 0 to 1 each frame. A held binding gives 1.
An analog hold gives its own strength: `hold(action, strength)` presses the
action at that strength while it is live, until it changes or
`end_holds` ends it. Scripted playtest routes hold actions this way, and
gamepad sticks will when they become bindable. A held binding wins over a
weaker hold. A hold that starts counts as a press for `just_pressed`.

An axis is a pair of opposing actions, such as move left and move right.
`axis(negative, positive)` is the difference of their values, from -1 to 1.
A two-dimensional movement `[x, y]` is the values of two such pairs, so a
half-speed walk forward and to the left holds `move-forward` at 0.5 and
`move-left` at 0.5. Games that read `axis` get analog movement with no
change.

A look turn is the view rotation asked for this frame, as
`[yaw left, pitch up]` in degrees. `turn(degrees)` asks for one; turns asked
for before an update add up, and `look_degrees()` returns the frame's total
until the next update. Scripted routes spread a step's `turn_degrees` over
its ticks through it. Games add it to their view as they apply a player's
look. Mouse motion does not feed it yet; games read raw mouse motion
beside it until mouse look becomes an input (see Planned).

## Rust API

The `steelgum::input` module is independent of Bevy:

- `InputConfig::validate()` checks the authored section. `ProjectManifest`
  calls it at load and reports `ProjectError::Input` with the file path.
- `InputMap::new(config)` validates and starts from the defaults.
  `map.action_by_label("jump")` (or `action_by_uuid` for a stored UUID)
  and `map.context("on-foot")` return handles, and fail
  on an unknown ID. Resolve them once at startup.
- `InputMap::rebind(action, bindings)` rejects a conflict and leaves the map
  unchanged. `reset(action)` restores the default.
- `ActionState::update(&map, &source)` resolves actions from any
  `InputSource`. Tests and scripted playtests can supply their own source.
- `PlayerBindings` loads and saves the player's changes.
  `InputMap::apply_player_bindings` applies them and `player_bindings()`
  produces them.
- `steelgum::project::save_input_bindings(root, action, expected, updated)`
  edits an action's default bindings in `steelgum.json`. It rejects a stale
  revision or a conflict before writing. Editor and MCP tools call this
  operation.

`steelgum-bevy` provides the runner side behind its `input-actions` feature:

```rust
use steelgum::input::InputMap;
use steelgum_bevy::input::{InputActions, InputActionsPlugin};

let map = InputMap::new(manifest.input.clone().expect("the game declares input"))?;
let jump = map.action_by_label("jump")?;
let on_foot = map.context("on-foot")?;
app.add_plugins(InputActionsPlugin::new(map, on_foot));

fn movement(actions: Res<InputActions>, ids: Res<MyActionIds>) {
    if actions.just_pressed(ids.jump) { /* ... */ }
}
```

The plugin updates `InputActions` in the `InputActionsSystems` set in
`PreUpdate`, after Bevy reads input. A game that derives the live context
from its own state, such as whether a menu is open, calls `set_context` in a
system ordered before that set, and reads actions after it. `release_all`
releases everything, for example when the window loses focus. `map_mut`
rebinds. For a controls screen, `pressed_binding` reports the key, button or
wheel direction the player just used with the modifiers held.

## Player bindings

The player's changes are play settings, not project data. The game chooses
the file, normally in its per-user configuration folder, and it never enters
the game repository:

```json
{
  "kind": "steelgum.player-bindings",
  "version": 2,
  "actions": {
    "29ab0575-48ea-5c70-b2d9-4202ee7bbdb4": {"bindings": ["KeyC"], "mode": "hold"},
    "9045b2ff-5731-5806-89ef-6d94323abdb0": {"bindings": ["MouseRight"], "mode": "toggle"}
  }
}
```

Each entry gives the action's bindings and its required `mode`, which
replace the project's for that action. `InputMap::apply_player_bindings`,
in the bindings owner `input/player.rs`, is the one place a player's mode
overrides the project's; an action the file does not list keeps its
authored mode. The modes are:

- `hold` presses the action while a binding is held.
- `toggle` latches: a press switches the action on at full value and the
  next press switches it off. A toggled action reads as held to every
  reader of action state, so movement rules, routes and published state
  need nothing extra. It also switches off when it stops being live in the
  input context, on `release_all` (focus loss), and on `end_toggles`, which
  a game or engine module calls when, for example, a character is suspended
  or dies. A starting analog hold counts as a press, so a route step that
  presses a toggled action for one step leaves it on.

`InputMap::binding_mode(action)` and `set_binding_mode(action, mode)` read and change it;
`reset` restores the authored mode, and `player_bindings()` lists an action
whose bindings or mode differ from the project's.

Entries are keyed by the input action's UUID, so a renamed action keeps the
player's keys. `PlayerBindings::load(path, project)` takes the game's
project UUID: a version 1 file, keyed by action label, is upgraded by
deriving each action's UUID as the project upgrade did, written back and
reported with every action held. Only changed actions are listed, and an
empty list unbinds an action. On
load, all changes apply together, so a player can swap two keys. A change
that names an unknown action, has an unreadable binding, or still conflicts
is skipped and returned as a `PlayerBindingIssue`, and that action keeps its
default. The game should log or show these issues. A file with an unsupported
version fails to load with an error.

## Planned

- An editor panel that lists actions by context and highlights conflicts.
  Agents already add actions and change default bindings with
  `steelgum_edit_document` on `steelgum.json`, which rejects a conflicting
  binding before writing.
- Gamepad buttons and analog axes and mouse motion as bindable inputs. Movement and look currently read pairs of digital actions
  or raw mouse motion. Sticks will feed analog holds and mouse motion the
  look turn.
- The planned `play` tool driving actions by ID instead of keys. Scripted
  playtests already hold actions by ID at a strength.
- HUD prompts that show an action's current binding.
