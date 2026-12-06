use super::*;

fn session(agent: Option<&str>) -> Session {
    Session {
        server_pid: 4120,
        server_started: "2026-12-04T09:00:00.000+10:00".to_owned(),
        parent_pid: Some(4100),
        client: Some(Client {
            name: "claude-code".to_owned(),
            version: Some("2.1.0".to_owned()),
        }),
        agent: agent.map(str::to_owned),
        client_directory: None,
    }
}

fn png(folder: &Path, name: &str, bytes: usize) -> Result<PathBuf> {
    let path = folder.join(name);
    let mut data = b"\x89PNG\r\n\x1a\n".to_vec();
    data.resize(bytes.max(data.len()), 0);
    fs::write(&path, data)?;
    Ok(path)
}

fn rendered(tool: &str, images: Vec<NewImage>) -> NewEntry {
    NewEntry {
        tool: tool.to_owned(),
        summary: format!("{tool} call"),
        images,
        ..NewEntry::default()
    }
}

const FRONT: Camera = Camera {
    eye: [0., 1., -3.],
    target: [0., 1., 0.],
    up: [0., 1., 0.],
    vertical_fov_degrees: Some(30.),
    orthographic_height: None,
};

#[test]
fn records_and_reads_sessions_objects_images_and_cameras() -> Result<()> {
    let state = tempfile::tempdir()?;
    let game = state.path().join("game");
    let source = png(state.path(), "front.png", 64)?;
    let image_errors = record(
        state.path(),
        &game,
        &session(Some("groundsector-1a/roof-check")),
        NewEntry {
            tool: "steelgum_render".to_owned(),
            summary: "Rendered 1 isolated view(s)".to_owned(),
            scene: Some(PathBuf::from("scenes/range.json")),
            objects: ["roof-a", "roof-b", "roof-a"].map(str::to_owned).to_vec(),
            images: vec![NewImage {
                name: "front".to_owned(),
                source,
                camera: Some(FRONT),
            }],
            ..NewEntry::default()
        },
    )?;
    assert!(image_errors.is_empty());

    let log = read_log(state.path(), &game)?;
    assert_eq!(log.entries.len(), 1);
    assert_eq!(log.entries[0].seq, 1);
    assert_eq!(log.entries[0].objects, ["roof-a", "roof-b"]);
    let image = &log.entries[0].images[0];
    assert_eq!(image.camera, Some(FRONT));
    assert_eq!(image.bytes, 64);
    assert_eq!(fs::read(log.image_path(image))?.len(), 64);
    assert_eq!(
        log.entries[0].session.agent.as_deref(),
        Some("groundsector-1a/roof-check")
    );
    assert!(
        read_log(state.path(), &state.path().join("other"))?
            .entries
            .is_empty()
    );
    Ok(())
}

#[test]
fn an_image_that_cannot_be_copied_is_reported_and_the_call_still_logged() -> Result<()> {
    let state = tempfile::tempdir()?;
    let game = state.path().join("game");
    let text = state.path().join("not.png");
    fs::write(&text, "text")?;
    let image_errors = record(
        state.path(),
        &game,
        &session(None),
        rendered(
            "steelgum_play",
            vec![
                NewImage {
                    name: "missing".to_owned(),
                    source: state.path().join("missing.png"),
                    camera: None,
                },
                NewImage {
                    name: "text".to_owned(),
                    source: text,
                    camera: None,
                },
            ],
        ),
    )?;
    assert_eq!(image_errors.len(), 2, "{:?}", image_errors);
    assert!(image_errors[1].contains("not a PNG"));
    let log = read_log(state.path(), &game)?;
    assert_eq!(log.entries.len(), 1);
    assert!(log.entries[0].images.is_empty());
    Ok(())
}

#[test]
fn keeps_the_newest_entries_and_removes_the_images_of_older_ones() -> Result<()> {
    let state = tempfile::tempdir()?;
    let game = state.path().join("game");
    let limits = Limits {
        keep: 3,
        image_bytes: MAX_IMAGE_BYTES,
    };
    for index in 0..5 {
        let source = png(state.path(), &format!("shot-{index}.png"), 32)?;
        let image = NewImage {
            name: format!("shot-{index}"),
            source,
            camera: None,
        };
        record_with(
            state.path(),
            &game,
            &session(None),
            rendered("steelgum_play", vec![image]),
            limits,
        )?;
    }
    let log = read_log(state.path(), &game)?;
    let seqs: Vec<_> = log.entries.iter().map(|entry| entry.seq).collect();
    assert_eq!(seqs, [3, 4, 5]);
    let mut files: Vec<_> = fs::read_dir(&log.images)?
        .map(|item| Ok(item?.file_name().to_string_lossy().into_owned()))
        .collect::<Result<_>>()?;
    files.sort();
    assert_eq!(files, ["3-0.png", "4-0.png", "5-0.png"]);
    Ok(())
}

#[test]
fn caps_image_bytes_by_dropping_the_oldest_images() -> Result<()> {
    let state = tempfile::tempdir()?;
    let game = state.path().join("game");
    let limits = Limits {
        keep: KEEP,
        image_bytes: 250,
    };
    for index in 0..4 {
        let images = (0..2)
            .map(|view| {
                Ok(NewImage {
                    name: format!("view-{view}"),
                    source: png(state.path(), &format!("{index}-{view}.png"), 50)?,
                    camera: Some(FRONT),
                })
            })
            .collect::<Result<_>>()?;
        record_with(
            state.path(),
            &game,
            &session(None),
            rendered("steelgum_render", images),
            limits,
        )?;
    }
    let log = read_log(state.path(), &game)?;
    let kept: Vec<_> = log
        .entries
        .iter()
        .map(|entry| (entry.images.len(), entry.pruned_images))
        .collect();
    // 8 images of 50 bytes; only the newest two entries' four images fit.
    assert_eq!(kept, [(0, 2), (0, 2), (2, 0), (2, 0)]);
    assert_eq!(fs::read_dir(&log.images)?.count(), 4);
    Ok(())
}

#[test]
fn reports_a_bad_line_with_its_position() -> Result<()> {
    let state = tempfile::tempdir()?;
    let game = state.path().join("game");
    record(
        state.path(),
        &game,
        &session(None),
        rendered("steelgum_scene", Vec::new()),
    )?;
    let path = log_path(state.path(), &game)?;
    let mut text = fs::read_to_string(&path)?;
    text.push_str("{\"seq\": 2}\n");
    fs::write(&path, &text)?;
    let error = format!("{:#}", read_log(state.path(), &game).unwrap_err());
    assert!(error.contains("/entries/1"), "{error}");
    text.push_str("not json\n");
    fs::write(&path, &text)?;
    let error = format!("{:#}", read_log(state.path(), &game).unwrap_err());
    assert!(error.contains("line 4"), "{error}");

    let header = text.lines().next().unwrap().to_owned();
    let first = text.lines().nth(1).unwrap().to_owned();
    fs::write(&path, format!("{header}\n{first}\n{first}\n"))?;
    let error = format!("{:#}", read_log(state.path(), &game).unwrap_err());
    assert!(error.contains("must increase"), "{error}");

    let escaped = first.replace(
        "\"tool\"",
        "\"images\":[{\"name\":\"x\",\"file\":\"../x.png\",\"bytes\":1}],\"tool\"",
    );
    fs::write(&path, format!("{header}\n{escaped}\n"))?;
    let error = format!("{:#}", read_log(state.path(), &game).unwrap_err());
    assert!(error.contains("not a log image name"), "{error}");

    // A version 1 log has no header line; reading it writes one.
    fs::write(&path, format!("{first}\n"))?;
    assert_eq!(read_log(state.path(), &game)?.entries.len(), 1);
    assert_eq!(fs::read_to_string(&path)?, format!("{header}\n{first}\n"));
    Ok(())
}

#[test]
fn checks_camera_projections_and_agent_labels() {
    assert!(FRONT.validate().is_ok());
    let both = Camera {
        orthographic_height: Some(2.),
        ..FRONT
    };
    assert!(both.validate().is_err());
    let infinite = Camera {
        eye: [f32::NAN, 0., 0.],
        ..FRONT
    };
    assert!(infinite.validate().is_err());
    assert!(validate_agent_label("groundsector-1a/roof-check").is_ok());
    assert!(validate_agent_label("").is_err());
    assert!(validate_agent_label("line\nbreak").is_err());
    assert!(validate_agent_label(&"a".repeat(MAX_AGENT_LABEL_CHARS + 1)).is_err());
}

#[test]
fn image_names_stay_inside_the_image_folder() {
    assert!(images::valid_file_name("12-0.png"));
    for name in [
        "../1-0.png",
        "1-0.jpg",
        "1.png",
        "-0.png",
        "1-a.png",
        "/1-0.png",
    ] {
        assert!(!images::valid_file_name(name), "{name}");
    }
}
