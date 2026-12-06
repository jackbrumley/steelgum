//! The editor command registry. Toolbar buttons, keyboard shortcuts, the
//! command palette and the live `steelgum_run_command` tool all run editor
//! actions through this table, so each action has one owner.

use anyhow::{Context as _, Result, bail, ensure};
use gpui::{Context, Keystroke, Window};
use serde_json::{Map, Value, json};

use super::Tool;
use crate::editor::ReviewWindow;
use steelgum_platform::error_chain::ErrorChain;

mod asset_studio;
mod assets;
mod project;
mod setup;
mod table;
#[cfg(test)]
mod window_tests;

use std::sync::LazyLock;
#[cfg(test)]
use table::text;

/// The command that opens a project folder by path. The MCP worker lets it
/// through when the window shows another project than the session's, so an
/// agent can open its own project there.
pub(crate) const OPEN_PROJECT_COMMAND: &str = "project.open";

pub(in crate::editor) type Arguments = Map<String, Value>;
/// Why a command cannot run in the window's current state, or `None` when it can.
type Availability = fn(&ReviewWindow) -> Option<&'static str>;
type Run = fn(
    &mut ReviewWindow,
    &Arguments,
    Option<&mut Window>,
    &mut Context<ReviewWindow>,
) -> Result<()>;

/// Every registered command: the general table, then the project and
/// panel tables. `all` is the only way to read them.
static COMMANDS: LazyLock<Vec<Command>> = LazyLock::new(|| {
    table::COMMANDS
        .iter()
        .chain(project::COMMANDS)
        .chain(asset_studio::COMMANDS)
        .chain(setup::COMMANDS)
        .chain(assets::COMMANDS)
        .copied()
        .collect()
});

/// A key chord. `command` means Ctrl, or Cmd on macOS.
#[derive(Clone, Copy)]
pub(in crate::editor) struct Shortcut {
    key: &'static str,
    command: bool,
    shift: bool,
    label: &'static str,
}

impl Shortcut {
    const fn new(key: &'static str, command: bool, shift: bool, label: &'static str) -> Self {
        Self {
            key,
            command,
            shift,
            label,
        }
    }

    fn matches(&self, stroke: &Keystroke) -> bool {
        let modifiers = &stroke.modifiers;
        stroke.key == self.key
            && (modifiers.control || modifiers.platform) == self.command
            && modifiers.shift == self.shift
            && !modifiers.alt
    }
}

#[derive(Clone, Copy)]
pub(in crate::editor) struct Argument {
    name: &'static str,
    required: bool,
    description: &'static str,
}

#[derive(Clone, Copy)]
pub(in crate::editor) struct Command {
    pub(in crate::editor) id: &'static str,
    pub(in crate::editor) title: &'static str,
    shortcuts: &'static [Shortcut],
    arguments: &'static [Argument],
    /// A global shortcut runs before a focused text field sees the key.
    global: bool,
    /// Agents may run it only when Settings → Agent Access allows them to
    /// open and switch projects. People run it from the window regardless.
    switches_project: bool,
    availability: Availability,
    run: Run,
}

impl Command {
    const fn new(
        id: &'static str,
        title: &'static str,
        availability: Availability,
        run: Run,
    ) -> Self {
        Self {
            id,
            title,
            shortcuts: &[],
            arguments: &[],
            global: false,
            switches_project: false,
            availability,
            run,
        }
    }

    const fn switches_project(mut self) -> Self {
        self.switches_project = true;
        self
    }

    const fn keys(mut self, shortcuts: &'static [Shortcut]) -> Self {
        self.shortcuts = shortcuts;
        self
    }

    const fn global(mut self) -> Self {
        self.global = true;
        self
    }

    const fn arguments(mut self, arguments: &'static [Argument]) -> Self {
        self.arguments = arguments;
        self
    }

    pub(in crate::editor) fn shortcut_label(&self) -> Option<&'static str> {
        self.shortcuts.first().map(|shortcut| shortcut.label)
    }

    /// Whether the palette can run it: it needs no argument.
    pub(in crate::editor) fn takes_no_input(&self) -> bool {
        self.arguments.iter().all(|argument| !argument.required)
    }

    pub(in crate::editor) fn is_enabled(&self, view: &ReviewWindow) -> bool {
        self.disabled_reason(view).is_none()
    }

    /// Why the command cannot run now, such as "No project is open".
    pub(in crate::editor) fn disabled_reason(&self, view: &ReviewWindow) -> Option<&'static str> {
        (self.availability)(view)
    }

    /// The Agent Access setting that bars agents from this command, if any.
    pub(in crate::editor) fn agent_refusal(&self, view: &ReviewWindow) -> Option<&'static str> {
        (self.switches_project && !view.settings.agents.open_projects).then_some(PROJECT_SWITCH_OFF)
    }

    /// Why an agent cannot run the command now: an Agent Access setting the
    /// person has not turned on, or the window's state.
    pub(in crate::editor) fn agent_disabled_reason(
        &self,
        view: &ReviewWindow,
    ) -> Option<&'static str> {
        self.agent_refusal(view)
            .or_else(|| self.disabled_reason(view))
    }

    fn check_arguments(&self, arguments: &Arguments) -> Result<()> {
        for name in arguments.keys() {
            ensure!(
                self.arguments.iter().any(|argument| argument.name == name),
                "{} does not take the argument {name}.",
                self.id
            );
        }
        for argument in self.arguments.iter().filter(|argument| argument.required) {
            ensure!(
                arguments.contains_key(argument.name),
                "{} needs the argument {}: {}",
                self.id,
                argument.name,
                argument.description
            );
        }
        Ok(())
    }

    /// The command as an agent sees it, including why it is disabled.
    pub(in crate::editor) fn describe(&self, view: &ReviewWindow) -> Value {
        let disabled = self.agent_disabled_reason(view);
        json!({
            "id": self.id,
            "title": self.title,
            "enabled": disabled.is_none(),
            "disabled_reason": disabled,
            "shortcut": self.shortcut_label(),
            "arguments": self.arguments.iter().map(|argument| json!({
                "name": argument.name,
                "required": argument.required,
                "description": argument.description,
            })).collect::<Vec<_>>(),
        })
    }
}

/// The agent refusal for a command that opens or switches projects.
pub(in crate::editor) const PROJECT_SWITCH_OFF: &str = "Agents may not open or switch projects. The person can allow it under Settings → Agent Access → Agents may open and switch projects.";

/// Every registered command, in registry order.
pub(in crate::editor) fn all() -> impl Iterator<Item = &'static Command> {
    COMMANDS.iter()
}

pub(in crate::editor) fn find(id: &str) -> Result<&'static Command> {
    all().find(|command| command.id == id).with_context(|| {
        format!("Unknown editor command {id}. List them with steelgum_list_commands.")
    })
}

/// The command a key chord runs. `global` selects the shortcuts that run
/// before text fields, the rest run only when no field took the key.
pub(in crate::editor) fn for_shortcut(
    stroke: &Keystroke,
    global: bool,
) -> Option<&'static Command> {
    all().find(|command| {
        command.global == global && command.shortcuts.iter().any(|key| key.matches(stroke))
    })
}

impl ReviewWindow {
    /// Run a registered command for an agent or the palette, reporting why it cannot run.
    pub(in crate::editor) fn run_command(
        &mut self,
        id: &str,
        arguments: &Arguments,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let command = find(id)?;
        command.check_arguments(arguments)?;
        if let Some(reason) = command.disabled_reason(self) {
            bail!(
                "{} ({}) is unavailable: {reason}. steelgum_list_commands lists what is enabled.",
                command.title,
                command.id
            );
        }
        let result = (command.run)(self, arguments, window, cx);
        // A command can change anything the window shows, such as a live
        // view's camera, and an agent's command arrives without an input
        // event that would redraw the window.
        cx.notify();
        result
    }

    /// Run a command from a button or shortcut. A disabled command does
    /// nothing, like a disabled button, and a failure shows in the status line.
    /// Returns whether the command ran.
    pub(in crate::editor) fn invoke_command(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let command = match find(id) {
            Ok(command) => command,
            Err(error) => {
                let message = ErrorChain(error.as_ref()).to_string();
                steelgum_platform::log::error(&message);
                self.status = Some(message);
                return false;
            }
        };
        if !command.is_enabled(self) {
            return false;
        }
        if let Err(error) = (command.run)(self, &Map::new(), Some(window), cx) {
            self.status = Some(ErrorChain(error.as_ref()).to_string());
        }
        cx.notify();
        true
    }

    fn open_panel(&mut self, tool: Tool, cx: &mut Context<Self>) {
        self.menu_open = true;
        if !self.matching_tools().any(|visible| visible == tool) {
            self.search.clear();
        }
        if self.expanded_tool != Some(tool) {
            self.open_navigation_tool(tool, cx);
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn command_ids_are_unique_and_namespaced() {
        let mut seen = HashSet::new();
        for command in all() {
            assert!(
                seen.insert(command.id),
                "{} is registered twice",
                command.id
            );
            let (area, name) = command.id.split_once('.').expect("IDs have an area");
            assert!(!area.is_empty() && !name.is_empty() && !name.contains('.'));
            assert!(
                command.id.chars().all(|ch| ch.is_ascii_lowercase()
                    || ch == '_'
                    || ch == '.'
                    || ch.is_ascii_digit()),
                "{}",
                command.id
            );
        }
        assert!(find("history.undo").is_ok());
        assert!(find("history.nothing").is_err_and(|error| error.to_string().contains("Unknown")));
    }

    #[test]
    fn shortcuts_map_to_one_command_each() {
        let stroke = |text| Keystroke::parse(text).unwrap();
        let id = |text, global| for_shortcut(&stroke(text), global).map(|command| command.id);
        assert_eq!(id("ctrl-z", false), Some("history.undo"));
        assert_eq!(id("ctrl-shift-z", false), Some("history.redo"));
        assert_eq!(id("ctrl-y", false), Some("history.redo"));
        assert_eq!(id("ctrl-k", false), Some("workspace.find_tool"));
        assert_eq!(id("ctrl-shift-p", true), Some("workspace.command_palette"));
        assert_eq!(id("f6", true), Some("updates.check"));
        assert_eq!(id("ctrl-alt-z", false), None);
        assert_eq!(id("z", false), None);
        assert_eq!(id("f6", false), None);
        let mut chords = HashSet::new();
        for command in all() {
            for key in command.shortcuts {
                assert!(
                    chords.insert((key.key, key.command, key.shift)),
                    "{} reuses a chord",
                    command.id
                );
            }
        }
    }

    #[test]
    fn arguments_are_checked_before_running() {
        let select = find("object.select").unwrap();
        assert!(!select.takes_no_input());
        let missing = select.check_arguments(&Map::new()).unwrap_err();
        assert!(missing.to_string().contains("object_id"), "{missing}");
        let mut arguments = Map::new();
        arguments.insert("object_id".into(), json!("plate"));
        select.check_arguments(&arguments).unwrap();
        arguments.insert("colour".into(), json!("red"));
        let unknown = select.check_arguments(&arguments).unwrap_err();
        assert!(unknown.to_string().contains("colour"), "{unknown}");
        assert!(find("viewport.focus_object").unwrap().takes_no_input());
        assert!(text(&arguments, "object_id").unwrap() == Some("plate"));
        arguments.insert("note".into(), json!(3));
        assert!(text(&arguments, "note").is_err());
    }
}
