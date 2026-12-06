use std::collections::{BTreeMap, VecDeque};
use std::io::{BufRead, BufReader, Read};

use anyhow::Result;
use steelgum::{
    project::HudValue,
    telemetry::{MAX_SCENE_EVENTS, Packet, SceneEvent, TelemetryPacket},
};
use steelgum_platform::error_chain::ErrorChain;

use super::{Job, JobControl, ReviewWindow, RunState};

#[derive(Clone, Default)]
pub(in crate::editor) struct SessionTelemetry {
    revision: u64,
    events: VecDeque<SceneEvent>,
    hud: BTreeMap<String, HudValue>,
}

impl SessionTelemetry {
    fn accept(&mut self, packet: Packet) {
        match packet {
            Packet::Scene { event } => {
                if self.events.len() == MAX_SCENE_EVENTS {
                    self.events.pop_front();
                }
                self.events.push_back(event);
            }
            Packet::Hud { values } => {
                if self.hud == values {
                    return;
                }
                self.hud = values;
            }
        }
        self.revision = self.revision.wrapping_add(1);
    }
}

/// Read a running game's output: telemetry packets update the session,
/// and every other line joins the log. A refused packet is logged once
/// per reason, so a game from another Steelgum build is named without
/// flooding the log with one line per tick.
pub(super) fn read_player_diagnostics(input: impl Read, control: &JobControl) -> Result<()> {
    let mut last_refusal: Option<String> = None;
    for bytes in BufReader::new(input).split(b'\n') {
        let bytes = bytes?;
        let line = String::from_utf8_lossy(bytes.strip_suffix(b"\r").unwrap_or(&bytes));
        match TelemetryPacket::from_line(&line) {
            Some(Ok(packet)) => {
                if let Ok(mut session) = control.0.telemetry.lock() {
                    session.accept(packet);
                }
            }
            Some(Err(error)) => {
                let reason = ErrorChain(&error).to_string();
                if last_refusal.as_deref() != Some(reason.as_str()) {
                    control.record(format!("Ignored a runtime telemetry packet: {reason}"));
                    last_refusal = Some(reason);
                }
            }
            None => {
                eprintln!("{line}");
                control.record(line.into_owned());
            }
        }
    }
    Ok(())
}

impl ReviewWindow {
    pub(in crate::editor) fn sync_session_telemetry(&mut self, control: &JobControl) -> bool {
        let Ok(session) = control.0.telemetry.lock() else {
            return false;
        };
        if self.session_telemetry.revision == session.revision {
            return false;
        }
        self.session_telemetry = session.clone();
        true
    }

    pub(in crate::editor) fn live_scene_events(&self) -> Vec<SceneEvent> {
        self.session_telemetry.events.iter().cloned().collect()
    }

    pub(in crate::editor) fn live_state(&self) -> &BTreeMap<String, HudValue> {
        &self.session_telemetry.hud
    }

    pub(in crate::editor) fn live_hud_value(&self, key: &str) -> Option<&HudValue> {
        if matches!(self.run_state, RunState::Running(Job::Play)) {
            self.session_telemetry.hud.get(key)
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preserves_plain_logs_and_updates_hud_without_duplicates() -> Result<()> {
        let control = JobControl::default();
        let values = BTreeMap::from([("doors-opened".to_owned(), HudValue::Integer(1))]);
        let hud = TelemetryPacket::line(Packet::Hud { values })?;
        let prefix = steelgum::telemetry::PREFIX;
        let other_build = format!(r#"{prefix}{{"type":"hud","values":{{}}}}"#);
        let input =
            format!("Started\n{hud}\n{hud}\n{prefix}broken\n{other_build}\n{other_build}\n");
        read_player_diagnostics(input.as_bytes(), &control)?;
        let session = control.0.telemetry.lock().unwrap();
        assert_eq!(session.hud.get("doors-opened"), Some(&HudValue::Integer(1)));
        assert_eq!(session.revision, 1);
        let output = control.output();
        assert!(output.contains("Started"));
        assert!(!output.contains(prefix));
        assert_eq!(
            output.matches("Rebuild both programs").count(),
            1,
            "{output}"
        );
        Ok(())
    }
}
