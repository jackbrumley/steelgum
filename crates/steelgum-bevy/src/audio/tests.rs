//! Sound events dispatched to playback in a headless app.

use std::path::Path;

use bevy::audio::{GlobalVolume, PlaybackMode};

use super::*;

const DOOR_OPEN: SoundId = SoundId::new("door.open");
const CLICK: SoundId = SoundId::new("ui.click");

fn project() -> tempfile::TempDir {
    let folder = tempfile::tempdir().expect("a temporary project");
    let root = folder.path();
    std::fs::create_dir_all(root.join("sounds")).expect("a sounds folder");
    std::fs::write(
        root.join("steelgum.json"),
        r#"{"kind":"steelgum.project","version":2,"uuid":"01900000-0000-7000-8000-000000000000","name":"Sounds","scene":"2b07fb6b-87fe-5113-a764-17fb82174732","data_documents":[
            {"id":"sounds","label":"Sounds","path":"sounds.json","kind":"steelgum.sound-bank"}]}"#,
    )
    .expect("the manifest");
    for name in ["a", "b"] {
        std::fs::write(
            root.join(format!("sounds/{name}.wav")),
            steelgum::audio::wav::tone(8_000, 0.05, 440.),
        )
        .expect("a clip");
    }
    std::fs::write(
        root.join("sounds.json"),
        r#"{"kind":"steelgum.sound-bank","version":1,"events":[
          {"id":"door.open","clips":["sounds/a.wav","sounds/b.wav"],"choice":"sequential",
           "volume":0.7,"pitch":[0.9,1.1],"playback":{"kind":"spatial","max_distance":10},
           "max_seconds":1},
          {"id":"ui.click","clips":["sounds/a.wav"],"choice":"random","volume":0.5,
           "pitch":[1,1],"playback":{"kind":"global"},"max_seconds":1}]}"#,
    )
    .expect("the bank");
    folder
}

/// What the test game declares it emits: one exact event and one pattern.
fn declared() -> Vec<String> {
    vec!["door.open".to_owned(), "ui.*".to_owned()]
}

fn app(root: &Path, audibility: Audibility) -> App {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default()));
    SoundPlugin::new(Some(root.to_owned()), audibility, declared())
        .add_to(&mut app)
        .expect("the sound banks load");
    app
}

fn played(app: &mut App) -> Vec<(PlayedSound, PlaybackSettings)> {
    let mut query = app.world_mut().query::<(&PlayedSound, &PlaybackSettings)>();
    query
        .iter(app.world())
        .map(|(sound, settings)| (sound.clone(), *settings))
        .collect()
}

#[test]
fn an_emitted_event_plays_its_clip_with_its_settings() {
    let folder = project();
    let mut app = app(folder.path(), Audibility::Audible);
    app.world_mut()
        .write_message(PlaySound::at(DOOR_OPEN, [1., 0., 2.]));
    app.world_mut().write_message(PlaySound::global(CLICK));
    app.update();
    let mut plays = played(&mut app);
    plays.sort_by(|a, b| a.0.event.cmp(&b.0.event));
    assert_eq!(plays.len(), 2);
    let (door, settings) = &plays[0];
    assert_eq!(door.event, "door.open");
    assert_eq!(door.clip, 0);
    assert_eq!(door.position, Some([1., 0., 2.]));
    assert!((0.9..=1.1).contains(&door.pitch));
    assert!(settings.spatial);
    assert!(matches!(settings.mode, PlaybackMode::Despawn));
    assert_eq!(settings.speed, door.pitch);
    let (click, settings) = &plays[1];
    assert_eq!(click.position, None);
    assert!(!settings.spatial);
    assert_eq!(click.volume, 0.5);
}

#[test]
fn sequential_events_take_each_clip_in_turn() {
    let folder = project();
    let mut app = app(folder.path(), Audibility::Audible);
    for _ in 0..2 {
        app.world_mut()
            .write_message(PlaySound::at(DOOR_OPEN, [0., 0., 0.]));
    }
    app.update();
    let mut clips: Vec<usize> = played(&mut app)
        .iter()
        .map(|(sound, _)| sound.clip)
        .collect();
    clips.sort_unstable();
    assert_eq!(clips, [0, 1]);
}

#[test]
fn listeners_beyond_the_max_distance_hear_nothing() {
    let folder = project();
    let mut app = app(folder.path(), Audibility::Audible);
    app.world_mut().spawn((
        SpatialListener::new(0.2),
        GlobalTransform::from_translation(Vec3::ZERO),
    ));
    app.world_mut()
        .write_message(PlaySound::at(DOOR_OPEN, [50., 0., 0.]));
    app.world_mut()
        .write_message(PlaySound::at(DOOR_OPEN, [5., 0., 0.]));
    app.update();
    let plays = played(&mut app);
    assert_eq!(plays.len(), 1);
    assert_eq!(plays[0].0.position, Some([5., 0., 0.]));
}

#[test]
fn unknown_events_and_spatial_events_without_a_place_do_not_play() {
    let folder = project();
    let mut app = app(folder.path(), Audibility::Audible);
    app.world_mut()
        .write_message(PlaySound::global(SoundId::new("door.slam")));
    app.world_mut().write_message(PlaySound::global(DOOR_OPEN));
    app.update();
    assert!(played(&mut app).is_empty());
}

#[test]
fn only_declared_game_sounds_play_and_scene_events_need_no_declaration() {
    let folder = project();
    let mut app = app(folder.path(), Audibility::Audible);
    // Built from data, as a catalogue would; it fits the `ui.*` pattern.
    app.world_mut()
        .write_message(PlaySound::global(SoundId::owned(format!("ui.{}", "click"))));
    app.world_mut().write_message(PlaySound::scene_event(
        SoundId::owned("door.open"),
        Some([0., 0., 0.]),
    ));
    app.update();
    assert_eq!(played(&mut app).len(), 2);

    let mut strict = App::new();
    strict.add_plugins((MinimalPlugins, AssetPlugin::default()));
    SoundPlugin::new(
        Some(folder.path().to_owned()),
        Audibility::Audible,
        vec!["door.open".to_owned()],
    )
    .add_to(&mut strict)
    .expect("the sound banks load");
    strict.world_mut().write_message(PlaySound::global(CLICK));
    strict.update();
    assert!(played(&mut strict).is_empty(), "ui.click is not declared");
}

#[test]
fn a_declared_sound_no_bank_defines_stops_the_game() {
    let folder = project();
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default()));
    let error = SoundPlugin::new(
        Some(folder.path().to_owned()),
        Audibility::Audible,
        vec!["weapon.*.shot".to_owned()],
    )
    .add_to(&mut app)
    .expect_err("nothing defines weapon.*.shot");
    assert!(error.contains("weapon.*.shot"), "{error}");
}

#[test]
fn a_silent_run_still_dispatches_at_zero_volume() {
    let folder = project();
    let mut app = app(folder.path(), Audibility::Silent);
    app.world_mut().write_message(PlaySound::global(CLICK));
    app.update();
    assert_eq!(played(&mut app).len(), 1);
    assert_eq!(
        app.world().resource::<GlobalVolume>().volume,
        Volume::SILENT
    );
}

#[test]
fn sound_off_reads_no_clips_but_still_checks_the_banks_and_declaration() {
    let folder = project();
    std::fs::remove_dir_all(folder.path().join("sounds")).expect("remove the clips");
    let mut app = app(folder.path(), Audibility::Off);
    app.world_mut().write_message(PlaySound::global(CLICK));
    app.update();
    assert!(played(&mut app).is_empty());
    assert!(app.world().resource::<Assets<AudioSource>>().is_empty());

    let mut undeclared = App::new();
    undeclared.add_plugins((MinimalPlugins, AssetPlugin::default()));
    let error = SoundPlugin::new(
        Some(folder.path().to_owned()),
        Audibility::Off,
        vec!["weapon.*.shot".to_owned()],
    )
    .add_to(&mut undeclared)
    .expect_err("a declared sound no bank defines");
    assert!(error.contains("weapon.*.shot"), "{error}");
}

#[test]
fn a_broken_bank_stops_the_game_before_it_plays() {
    let folder = project();
    std::fs::remove_file(folder.path().join("sounds/b.wav")).expect("remove a clip");
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, AssetPlugin::default()));
    let error = SoundPlugin::new(
        Some(folder.path().to_owned()),
        Audibility::Audible,
        declared(),
    )
    .add_to(&mut app)
    .expect_err("a missing clip");
    assert!(error.contains("/events/0/clips/1"), "{error}");
}

#[cfg(feature = "live-reload")]
#[test]
fn an_edited_bank_reloads_through_its_hook() {
    use crate::live_reload::LiveReloadPlugin;

    let folder = project();
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        AssetPlugin::default(),
        LiveReloadPlugin::new(folder.path())
            .enabled(true)
            .poll_every(std::time::Duration::ZERO),
    ));
    SoundPlugin::new(
        Some(folder.path().to_owned()),
        Audibility::Silent,
        declared(),
    )
    .add_to(&mut app)
    .expect("the sound banks load");
    app.update();
    let bank = std::fs::read_to_string(folder.path().join("sounds.json"))
        .expect("the bank")
        .replace("\"ui.click\"", "\"ui.tap\"");
    std::fs::write(folder.path().join("sounds.json"), bank).expect("edit the bank");
    app.update();
    let ids: Vec<String> = app
        .world()
        .resource::<SoundBanks>()
        .event_ids()
        .map(str::to_owned)
        .collect();
    assert_eq!(ids, ["door.open", "ui.tap"]);
}
