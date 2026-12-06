//! `steelgum --live`: the command line that sends one live query to the
//! open window and prints its answer.

use std::ffi::OsString;

use anyhow::{Context as _, Result, bail};
use serde_json::Map;

use super::client::query_live;
use super::{EditorPanel, Query, Request, Revision};

/// `steelgum --live`: run one live query against the open window and print it.
pub(crate) fn run_cli(arguments: &[OsString]) -> Result<()> {
    if let Some(query) = parse_cli(arguments)? {
        // A person at a shell names no project, so the window answers for
        // whichever project it shows.
        let request = Request {
            query,
            expected_project: None,
        };
        println!("{}", serde_json::to_string_pretty(&query_live(&request)?)?);
    }
    Ok(())
}

/// The live query a `steelgum --live` command line names, or `None` after
/// printing its help.
pub(crate) fn parse_cli(arguments: &[OsString]) -> Result<Option<Query>> {
    let usage = usage();
    let usage = usage.as_str();
    let utf8 = |argument: &OsString| {
        argument
            .to_str()
            .map(str::to_owned)
            .with_context(|| format!("Expected UTF-8 text, not {}", argument.display()))
    };
    let query = match arguments {
        [argument] if argument == "--help" || argument == "-h" => {
            println!("{usage}");
            return Ok(None);
        }
        [argument] if argument == "status" => Query::Status,
        [argument] if argument == "list-objects" => Query::ListObjects,
        [argument] if argument == "capture" => Query::Capture {
            object_id: None,
            revision: None,
        },
        [argument, id] if argument == "capture" => Query::Capture {
            object_id: Some(
                id.to_str()
                    .context("Expected a UTF-8 object ID")?
                    .to_owned(),
            ),
            revision: None,
        },
        [argument, id, revision] if argument == "capture" => Query::Capture {
            object_id: Some(
                id.to_str()
                    .context("Expected a UTF-8 object ID")?
                    .to_owned(),
            ),
            revision: Some(match revision.to_str() {
                Some("before") => Revision::Before,
                Some("after") => Revision::After,
                _ => bail!("{usage}"),
            }),
        },
        [argument] if argument == "list-commands" => Query::ListCommands,
        [argument, id, rest @ ..] if argument == "run" && rest.len() <= 1 => Query::RunCommand {
            id: utf8(id)?,
            arguments: match rest.first() {
                Some(json) => serde_json::from_str(&utf8(json)?)
                    .context("Command arguments must be a JSON object")?,
                None => Map::new(),
            },
        },
        [argument, panel @ ..] if argument == "capture-window" && panel.len() <= 1 => {
            Query::CaptureWindow {
                panel: match panel.first() {
                    Some(name) => Some(EditorPanel::parse(&utf8(name)?).context(usage.to_owned())?),
                    None => None,
                },
            }
        }
        _ => bail!("{usage}"),
    };
    Ok(Some(query))
}

/// The `--live` help, naming every panel `capture-window` accepts.
fn usage() -> String {
    let panels: Vec<&str> = EditorPanel::ALL.iter().map(|panel| panel.name()).collect();
    format!(
        "Usage: steelgum --live status | list-objects | capture [OBJECT_ID [before|after]] | capture-window [{}] | list-commands | run COMMAND_ID [JSON_ARGUMENTS]",
        panels.join("|")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_help_names_every_capture_panel() {
        let Err(refusal) = parse_cli(&["capture-window".into(), "animation".into()]) else {
            panic!("an unknown panel is refused");
        };
        let help = format!("{refusal:#}");
        for panel in EditorPanel::ALL {
            assert!(help.contains(panel.name()), "{help}");
        }
        assert!(matches!(
            parse_cli(&["capture-window".into(), "asset_studio".into()]),
            Ok(Some(Query::CaptureWindow {
                panel: Some(EditorPanel::AssetStudio)
            }))
        ));
    }
}
