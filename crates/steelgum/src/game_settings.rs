//! Numeric settings a game explicitly exposes for editing.
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GameSetting {
    pub id: String,
    pub label: String,
    pub unit: String,
    pub min: f32,
    pub max: f32,
    pub default: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<f32>,
}

impl GameSetting {
    pub fn effective_value(&self) -> f32 {
        self.value.unwrap_or(self.default)
    }
}

pub(crate) fn validate(settings: &[GameSetting]) -> Result<(), &'static str> {
    let mut ids = HashSet::new();
    if settings.len() > 64
        || settings.iter().any(|setting| {
            !crate::identity::valid_label(&setting.id)
                || !ids.insert(&setting.id)
                || setting.label.trim().is_empty()
                || setting
                    .label
                    .chars()
                    .chain(setting.unit.chars())
                    .any(char::is_control)
                || !setting.min.is_finite()
                || !setting.max.is_finite()
                || !(setting.min..=setting.max).contains(&setting.default)
                || !(setting.min..=setting.max).contains(&setting.effective_value())
        })
    {
        return Err(
            "game settings need unique IDs, labels, and finite values within their declared bounds",
        );
    }
    Ok(())
}
