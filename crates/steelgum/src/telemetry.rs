//! Read-only diagnostics sent by games to a Steelgum play session.
//!
//! A runner writes each packet as one line on standard error:
//! [`PREFIX`] followed by a [`TelemetryPacket`], the exchange kind
//! `steelgum.telemetry-packet`. Every packet carries the full header. A
//! header costs about 50 bytes on a line of up to [`MAX_LINE_BYTES`], and a
//! runner sends a few lines per tick at most, so the header stays cheap.
//! Each line can then be read on its own: a reader that joins late, misses
//! a line or restarts never depends on an earlier session-start packet, and
//! a game from another Steelgum build is named on its first line.

use std::collections::BTreeMap;
use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::kinds::{
    EngineKind, KindContext, KindId, Location, Problem, Scope, TextLayout, Unheaded,
};
use crate::project::{HudBinding, HudValue};
use steelgum_platform::error_chain::ErrorChain;

pub const PREFIX: &str = "STEELGUM_TELEMETRY ";
pub const MAX_LINE_BYTES: usize = 8192;
pub const MAX_SCENE_EVENTS: usize = 256;
/// HUD values one packet may carry.
const MAX_HUD_VALUES: usize = 64;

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

/// What a packet reports.
#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Packet {
    /// Something that happened in a scene, such as a door opening.
    Scene { event: SceneEvent },
    /// The game's current HUD values, by key.
    Hud { values: BTreeMap<String, HudValue> },
}

impl Packet {
    /// Why the packet breaks the protocol's limits, if it does.
    fn problem(&self) -> Option<&'static str> {
        match self {
            Self::Scene { event } if !event.is_valid() => Some("the scene event is not valid"),
            Self::Hud { values } if values.len() > MAX_HUD_VALUES => {
                Some("the packet carries more than 64 HUD values")
            }
            Self::Hud { values }
                if !values
                    .iter()
                    .all(|(key, value)| HudBinding::valid_key(key) && value.is_valid()) =>
            {
                Some("a HUD key or value is not valid")
            }
            Self::Scene { .. } | Self::Hud { .. } => None,
        }
    }
}

/// One telemetry line's JSON: the header and the packet.
#[derive(Clone, Debug, Deserialize, JsonSchema, PartialEq, Serialize)]
pub struct TelemetryPacket {
    kind: String,
    version: u32,
    #[serde(flatten)]
    pub packet: Packet,
}

impl EngineKind for TelemetryPacket {
    const ID: KindId = KindId::new("steelgum.telemetry-packet");
    const VERSION: u32 = 1;
    const LABEL: &'static str = "Telemetry packet";
    const DESCRIPTION: &'static str =
        "A scene event or the HUD values a running game reports to the editor, one per line.";
    const LOCATION: Location = Location::Exchange(
        "one line on a game runner's standard error, after STEELGUM_TELEMETRY and a space",
    );
    const SCOPE: Scope = Scope::Exchange;
    const UNHEADED: Unheaded = Unheaded::None;
    const LAYOUT: TextLayout = TextLayout::Compact;

    fn check(&self, _: &KindContext<'_>) -> Vec<Problem> {
        self.packet
            .problem()
            .map(|message| Problem {
                pointer: String::new(),
                message: message.to_owned(),
            })
            .into_iter()
            .collect()
    }

    /// An exchange file is not project data and names no project file.
    fn named_files(&self) -> Vec<crate::kinds::NamedFile> {
        Vec::new()
    }
}

/// Why a telemetry line is not one this Steelgum reads.
#[derive(Debug, thiserror::Error)]
pub enum TelemetryError {
    #[error("the line is longer than {MAX_LINE_BYTES} bytes")]
    TooLong,
    #[error("{0}")]
    Packet(String),
}

impl TelemetryPacket {
    /// The text of one telemetry line, prefix included, for a runner to
    /// write on standard error.
    pub fn line(packet: Packet) -> serde_json::Result<String> {
        let packet = Self {
            kind: Self::ID.as_str().to_owned(),
            version: Self::VERSION,
            packet,
        };
        Ok(format!("{PREFIX}{}", serde_json::to_string(&packet)?))
    }

    /// Read one line of a runner's output: `None` when it is not a
    /// telemetry line, otherwise the packet or why it was refused, such as
    /// a packet from another Steelgum build.
    pub fn from_line(line: &str) -> Option<Result<Packet, TelemetryError>> {
        let payload = line.strip_prefix(PREFIX)?;
        Some(Self::read(payload))
    }

    fn read(payload: &str) -> Result<Packet, TelemetryError> {
        if payload.len() > MAX_LINE_BYTES {
            return Err(TelemetryError::TooLong);
        }
        fn refused(error: &(dyn std::error::Error + 'static)) -> TelemetryError {
            TelemetryError::Packet(ErrorChain(error).to_string())
        }
        let value =
            crate::json_text::parse_value(payload.as_bytes()).map_err(|error| refused(&error))?;
        // The header alone, not the whole schema: a runner sends packets
        // every tick, and `Packet::problem` checks the limits that matter.
        let kind = crate::kinds::engine_kind::<Self>().map_err(|error| refused(&error))?;
        kind.require_current(&value)
            .map_err(|error| refused(&error))?;
        let packet: Self = serde_json::from_value(value).map_err(|error| refused(&error))?;
        match packet.packet.problem() {
            Some(problem) => Err(TelemetryError::Packet(problem.to_owned())),
            None => Ok(packet.packet),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(json: &str) -> Result<Packet, String> {
        TelemetryPacket::from_line(&format!("{PREFIX}{json}"))
            .expect("a telemetry line")
            .map_err(|error| ErrorChain(&error).to_string())
    }

    #[test]
    fn validates_runtime_records_at_the_protocol_boundary() {
        let event = serde_json::json!({"tick":5,"scene":"scenes/room.json","kind":"door-opened","label":"Door opened","object":"door","position":[0.0,1.0,0.0]});
        let event: SceneEvent = serde_json::from_value(event).unwrap();
        let line = TelemetryPacket::line(Packet::Scene {
            event: event.clone(),
        })
        .unwrap();
        assert!(line.starts_with(r#"STEELGUM_TELEMETRY {"kind":"steelgum.telemetry-packet","version":1,"type":"scene""#), "{line}");
        assert_eq!(
            TelemetryPacket::from_line(&line).unwrap().unwrap(),
            Packet::Scene {
                event: event.clone()
            }
        );
        let outside = Packet::Scene {
            event: SceneEvent {
                scene: "../room.json".into(),
                ..event
            },
        };
        let outside = TelemetryPacket::line(outside).unwrap();
        assert!(TelemetryPacket::from_line(&outside).unwrap().is_err());
        assert!(matches!(
            read(&" ".repeat(MAX_LINE_BYTES + 1)),
            Err(message) if message.contains("longer")
        ));
        let hud = r#"{"kind":"steelgum.telemetry-packet","version":1,"type":"hud","values":{"doors-opened":1}}"#;
        assert!(matches!(read(hud), Ok(Packet::Hud { .. })));
        assert!(TelemetryPacket::from_line(hud).is_none());
    }

    #[test]
    fn a_packet_from_another_build_is_refused_by_name() {
        for json in [
            r#"{"type":"hud","values":{"doors-opened":1}}"#,
            r#"{"kind":"steelgum.telemetry-packet","version":2,"type":"hud","values":{}}"#,
        ] {
            let message = read(json).unwrap_err();
            assert!(message.contains("ebuild both programs"), "{message}");
        }
    }
}
