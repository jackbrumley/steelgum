//! Physical inputs and their text form, such as `KeyW`, `MouseLeft`, `WheelDown`
//! or `Shift+Tab`.
//!
//! Key names are the W3C UI Events `code` values, which name a physical key
//! position independently of the keyboard layout. Bevy's `KeyCode` variants use
//! the same names.

use std::fmt;

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Every key name a binding accepts. The eight modifier keys come first so
/// [`Modifiers`] can refer to them by index.
pub const KEY_NAMES: &[&str] = &[
    "ShiftLeft",
    "ShiftRight",
    "ControlLeft",
    "ControlRight",
    "AltLeft",
    "AltRight",
    "SuperLeft",
    "SuperRight",
    "KeyA",
    "KeyB",
    "KeyC",
    "KeyD",
    "KeyE",
    "KeyF",
    "KeyG",
    "KeyH",
    "KeyI",
    "KeyJ",
    "KeyK",
    "KeyL",
    "KeyM",
    "KeyN",
    "KeyO",
    "KeyP",
    "KeyQ",
    "KeyR",
    "KeyS",
    "KeyT",
    "KeyU",
    "KeyV",
    "KeyW",
    "KeyX",
    "KeyY",
    "KeyZ",
    "Digit0",
    "Digit1",
    "Digit2",
    "Digit3",
    "Digit4",
    "Digit5",
    "Digit6",
    "Digit7",
    "Digit8",
    "Digit9",
    "Backquote",
    "Backslash",
    "BracketLeft",
    "BracketRight",
    "Comma",
    "Equal",
    "IntlBackslash",
    "Minus",
    "Period",
    "Quote",
    "Semicolon",
    "Slash",
    "Backspace",
    "CapsLock",
    "Enter",
    "Space",
    "Tab",
    "Escape",
    "Delete",
    "End",
    "Home",
    "Insert",
    "PageDown",
    "PageUp",
    "ArrowDown",
    "ArrowLeft",
    "ArrowRight",
    "ArrowUp",
    "NumLock",
    "Numpad0",
    "Numpad1",
    "Numpad2",
    "Numpad3",
    "Numpad4",
    "Numpad5",
    "Numpad6",
    "Numpad7",
    "Numpad8",
    "Numpad9",
    "NumpadAdd",
    "NumpadDecimal",
    "NumpadDivide",
    "NumpadEnter",
    "NumpadMultiply",
    "NumpadSubtract",
    "F1",
    "F2",
    "F3",
    "F4",
    "F5",
    "F6",
    "F7",
    "F8",
    "F9",
    "F10",
    "F11",
    "F12",
    "PrintScreen",
    "ScrollLock",
    "Pause",
];

/// A physical keyboard key, identified by its position in [`KEY_NAMES`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Key(u8);

impl Key {
    pub fn from_name(name: &str) -> Option<Self> {
        KEY_NAMES
            .iter()
            .position(|known| *known == name)
            .map(|index| Self(index as u8))
    }

    pub fn name(self) -> &'static str {
        KEY_NAMES[self.index()]
    }

    /// The position in [`KEY_NAMES`], for runners that map keys with a table.
    pub fn index(self) -> usize {
        usize::from(self.0)
    }

    /// Every key in [`KEY_NAMES`] order.
    pub fn all() -> impl Iterator<Item = Self> {
        (0..KEY_NAMES.len()).map(|index| Self(index as u8))
    }

    fn is_modifier(self) -> bool {
        self.0 < 8
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
    Back,
    Forward,
}

impl MouseButton {
    const ALL: [(Self, &'static str); 5] = [
        (Self::Left, "MouseLeft"),
        (Self::Right, "MouseRight"),
        (Self::Middle, "MouseMiddle"),
        (Self::Back, "MouseBack"),
        (Self::Forward, "MouseForward"),
    ];

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .find(|(_, known)| *known == name)
            .map(|(button, _)| *button)
    }

    pub fn name(self) -> &'static str {
        Self::ALL[self as usize].1
    }
}

/// A mouse wheel direction. Each wheel step is a press and release within one
/// frame: it triggers `just_pressed` and is never held.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Wheel {
    /// Away from the player.
    Up,
    /// Towards the player.
    Down,
}

impl Wheel {
    const ALL: [(Self, &'static str); 2] = [(Self::Up, "WheelUp"), (Self::Down, "WheelDown")];

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .find(|(_, known)| *known == name)
            .map(|(wheel, _)| *wheel)
    }

    pub fn name(self) -> &'static str {
        Self::ALL[self as usize].1
    }
}

/// One digital input a binding listens to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Input {
    Key(Key),
    Mouse(MouseButton),
    Wheel(Wheel),
}

impl Input {
    pub fn from_name(name: &str) -> Option<Self> {
        Key::from_name(name)
            .map(Self::Key)
            .or_else(|| MouseButton::from_name(name).map(Self::Mouse))
            .or_else(|| Wheel::from_name(name).map(Self::Wheel))
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Key(key) => key.name(),
            Self::Mouse(button) => button.name(),
            Self::Wheel(wheel) => wheel.name(),
        }
    }
}

/// Modifier keys that must be held for a binding. Each modifier accepts
/// either the left or the right key.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Modifiers(u8);

impl Modifiers {
    pub const NONE: Self = Self(0);
    pub const CTRL: Self = Self(1);
    pub const ALT: Self = Self(2);
    pub const SHIFT: Self = Self(4);
    pub const SUPER: Self = Self(8);

    /// Text names in the order bindings are written.
    const NAMES: [(Self, &'static str, [u8; 2]); 4] = [
        (Self::CTRL, "Ctrl", [2, 3]),
        (Self::ALT, "Alt", [4, 5]),
        (Self::SHIFT, "Shift", [0, 1]),
        (Self::SUPER, "Super", [6, 7]),
    ];

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    #[must_use]
    pub fn with(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Each held modifier with the two keys that satisfy it.
    pub fn keys(self) -> impl Iterator<Item = [Key; 2]> {
        Self::NAMES
            .into_iter()
            .filter(move |(modifier, _, _)| self.contains(*modifier))
            .map(|(_, _, [left, right])| [Key(left), Key(right)])
    }
}

/// An input with the modifiers that must be held with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Binding {
    pub modifiers: Modifiers,
    pub input: Input,
}

impl Binding {
    pub fn new(input: Input) -> Self {
        Self {
            modifiers: Modifiers::NONE,
            input,
        }
    }

    /// The binding as players read it in a prompt: `KeyF` is `F`, `Digit4`
    /// is `4` and `Shift+KeyE` is `Shift+E`.
    pub fn player_label(&self) -> String {
        let mut label = String::new();
        for (modifier, name, _) in Modifiers::NAMES {
            if self.modifiers.contains(modifier) {
                label.push_str(name);
                label.push('+');
            }
        }
        let name = self.input.name();
        let short = ["Key", "Digit"]
            .iter()
            .find_map(|prefix| name.strip_prefix(prefix))
            .filter(|rest| !rest.is_empty());
        label.push_str(short.unwrap_or(name));
        label
    }
}

#[derive(Clone, Debug, Error, PartialEq, Eq)]
#[error("binding {text:?} {reason}")]
pub struct BindingError {
    pub text: String,
    pub reason: &'static str,
}

impl std::str::FromStr for Binding {
    type Err = BindingError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let error = |reason| BindingError {
            text: text.to_owned(),
            reason,
        };
        // The input follows the last `+`; each part before it names a modifier.
        let (modifier_text, input) = match text.rsplit_once('+') {
            Some((modifiers, input)) => (Some(modifiers), input),
            None => (None, text),
        };
        let input = Input::from_name(input).ok_or_else(|| {
            error(
                "names an unknown input; use a key code such as KeyW or Space, or MouseLeft, MouseRight, MouseMiddle, MouseBack, MouseForward, WheelUp or WheelDown",
            )
        })?;
        let mut modifiers = Modifiers::NONE;
        for part in modifier_text.into_iter().flat_map(|text| text.split('+')) {
            let (modifier, _, _) = Modifiers::NAMES
                .iter()
                .find(|(_, name, _)| *name == part)
                .ok_or_else(|| error("has an unknown modifier; use Ctrl, Alt, Shift or Super"))?;
            if modifiers.contains(*modifier) {
                return Err(error("repeats a modifier"));
            }
            modifiers = modifiers.with(*modifier);
        }
        if !modifiers.is_empty() && matches!(input, Input::Key(key) if key.is_modifier()) {
            return Err(error("combines a modifier with a modifier key"));
        }
        Ok(Self { modifiers, input })
    }
}

impl fmt::Display for Binding {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (modifier, name, _) in Modifiers::NAMES {
            if self.modifiers.contains(modifier) {
                write!(formatter, "{name}+")?;
            }
        }
        formatter.write_str(self.input.name())
    }
}

impl Serialize for Binding {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Binding {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

impl schemars::JsonSchema for Binding {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> std::borrow::Cow<'static, str> {
        "Binding".into()
    }

    /// A string. Steelgum's schema validator has no `pattern`, so parsing
    /// the binding checks its key and modifier names when it is loaded.
    fn json_schema(_generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "type": "string",
            "minLength": 1,
            "description": "A physical input with optional modifiers, such as `KeyW`, `MouseLeft`, `WheelDown` or `Shift+Tab`. Key names are W3C UI Events `code` values.",
        })
    }
}
