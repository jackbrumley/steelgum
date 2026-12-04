use gpui::{Context, FocusHandle};
use steelgum::project::{
    HudAnchor, HudBinding, HudLabelDefinition, HudValue, MAX_SCREEN_ELEMENTS,
    ScreenButtonDefinition, ScreenDefinition, ScreenKind,
};

use super::ReviewWindow;
use crate::ui::LineInput;

pub(in crate::editor) struct ScreenDraft {
    pub(super) original: ScreenDefinition,
    pub(super) title: LineInput,
    pub(super) buttons: Vec<(ScreenButtonDefinition, LineInput)>,
    pub(super) labels: Vec<HudLabelDraft>,
    pub(super) title_focus: FocusHandle,
    pub(super) label_focus: FocusHandle,
    pub(super) binding_key_focus: FocusHandle,
    pub(super) binding_sample_focus: FocusHandle,
    pub(super) kind: ScreenKind,
    pub(super) selected: Option<usize>,
    pub(super) issue: Option<String>,
}

pub(super) struct HudLabelDraft {
    id: String,
    pub(super) anchor: HudAnchor,
    pub(super) text: LineInput,
    pub(super) binding: Option<HudBindingDraft>,
}

pub(super) struct HudBindingDraft {
    pub(super) key: LineInput,
    pub(super) sample: LineInput,
    pub(super) kind: HudSampleKind,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum HudSampleKind {
    Number,
    Boolean,
    Text,
}

impl HudSampleKind {
    pub(super) fn initial(self) -> HudValue {
        match self {
            Self::Number => HudValue::Integer(0),
            Self::Boolean => HudValue::Bool(false),
            Self::Text => HudValue::Text(String::new()),
        }
    }
}

impl HudBindingDraft {
    pub(super) fn new(key: String, sample: HudValue) -> Self {
        let kind = match sample {
            HudValue::Integer(_) => HudSampleKind::Number,
            HudValue::Bool(_) => HudSampleKind::Boolean,
            HudValue::Text(_) => HudSampleKind::Text,
        };
        Self {
            key: LineInput::new(key),
            sample: LineInput::new(sample.to_string()),
            kind,
        }
    }

    pub(super) fn value(&self) -> Result<HudBinding, &'static str> {
        let key = self.key.text();
        if !HudBinding::valid_key(key) {
            return Err(
                "Enter a binding key with lowercase letters, digits, dashes or underscores",
            );
        }
        let text = self.sample.text();
        let sample = match self.kind {
            HudSampleKind::Number => HudValue::Integer(
                text.parse()
                    .map_err(|_| "Enter a whole number for the preview sample")?,
            ),
            HudSampleKind::Boolean => HudValue::Bool(
                text.parse()
                    .map_err(|_| "Enter true or false for the preview sample")?,
            ),
            HudSampleKind::Text => HudValue::Text(text.to_owned()),
        };
        if !sample.is_valid() {
            return Err("Enter a preview sample of up to 48 characters on one line");
        }
        Ok(HudBinding {
            key: key.to_owned(),
            sample,
        })
    }
}

impl ScreenDraft {
    pub(super) fn new(screen: ScreenDefinition, cx: &mut Context<ReviewWindow>) -> Self {
        let buttons = screen
            .menu_buttons()
            .iter()
            .cloned()
            .map(|item| {
                let input = LineInput::new(item.label.clone());
                (item, input)
            })
            .collect();
        let labels = screen
            .hud_labels
            .iter()
            .map(|label| HudLabelDraft {
                id: label.id.clone(),
                anchor: label.anchor,
                text: LineInput::new(label.text.clone()),
                binding: label.binding.as_ref().map(|binding| {
                    HudBindingDraft::new(binding.key.clone(), binding.sample.clone())
                }),
            })
            .collect();
        Self {
            title: LineInput::new(screen.title.clone()),
            kind: screen.kind,
            original: screen,
            buttons,
            labels,
            title_focus: cx.focus_handle(),
            label_focus: cx.focus_handle(),
            binding_key_focus: cx.focus_handle(),
            binding_sample_focus: cx.focus_handle(),
            selected: None,
            issue: None,
        }
    }

    pub(in crate::editor) fn has_changes(&self) -> bool {
        self.original != self.value() || self.binding_issue().is_some()
    }

    pub(super) fn binding_issue(&self) -> Option<String> {
        self.labels.iter().find_map(|label| {
            let message = label.binding.as_ref()?.value().err()?;
            Some(format!("HUD label {:?}. {message}", label.text.text()))
        })
    }

    pub(in crate::editor) fn value(&self) -> ScreenDefinition {
        let mut screen = self.original.clone();
        screen.title = self.title.text().to_owned();
        screen.kind = self.kind;
        let buttons: Vec<_> = self
            .buttons
            .iter()
            .map(|(button, input)| ScreenButtonDefinition {
                label: input.text().to_owned(),
                ..button.clone()
            })
            .collect();
        screen.hud_labels = self
            .labels
            .iter()
            .map(|label| HudLabelDefinition {
                id: label.id.clone(),
                text: label.text.text().to_owned(),
                anchor: label.anchor,
                binding: label
                    .binding
                    .as_ref()
                    .and_then(|binding| binding.value().ok()),
            })
            .collect();
        if screen.buttons.is_some() {
            screen.buttons = Some(buttons);
            return screen;
        }
        match buttons.as_slice() {
            [button] if button.id == "primary" && button.target_screen.is_none() => {
                screen.button_label = button.label.clone();
                screen.action = button.action.clone();
            }
            [] if screen.button_label.is_empty() => {}
            _ => {
                screen.button_label.clear();
                screen.action = None;
                screen.buttons = Some(buttons);
            }
        }
        screen
    }

    pub(super) fn element_count(&self) -> usize {
        match self.kind {
            ScreenKind::Menu => self.buttons.len(),
            ScreenKind::Hud => self.labels.len(),
        }
    }

    pub(super) fn element_input(&mut self) -> Option<&mut LineInput> {
        let index = self.selected?;
        match self.kind {
            ScreenKind::Menu => self.buttons.get_mut(index).map(|(_, input)| input),
            ScreenKind::Hud => self.labels.get_mut(index).map(|label| &mut label.text),
        }
    }

    pub(super) fn selected_hud_binding(&mut self) -> Option<&mut HudBindingDraft> {
        self.labels.get_mut(self.selected?)?.binding.as_mut()
    }

    pub(super) fn add_element(&mut self) {
        let index = self.element_count();
        if index >= MAX_SCREEN_ELEMENTS {
            return;
        }
        match self.kind {
            ScreenKind::Menu => {
                let id = next_id(
                    "button",
                    self.buttons.iter().map(|(item, _)| item.id.as_str()),
                );
                let label = "New button".to_owned();
                self.buttons.push((
                    ScreenButtonDefinition {
                        id,
                        label: label.clone(),
                        action: None,
                        target_screen: None,
                    },
                    LineInput::new(label),
                ));
            }
            ScreenKind::Hud => {
                let id = next_id("label", self.labels.iter().map(|item| item.id.as_str()));
                self.labels.push(HudLabelDraft {
                    id,
                    anchor: HudAnchor::TopLeft,
                    text: LineInput::new("New label".to_owned()),
                    binding: None,
                });
            }
        }
        self.selected = Some(index);
    }

    pub(super) fn move_button(&mut self, offset: isize) {
        let Some(index) = self.selected else { return };
        if let Some(next) = index
            .checked_add_signed(offset)
            .filter(|next| *next < self.buttons.len())
        {
            self.buttons.swap(index, next);
            self.selected = Some(next);
        }
    }

    pub(super) fn remove_element(&mut self) {
        let Some(index) = self.selected.take() else {
            return;
        };
        match self.kind {
            ScreenKind::Menu => {
                self.buttons.remove(index);
            }
            ScreenKind::Hud => {
                self.labels.remove(index);
            }
        }
    }
}

fn next_id<'a>(prefix: &str, current: impl Iterator<Item = &'a str> + Clone) -> String {
    let mut number = 1;
    loop {
        let id = format!("{prefix}-{number}");
        if !current.clone().any(|value| value == id) {
            return id;
        }
        number += 1;
    }
}
