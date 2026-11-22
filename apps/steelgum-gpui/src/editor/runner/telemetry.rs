use std::collections::{BTreeMap, VecDeque};
use std::io::{BufRead, BufReader, Read};

use anyhow::Result;
use steelgum::{
    project::HudValue,
    telemetry::{MAX_SCENE_EVENTS, PREFIX, Packet, SceneEvent},
};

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

pub(super) fn read_player_diagnostics(input: impl Read, control: &JobControl) -> Result<()> {
    for bytes in BufReader::new(input).split(b'\n') {
        let bytes = bytes?;
        let line = String::from_utf8_lossy(bytes.strip_suffix(b"\r").unwrap_or(&bytes));
        if let Some(packet) = Packet::from_line(&line) {
            if let Ok(mut session) = control.0.telemetry.lock() {
                session.accept(packet);
            }
        } else if line.starts_with(PREFIX) {
            control.record("Ignored an invalid runtime telemetry record".into());
        } else {
            eprintln!("{line}");
            control.record(line.into_owned());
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
        let hud = format!(r#"{PREFIX}{{"type":"hud","values":{{"doors-opened":1}}}}"#);
        let input = format!("Started\n{hud}\n{hud}\n{PREFIX}broken\n");
        read_player_diagnostics(input.as_bytes(), &control)?;
        let session = control.0.telemetry.lock().unwrap();
        assert_eq!(session.hud.get("doors-opened"), Some(&HudValue::Integer(1)));
        assert_eq!(session.revision, 1);
        assert!(control.output().contains("Started"));
        assert!(!control.output().contains(PREFIX));
        Ok(())
    }
}
