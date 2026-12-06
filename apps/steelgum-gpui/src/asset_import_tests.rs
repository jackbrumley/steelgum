use super::*;

const MODEL_FIXTURES: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../crates/steelgum-model/fixtures"
);

fn png(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    bytes.extend(width.to_be_bytes());
    bytes.extend(height.to_be_bytes());
    bytes.extend([8, 6, 0, 0, 0]);
    bytes
}

fn arguments(extra: Value) -> ImportArgs {
    let mut value = json!({
        "source": "https://example.com/assets/1",
        "author": "Example Studio",
        "licence": "CC0-1.0",
        "imported": "2026-12-06",
    });
    for (key, field) in extra.as_object().unwrap() {
        value[key] = field.clone();
    }
    serde_json::from_value(value).unwrap()
}

#[test]
fn imports_a_textured_glb_and_reports_what_it_holds() -> Result<()> {
    let project = tempfile::tempdir()?;
    let model = Path::new(MODEL_FIXTURES).join("textured-panel.glb");
    let report = run(
        project.path(),
        arguments(json!({"file": model, "folder": "props"})),
    )?;
    assert_eq!(report["asset_type"], "model");
    assert_eq!(
        report["files"][0]["path"],
        "assets/props/textured-panel.glb"
    );
    let summary = &report["model"];
    assert_eq!(summary["uv_sets"], json!(["TEXCOORD_0"]));
    assert_eq!(
        summary["materials"][0]["texture_maps"],
        json!(["base_color"])
    );
    assert_eq!(summary["textures"][0]["size"], json!([1, 1]));
    assert_eq!(summary["bounds"]["max"], json!([0.5, 1.0, 0.0]));
    assert_eq!(report["provenance"]["licence"], "CC0-1.0");
    assert_eq!(report["provenance"]["author"], "Example Studio");
    assert_eq!(report["provenance"]["imported"], "2026-12-06");
    assert!(
        project
            .path()
            .join("assets/props/textured-panel.glb")
            .is_file()
    );
    let stored = steelgum::identity::files::provenance(
        project.path(),
        Path::new("assets/props/textured-panel.glb"),
    )?
    .context("the import records provenance")?;
    assert_eq!(stored.licence.as_str(), "CC0-1.0");
    assert!(report["files"][0]["uuid"].is_string());
    assert_eq!(
        summary_line(&report),
        "Imported assets/props/textured-panel.glb"
    );
    Ok(())
}

fn summary_line(report: &Value) -> String {
    summary(report).unwrap()
}

#[test]
fn imports_a_texture_set_and_a_wav_and_corrects_provenance() -> Result<()> {
    let source = tempfile::tempdir()?;
    let project = tempfile::tempdir()?;
    let color = source.path().join("Rock_Color.png");
    let normal = source.path().join("Rock_NormalGL.png");
    std::fs::write(&color, png(512, 512))?;
    std::fs::write(&normal, png(512, 512))?;
    let set = run(
        project.path(),
        arguments(
            json!({"texture_set": {"base_color": color, "normal": normal}, "folder": "rock"}),
        ),
    )?;
    assert_eq!(set["asset_type"], "texture");
    assert_eq!(set["textures"][1]["role"], "normal");
    assert_eq!(set["textures"][1]["size"], json!([512, 512]));

    let sound = source.path().join("door.wav");
    std::fs::write(&sound, steelgum::audio::wav::tone(44_100, 0.25, 220.))?;
    let audio = run(project.path(), arguments(json!({"file": sound})))?;
    assert_eq!(audio["audio"]["sample_rate"], 44_100);

    let mut bought = arguments(json!({"asset": "assets/door.wav"}));
    bought.licence = "LicenseRef-Fab-Standard".into();
    bought.purchase = Some("Fab, order 1234".into());
    let change = run(project.path(), bought)?;
    assert_eq!(change["path"], "assets/door.wav");
    assert_eq!(change["provenance"]["purchase"], "Fab, order 1234");
    assert_eq!(
        summary_line(&change),
        "Set the provenance of assets/door.wav"
    );
    Ok(())
}

#[test]
fn refuses_unclear_requests_and_broken_files() -> Result<()> {
    let source = tempfile::tempdir()?;
    let project = tempfile::tempdir()?;
    let broken = source.path().join("broken.glb");
    std::fs::write(&broken, b"glTF\x02\0\0\0")?;
    let cases = [
        (json!({}), "exactly one"),
        (
            json!({"file": broken, "asset": "assets/a.glb"}),
            "exactly one",
        ),
        (json!({"file": "relative.glb"}), "absolute"),
        (json!({"file": broken}), "does not load"),
        (
            json!({"asset": "assets/none.wav", "folder": "x"}),
            "folder applies",
        ),
    ];
    for (extra, expected) in cases {
        let error = run(project.path(), arguments(extra)).unwrap_err();
        let message = ErrorChain(error.as_ref()).to_string();
        assert!(message.contains(expected), "{message}");
    }
    let mut unlicensed = arguments(json!({"file": broken}));
    unlicensed.licence = "public domain".into();
    let error = run(project.path(), unlicensed).unwrap_err();
    assert!(
        ErrorChain(error.as_ref()).to_string().contains("SPDX"),
        "{error}"
    );
    let mut undated = arguments(json!({"file": broken}));
    undated.imported = "6 December 2026".into();
    let error = run(project.path(), undated).unwrap_err();
    assert!(
        ErrorChain(error.as_ref())
            .to_string()
            .contains("YYYY-MM-DD"),
        "{error}"
    );
    assert!(!project.path().join("assets/broken.glb").exists());
    Ok(())
}

#[test]
fn the_import_date_is_required_with_no_default() {
    let value = json!({
        "file": "/in/model.glb",
        "source": "https://example.com/assets/1",
        "author": "Example Studio",
        "licence": "CC0-1.0",
    });
    let error = serde_json::from_value::<ImportArgs>(value).unwrap_err();
    assert!(error.to_string().contains("imported"), "{error}");
    let schema = &definition()["inputSchema"];
    assert!(
        schema["required"]
            .as_array()
            .unwrap()
            .contains(&json!("imported"))
    );
}

#[test]
fn parses_the_command_line() -> Result<()> {
    let line = |text: &str| -> Vec<OsString> { text.split(' ').map(OsString::from).collect() };
    let (project, args) = parse_cli(&line(
        "--project /game --source https://x --author A --licence CC0-1.0 --imported 2026-12-06 --folder rock --map base_color=/in/c.png --map orm=/in/o.png",
    ))?
    .unwrap();
    assert_eq!(project, Some(PathBuf::from("/game")));
    assert_eq!(args.imported, "2026-12-06");
    let maps = args.texture_set.unwrap();
    assert_eq!(maps[&TextureRole::Orm], PathBuf::from("/in/o.png"));
    assert_eq!(args.folder, PathBuf::from("rock"));
    assert!(parse_cli(&line("--help"))?.is_none());
    assert!(parse_cli(&line("--map shine=/a.png")).is_err());
    assert!(parse_cli(&line("--colour red")).is_err());
    let undated = parse_cli(&line("/in/model.glb --source https://x")).unwrap_err();
    assert!(undated.to_string().contains("--imported"), "{undated}");
    let (_, file) = parse_cli(&line(
        "/in/model.glb --asset assets/a.glb --imported 2026-12-06",
    ))?
    .unwrap();
    assert_eq!(file.file, Some(PathBuf::from("/in/model.glb")));
    Ok(())
}
