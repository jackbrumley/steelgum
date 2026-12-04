//! Rows for the Agents panel: entries grouped by MCP session and agent label,
//! each with a stable colour. Plain Rust, independent of the UI.

use super::{Entry, Session};

/// One MCP server process and everything it logged, newest entry first.
#[derive(Debug, PartialEq)]
pub(crate) struct SessionGroup<'a> {
    pub(crate) key: String,
    /// What a person scans for: the agent labels, or else the client's folder.
    pub(crate) title: String,
    /// The client and process, such as "claude-code 2.1 · PID 4120".
    pub(crate) detail: String,
    pub(crate) colour: u32,
    pub(crate) entries: Vec<&'a Entry>,
    /// Calls that named an agent, grouped by that label, newest first.
    pub(crate) agents: Vec<AgentGroup<'a>>,
}

/// The calls of one labelled agent, such as a subagent, within a session.
#[derive(Debug, PartialEq)]
pub(crate) struct AgentGroup<'a> {
    pub(crate) key: String,
    pub(crate) label: String,
    pub(crate) colour: u32,
    pub(crate) entries: Vec<&'a Entry>,
}

impl SessionGroup<'_> {
    pub(crate) fn latest(&self) -> &Entry {
        self.entries[0]
    }
}

impl AgentGroup<'_> {
    pub(crate) fn latest(&self) -> &Entry {
        self.entries[0]
    }
}

/// Group a log, oldest entry first, into sessions with the most recent activity first.
pub(crate) fn group(entries: &[Entry]) -> Vec<SessionGroup<'_>> {
    let mut sessions: Vec<SessionGroup<'_>> = Vec::new();
    for entry in entries.iter().rev() {
        let key = entry.session.key();
        let index = match sessions.iter().position(|session| session.key == key) {
            Some(index) => index,
            None => {
                sessions.push(SessionGroup {
                    title: String::new(),
                    detail: session_name(&entry.session),
                    colour: colour(&key),
                    key,
                    entries: Vec::new(),
                    agents: Vec::new(),
                });
                sessions.len() - 1
            }
        };
        let session = &mut sessions[index];
        session.entries.push(entry);
        let Some(label) = &entry.session.agent else {
            continue;
        };
        match session
            .agents
            .iter_mut()
            .find(|agent| agent.label == *label)
        {
            Some(agent) => agent.entries.push(entry),
            None => {
                let key = format!("{}/{label}", session.key);
                session.agents.push(AgentGroup {
                    colour: colour(&key),
                    key,
                    label: label.clone(),
                    entries: vec![entry],
                });
            }
        }
    }
    for session in &mut sessions {
        session.title = session_title(session);
    }
    sessions
}

/// The labels of the session's agents, newest first, or else the folder the
/// client works in, or else the client's name.
fn session_title(session: &SessionGroup<'_>) -> String {
    if !session.agents.is_empty() {
        let labels: Vec<&str> = session
            .agents
            .iter()
            .map(|agent| agent.label.as_str())
            .collect();
        return labels.join(", ");
    }
    let latest = &session.latest().session;
    latest
        .client_directory
        .as_deref()
        .and_then(|folder| folder.file_name().or(Some(folder.as_os_str())))
        .map(|folder| folder.to_string_lossy().into_owned())
        .or_else(|| latest.client.as_ref().map(|client| client.name.clone()))
        .unwrap_or_else(|| "Unknown client".to_owned())
}

/// The colour of the row an entry appears under: its agent's, or its session's.
pub(crate) fn entry_colour(entry: &Entry) -> u32 {
    let key = entry.session.key();
    match &entry.session.agent {
        Some(label) => colour(&format!("{key}/{label}")),
        None => colour(&key),
    }
}

/// The client and process that identify a session, such as "claude-code 2.1 · PID 4120":
/// the client's process when known, or else the server's.
pub(crate) fn session_name(session: &Session) -> String {
    let client = session.client.as_ref().map_or_else(
        || "Unknown client".to_owned(),
        |client| match &client.version {
            Some(version) => format!("{} {version}", client.name),
            None => client.name.clone(),
        },
    );
    format!(
        "{client} · PID {}",
        session.parent_pid.unwrap_or(session.server_pid)
    )
}

/// A stable, readable colour for a session or agent key, as `0xRRGGBB`.
///
/// The hue comes from an FNV-1a hash, which does not change between Rust
/// versions or runs, so a session keeps its colour across editor restarts.
pub(crate) fn colour(key: &str) -> u32 {
    let hash = key.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    });
    let hue = (hash % 360) as f32;
    // Medium saturation and lightness read on both light and dark panels.
    let [red, green, blue] = hsl_to_rgb(hue, 0.62, 0.55);
    u32::from_be_bytes([0, red, green, blue])
}

fn hsl_to_rgb(hue: f32, saturation: f32, lightness: f32) -> [u8; 3] {
    let chroma = (1. - (2. * lightness - 1.).abs()) * saturation;
    let sector = hue / 60.;
    let second = chroma * (1. - (sector % 2. - 1.).abs());
    let (red, green, blue) = match sector as u32 {
        0 => (chroma, second, 0.),
        1 => (second, chroma, 0.),
        2 => (0., chroma, second),
        3 => (0., second, chroma),
        4 => (second, 0., chroma),
        _ => (chroma, 0., second),
    };
    let base = lightness - chroma / 2.;
    [red, green, blue].map(|channel| ((channel + base) * 255.).round().clamp(0., 255.) as u8)
}

#[cfg(test)]
mod tests {
    use super::super::Client;
    use super::*;

    fn entry(seq: u64, pid: u32, agent: Option<&str>) -> Entry {
        Entry {
            seq,
            at: format!("2026-12-04T10:00:{seq:02}+10:00"),
            session: Session {
                server_pid: pid + 1,
                server_started: "2026-12-04T09:00:00.000+10:00".to_owned(),
                parent_pid: Some(pid),
                client: Some(Client {
                    name: "claude-code".to_owned(),
                    version: Some("2.1".to_owned()),
                }),
                agent: agent.map(str::to_owned),
                client_directory: None,
            },
            tool: "steelgum_scene".to_owned(),
            summary: format!("call {seq}"),
            error: None,
            scene: None,
            objects: Vec::new(),
            images: Vec::new(),
            studio: None,
            pruned_images: 0,
        }
    }

    #[test]
    fn groups_sessions_and_agents_newest_first() {
        let entries = [
            entry(1, 100, None),
            entry(2, 200, Some("roof-check")),
            entry(3, 100, Some("gait")),
            entry(4, 200, None),
            entry(5, 200, Some("roof-check")),
            entry(6, 100, Some("gait")),
            entry(7, 200, Some("walls")),
        ];
        let sessions = group(&entries);
        assert_eq!(sessions.len(), 2);
        let (first, second) = (&sessions[0], &sessions[1]);
        assert_eq!(first.detail, "claude-code 2.1 · PID 200");
        assert_eq!(first.title, "walls, roof-check");
        assert_eq!(first.latest().seq, 7);
        let seqs = |entries: &[&Entry]| entries.iter().map(|entry| entry.seq).collect::<Vec<_>>();
        assert_eq!(seqs(&first.entries), [7, 5, 4, 2]);
        let labels: Vec<_> = first.agents.iter().map(|agent| &agent.label).collect();
        assert_eq!(labels, ["walls", "roof-check"]);
        assert_eq!(seqs(&first.agents[1].entries), [5, 2]);
        assert_eq!(second.latest().seq, 6);
        assert_eq!(second.agents[0].latest().summary, "call 6");
        assert_ne!(first.agents[0].key, first.agents[1].key);
        assert_eq!(entry_colour(&entries[6]), first.agents[0].colour);
        assert_eq!(entry_colour(&entries[3]), first.colour);
    }

    #[test]
    fn a_restarted_worker_stays_in_its_client_session() {
        let mut restarted = entry(2, 100, None);
        restarted.session.server_pid = 555;
        restarted.session.server_started = "2026-12-04T11:00:00.000+10:00".to_owned();
        let entries = [entry(1, 100, None), restarted];
        assert_eq!(group(&entries).len(), 1);
    }

    #[test]
    fn without_a_client_pid_a_server_that_reuses_a_pid_is_a_new_session() {
        let mut first = entry(1, 100, None);
        first.session.parent_pid = None;
        let mut restarted = first.clone();
        restarted.seq = 2;
        restarted.session.server_started = "2026-12-04T11:00:00.000+10:00".to_owned();
        restarted.session.client = None;
        let entries = [first, restarted];
        let sessions = group(&entries);
        assert_eq!(sessions.len(), 2);
        assert_eq!(sessions[0].detail, "Unknown client · PID 101");
        assert_eq!(sessions[0].title, "Unknown client");
        assert_eq!(sessions[1].title, "claude-code");
        assert_ne!(sessions[0].colour, sessions[1].colour);
    }

    #[test]
    fn an_unlabelled_session_is_named_by_its_client_folder() {
        let mut call = entry(1, 100, None);
        call.session.client_directory = Some("/home/jack/Coding/groundsector".into());
        let sessions = group(std::slice::from_ref(&call));
        assert_eq!(sessions[0].title, "groundsector");
        assert_eq!(sessions[0].detail, "claude-code 2.1 · PID 100");
    }

    #[test]
    fn colours_are_stable_and_readable() {
        assert_eq!(colour("100@start"), colour("100@start"));
        let colours: std::collections::HashSet<_> = (0..50)
            .map(|index| colour(&format!("{index}@start")))
            .collect();
        assert!(colours.len() > 40, "{} distinct colours", colours.len());
        for value in colours {
            let [_, red, green, blue] = value.to_be_bytes();
            let brightest = red.max(green).max(blue);
            let darkest = red.min(green).min(blue);
            assert!(brightest >= 180 && darkest <= 90, "{value:06x}");
        }
        assert_eq!(hsl_to_rgb(0., 1., 0.5), [255, 0, 0]);
        assert_eq!(hsl_to_rgb(240., 1., 0.5), [0, 0, 255]);
    }
}
