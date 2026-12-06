//! Read-only diagnostics sent by games to a Steelgum play session.

use std::collections::BTreeMap;
use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::project::{HudBinding, HudValue};

pub const PREFIX: &str = "STEELGUM_TELEMETRY ";
pub const MAX_LINE_BYTES: usize = 8192;
pub const MAX_SCENE_EVENTS: usize = 256;

#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
pub struct SceneEvent {
    pub tick: u32,
    pub scene: PathBuf,
    pub kind: String,
    pub label: String,
    /// The label of the object the event concerns.
    pub object: Option<String>,
    /// The UUID of that object, beside its label, once the scene gives its
    /// objects UUIDs (step F1 of `docs/data-formats.md`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object_uuid: Option<crate::identity::Uuid>,
    pub position: Option<[f32; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scene_sha256: Option<String>,
}

impl SceneEvent {
    pub fn is_valid(&self) -> bool {
        crate::project::validate_relative(&self.scene).is_ok()
            && self.scene.to_str().is_some()
            && self.kind.len() <= 64
            && crate::identity::valid_label(&self.kind)
            && !self.label.trim().is_empty()
            && self.label.len() <= 256
            && !self.label.chars().any(char::is_control)
            && self
                .object
                .as_deref()
                .is_none_or(|id| id.len() <= 128 && crate::identity::valid_label(id))
            && self
                .position
                .is_none_or(|position| position.iter().all(|value| value.is_finite()))
            && self.scene_sha256.as_deref().is_none_or(|hash| {
                hash.len() == 64 && hash.bytes().all(|byte| byte.is_ascii_hexdigit())
            })
    }
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Packet {
    Scene { event: SceneEvent },
    Hud { values: BTreeMap<String, HudValue> },
}

impl Packet {
    pub fn from_line(line: &str) -> Option<Self> {
        let payload = line.strip_prefix(PREFIX)?;
        if payload.len() > MAX_LINE_BYTES {
            return None;
        }
        let packet = serde_json::from_str::<Self>(payload).ok()?;
        match &packet {
            Self::Scene { event } if event.is_valid() => Some(packet),
            Self::Hud { values }
                if values.len() <= 64
                    && values
                        .iter()
                        .all(|(key, value)| HudBinding::valid_key(key) && value.is_valid()) =>
            {
                Some(packet)
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_runtime_records_at_the_protocol_boundary() {
        let valid = r#"{"type":"scene","event":{"tick":5,"scene":"scenes/room.json","kind":"door-opened","label":"Door opened","object":"door","position":[0,1,0]}}"#;
        assert!(matches!(
            Packet::from_line(&format!("{PREFIX}{valid}")),
            Some(Packet::Scene { .. })
        ));
        assert!(
            Packet::from_line(&format!(
                "{PREFIX}{}",
                valid.replace("scenes/room.json", "../room.json")
            ))
            .is_none()
        );
        assert!(
            Packet::from_line(&format!("{PREFIX}{}", " ".repeat(MAX_LINE_BYTES + 1))).is_none()
        );
        assert!(matches!(
            Packet::from_line(&format!(
                r#"{PREFIX}{{"type":"hud","values":{{"doors-opened":1}}}}"#
            )),
            Some(Packet::Hud { .. })
        ));
        assert!(Packet::from_line(valid).is_none());
    }
}
