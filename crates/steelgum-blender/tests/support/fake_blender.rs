//! A stand-in for Blender in the runner tests. `--version` prints a
//! version; a run reads the job and behaves as the recipe's label says:
//!
//! - `fake: succeed` writes every output (a copy of the GLB fixture beside
//!   this crate, or a PNG header of the recipe's size) and a preview;
//! - `fake: fail` reports a failed step;
//! - `fake: hang` sleeps until it is stopped;
//! - `fake: crash` exits without a result;
//! - `fake: extra` also reports an output the recipe does not name;
//! - `fake: bad-model` writes text where a model belongs.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

const FIXTURE_GLB: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../steelgum-model/fixtures/column.glb"
);

fn png(size: [u32; 2]) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    bytes.extend(size[0].to_be_bytes());
    bytes.extend(size[1].to_be_bytes());
    bytes.extend([8, 6, 0, 0, 0]);
    bytes
}

fn image_size(step: &Value) -> [u32; 2] {
    match &step["size"] {
        Value::Array(edges) => [0, 1].map(|index| edges[index].as_u64().map_or(1, |e| e as u32)),
        size => {
            let edge = size.as_u64().map_or(1, |e| e as u32);
            [edge, edge]
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let arguments: Vec<String> = std::env::args().collect();
    if arguments.iter().any(|argument| argument == "--version") {
        println!("Blender 5.3.0\n\tbuild date: fake");
        return Ok(());
    }
    let job_path = arguments
        .iter()
        .skip_while(|argument| *argument != "--")
        .nth(1)
        .ok_or("no job after --")?;
    let job: Value = serde_json::from_str(&std::fs::read_to_string(job_path)?)?;
    let mode = job["recipe"]["label"]
        .as_str()
        .unwrap_or_default()
        .to_owned();
    println!("fake blender running {mode}");
    let result = PathBuf::from(job["result"].as_str().ok_or("no result path")?);
    let previews = PathBuf::from(job["previews"].as_str().ok_or("no previews folder")?);
    let outcome = match mode.as_str() {
        "fake: hang" => {
            std::thread::sleep(std::time::Duration::from_secs(60));
            return Ok(());
        }
        "fake: crash" => return Err("crashed before writing a result".into()),
        "fake: fail" => json!({"status": "failed", "error": "the mesh has no faces"}),
        _ => {
            let mut written = Vec::new();
            for (path, target) in job["files"].as_object().ok_or("no files")? {
                let target = Path::new(target.as_str().ok_or("not a path")?);
                if !target.starts_with(Path::new(job_path).with_file_name("outputs")) {
                    continue;
                }
                if mode == "fake: bad-model" || !path.ends_with(".png") {
                    if mode == "fake: bad-model" {
                        std::fs::write(target, "not a model")?;
                    } else {
                        std::fs::copy(FIXTURE_GLB, target)?;
                    }
                } else {
                    std::fs::write(target, png(image_size(&job["recipe"]["step"])))?;
                }
                written.push(path.clone());
            }
            if mode == "fake: extra" {
                written.push("assets/surprise.glb".into());
            }
            std::fs::write(previews.join("0.png"), png([64, 64]))?;
            json!({
                "status": "succeeded",
                "outputs": written,
                "previews": [{"label": "a preview", "file": "0.png"}],
                "notes": ["fake run"]
            })
        }
    };
    let text = json!({"kind": "steelgum.recipe-result", "version": 1, "outcome": outcome});
    std::fs::write(result, text.to_string())?;
    Ok(())
}
