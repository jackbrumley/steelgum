//! Authored menu and HUD definitions.

use std::borrow::Cow;
use std::collections::HashSet;
use std::fmt;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ScreenDefinition {
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub button_label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
    #[serde(default, skip_serializing_if = "ScreenKind::is_menu")]
    pub kind: ScreenKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub buttons: Option<Vec<ScreenButtonDefinition>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hud_labels: Vec<HudLabelDefinition>,
    /// A HUD widget that shows the available interaction's prompt with the
    /// key bound to its action, such as `[E]  Pull lever`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub interaction_prompt: Option<InteractionPrompt>,
}

/// Where a HUD screen shows the interaction prompt. See [`crate::interaction`].
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct InteractionPrompt {
    pub anchor: PromptAnchor,
    /// Logical pixels from the anchor point to the prompt, `[right, down]`,
    /// such as `[0, 48]` to sit below a centred reticle. Each is at most
    /// [`MAX_PROMPT_OFFSET`] either way.
    #[serde(default, skip_serializing_if = "is_origin")]
    pub offset: [i32; 2],
}

/// The furthest the interaction prompt may sit from its anchor along each
/// axis, in logical pixels.
pub const MAX_PROMPT_OFFSET: i32 = 4096;

fn is_origin(offset: &[i32; 2]) -> bool {
    *offset == [0, 0]
}

/// The point of the window the interaction prompt is placed from: a corner,
/// inset from the window's edges, or the centre, where a reticle sits.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum PromptAnchor {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
    Center,
}

/// The prompt as players read it: the bound key, `Hold` for a held
/// action, then what using it does.
pub fn prompt_text(key: &str, prompt: &str, hold: bool) -> String {
    if hold {
        format!("Hold [{key}]  {prompt}")
    } else {
        format!("[{key}]  {prompt}")
    }
}

pub const MAX_SCREEN_ELEMENTS: usize = 4;

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ScreenKind {
    #[default]
    Menu,
    Hud,
}

impl ScreenKind {
    fn is_menu(&self) -> bool {
        *self == Self::Menu
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ScreenButtonDefinition {
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_screen: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum HudAnchor {
    #[default]
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl HudAnchor {
    pub const ALL: [Self; 4] = [
        Self::TopLeft,
        Self::TopRight,
        Self::BottomLeft,
        Self::BottomRight,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::TopLeft => "Top left",
            Self::TopRight => "Top right",
            Self::BottomLeft => "Bottom left",
            Self::BottomRight => "Bottom right",
        }
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct HudLabelDefinition {
    pub id: String,
    pub text: String,
    #[serde(default)]
    pub anchor: HudAnchor,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub binding: Option<HudBinding>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct HudBinding {
    pub key: String,
    pub sample: HudValue,
}

impl HudBinding {
    /// A HUD key is a key the game publishes as declared state, such as
    /// `doors-opened` or `player.stamina`.
    pub fn valid_key(key: &str) -> bool {
        crate::declaration::valid_state_key(key)
    }
}

/// A named scalar published by a running game or supplied as an editor sample.
#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum HudValue {
    Integer(i64),
    Bool(bool),
    Text(String),
}

impl HudValue {
    /// Bound text values fit on one line in the HUD and inspector.
    pub fn is_valid(&self) -> bool {
        match self {
            Self::Text(text) => text.chars().count() <= 48 && !text.chars().any(char::is_control),
            Self::Integer(_) | Self::Bool(_) => true,
        }
    }
}

impl fmt::Display for HudValue {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Integer(value) => fmt::Display::fmt(value, formatter),
            Self::Bool(value) => fmt::Display::fmt(value, formatter),
            Self::Text(value) => fmt::Display::fmt(value, formatter),
        }
    }
}

impl HudLabelDefinition {
    /// The active live value, if its type and contents match this label's binding.
    pub fn live_value<'a>(&self, value: Option<&'a HudValue>) -> Option<&'a HudValue> {
        let binding = self.binding.as_ref()?;
        value.filter(|value| {
            value.is_valid()
                && std::mem::discriminant(*value) == std::mem::discriminant(&binding.sample)
        })
    }

    /// Render either the typed live value or the authored sample.
    pub fn display_text(&self, live: Option<&HudValue>) -> Cow<'_, str> {
        match self.binding.as_ref() {
            Some(binding) => {
                let value = self.live_value(live).unwrap_or(&binding.sample);
                Cow::Owned(format!("{}: {value}", self.text))
            }
            None => Cow::Borrowed(&self.text),
        }
    }
}

impl ScreenDefinition {
    /// Return the explicit focus order, or the single button that
    /// `button_label` and `action` describe when the screen lists none.
    pub fn menu_buttons(&self) -> Cow<'_, [ScreenButtonDefinition]> {
        match &self.buttons {
            Some(buttons) => Cow::Borrowed(buttons),
            None if self.button_label.is_empty() => Cow::Borrowed(&[]),
            None => Cow::Owned(vec![ScreenButtonDefinition {
                id: "primary".to_owned(),
                label: self.button_label.clone(),
                action: self.action.clone(),
                target_screen: None,
            }]),
        }
    }
}

pub(super) fn validate_screen(
    screen: &ScreenDefinition,
    menu_ids: &HashSet<&str>,
    actions: &HashSet<&str>,
) -> Result<(), &'static str> {
    use crate::pause_menu::valid_label;

    if !valid_label(&screen.title)
        || (screen.buttons.is_none()
            && !screen.button_label.is_empty()
            && !valid_label(&screen.button_label))
    {
        return Err("screen labels need 1 to 24 printable ASCII characters");
    }
    if screen.buttons.is_none() && screen.button_label.is_empty() && screen.action.is_some() {
        return Err("a legacy action requires a button label");
    }
    let buttons = screen.menu_buttons();
    if buttons.len() > MAX_SCREEN_ELEMENTS || screen.hud_labels.len() > MAX_SCREEN_ELEMENTS {
        return Err("a screen can have up to four buttons and four HUD labels");
    }
    let mut ids = HashSet::new();
    for button in buttons.iter() {
        if !crate::identity::valid_label(&button.id)
            || !ids.insert(&button.id)
            || !valid_label(&button.label)
        {
            return Err(
                "button IDs must be unique and labels need 1 to 24 printable ASCII characters",
            );
        }
        if button
            .action
            .as_deref()
            .is_some_and(|id| !actions.contains(id))
        {
            return Err("screen buttons must use a registered action ID");
        }
        if let Some(target) = button.target_screen.as_deref() {
            if target == screen.id || !menu_ids.contains(target) {
                return Err("screen buttons must target another menu screen");
            }
            if button.action.is_some() {
                return Err("a button must choose one action or screen transition");
            }
        }
    }
    if let Some(prompt) = &screen.interaction_prompt {
        if screen.kind != ScreenKind::Hud {
            return Err("only a HUD screen can show the interaction prompt");
        }
        if prompt
            .offset
            .iter()
            .any(|pixels| pixels.abs() > MAX_PROMPT_OFFSET)
        {
            return Err(
                "the interaction prompt's offset must be within 4096 logical pixels each way",
            );
        }
    }
    ids.clear();
    for label in &screen.hud_labels {
        if !crate::identity::valid_label(&label.id)
            || !ids.insert(&label.id)
            || !valid_label(&label.text)
        {
            return Err(
                "HUD label IDs must be unique and text needs 1 to 24 printable ASCII characters",
            );
        }
        if label.binding.as_ref().is_some_and(|binding| {
            !HudBinding::valid_key(&binding.key) || !binding.sample.is_valid()
        }) {
            return Err(
                "HUD bindings need a valid key of up to 64 bytes and a valid scalar sample",
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hud_binding_uses_typed_live_values_and_preserves_static_labels() {
        let mut label: HudLabelDefinition =
            serde_json::from_str(r#"{"id":"doors","text":"Doors"}"#).unwrap();
        assert_eq!(label.display_text(Some(&HudValue::Integer(3))), "Doors");

        label.binding = Some(HudBinding {
            key: "doors-opened".into(),
            sample: HudValue::Integer(1),
        });
        let round_tripped: HudLabelDefinition =
            serde_json::from_slice(&serde_json::to_vec(&label).unwrap()).unwrap();
        assert_eq!(round_tripped, label);
        assert_eq!(label.display_text(None), "Doors: 1");
        assert_eq!(label.display_text(Some(&HudValue::Integer(3))), "Doors: 3");
        assert_eq!(label.display_text(Some(&HudValue::Bool(true))), "Doors: 1");
    }

    #[test]
    fn the_prompt_can_sit_below_the_centre_within_its_offset_limit() {
        let mut screen: ScreenDefinition = serde_json::from_str(
            r#"{"id":"play","title":"Play","kind":"hud",
                "interaction_prompt":{"anchor":"center","offset":[0,48]}}"#,
        )
        .unwrap();
        let empty = HashSet::new();
        let prompt = screen.interaction_prompt.clone().unwrap();
        assert_eq!(prompt.anchor, PromptAnchor::Center);
        assert_eq!(prompt.offset, [0, 48]);
        assert!(validate_screen(&screen, &empty, &empty).is_ok());
        let corner: InteractionPrompt =
            serde_json::from_str(r#"{"anchor":"bottom-left"}"#).unwrap();
        assert_eq!(corner.offset, [0, 0]);
        assert_eq!(
            serde_json::to_string(&corner).unwrap(),
            r#"{"anchor":"bottom-left"}"#
        );
        screen.interaction_prompt = Some(InteractionPrompt {
            anchor: PromptAnchor::Center,
            offset: [0, -5000],
        });
        assert!(validate_screen(&screen, &empty, &empty).is_err());
        let fraction =
            serde_json::from_str::<InteractionPrompt>(r#"{"anchor":"center","offset":[0,0.5]}"#);
        assert!(fraction.is_err(), "offsets are whole pixels");
    }

    #[test]
    fn invalid_hud_sample_or_key_is_rejected() {
        let mut screen: ScreenDefinition = serde_json::from_str(
            r#"{"id":"status","title":"Status","kind":"hud","hud_labels":[
                {"id":"door","text":"Door","binding":{"key":"door-state","sample":"Closed"}}
            ]}"#,
        )
        .unwrap();
        let empty = HashSet::new();
        assert!(validate_screen(&screen, &empty, &empty).is_ok());
        let binding = screen.hud_labels[0].binding.as_mut().unwrap();
        binding.sample = HudValue::Text("Open\nClosed".into());
        assert!(validate_screen(&screen, &empty, &empty).is_err());

        let binding = screen.hud_labels[0].binding.as_mut().unwrap();
        binding.sample = HudValue::Bool(false);
        binding.key = "Door State".into();
        assert!(validate_screen(&screen, &empty, &empty).is_err());
    }
}
