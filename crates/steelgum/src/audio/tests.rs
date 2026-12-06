use std::path::Path;

use serde_json::{Value, json};

use super::*;
use crate::kinds::{self, KindContext};

fn manifest() -> String {
    format!(
        r#"{{{},"name":"Sounds","scene":"2b07fb6b-87fe-5113-a764-17fb82174732",
  "data_documents":[{{"id":"sounds","label":"Sounds","path":"sounds.json","kind":"steelgum.sound-bank"}}]}}"#,
        crate::project::test_manifest::HEADER
    )
}

fn project() -> tempfile::TempDir {
    let folder = tempfile::tempdir().expect("a temporary project");
    let root = folder.path();
    std::fs::create_dir_all(root.join("sounds")).expect("a sounds folder");
    std::fs::write(root.join("steelgum.json"), manifest()).expect("the manifest");
    std::fs::write(root.join("sounds/click.wav"), wav::tone(22_050, 0.1, 880.)).expect("a clip");
    std::fs::write(root.join("sounds/tock.wav"), wav::tone(22_050, 0.2, 440.)).expect("a clip");
    std::fs::write(root.join("sounds/drone.wav"), wav::tone(8_000, 3., 110.)).expect("a clip");
    std::fs::write(root.join("sounds/notes.txt"), "not audio").expect("a text file");
    folder
}

fn bank(clips: Value) -> Value {
    json!({
        "kind": "steelgum.sound-bank",
        "version": 1,
        "events": [{
            "id": "door.open",
            "clips": clips,
            "choice": "random",
            "volume": 0.8,
            "pitch": [0.95, 1.05],
            "playback": {"kind": "spatial", "max_distance": 30},
            "max_seconds": 1
        }]
    })
}

fn check(root: &Path, value: Value) -> Result<SoundBank, kinds::KindError> {
    kinds::load::<SoundBank>(
        value,
        &KindContext {
            root,
            document: Path::new("sounds.json"),
            named_files: crate::kinds::NamedFiles::Check,
        },
    )
}

fn pointers(error: &kinds::KindError) -> Vec<&str> {
    error
        .problems
        .iter()
        .map(|problem| problem.pointer.as_str())
        .collect()
}

#[test]
fn a_bank_of_playable_clips_loads() {
    let folder = project();
    let bank = check(
        folder.path(),
        bank(json!(["sounds/click.wav", "sounds/tock.wav"])),
    )
    .expect("a valid bank");
    assert_eq!(bank.events[0].clips.len(), 2);
}

#[test]
fn a_missing_clip_is_reported_at_its_pointer() {
    let folder = project();
    let error = check(
        folder.path(),
        bank(json!(["sounds/click.wav", "sounds/missing.wav"])),
    )
    .expect_err("the clip is missing");
    assert_eq!(pointers(&error), ["/events/0/clips/1"]);
    assert!(error.problems[0].message.contains("missing.wav"));
}

#[test]
fn a_clip_longer_than_its_event_allows_is_rejected() {
    let folder = project();
    let error = check(folder.path(), bank(json!(["sounds/drone.wav"]))).expect_err("too long");
    assert_eq!(pointers(&error), ["/events/0/clips/0"]);
    assert!(error.problems[0].message.contains("longer than"));
}

#[test]
fn a_file_that_is_not_a_wav_is_rejected() {
    let folder = project();
    let error = check(folder.path(), bank(json!(["sounds/notes.txt"]))).expect_err("bad format");
    assert_eq!(pointers(&error), ["/events/0/clips/0"]);
    assert!(error.problems[0].message.contains("not a WAV"));
}

#[test]
fn ids_pitch_and_the_kind_header_are_checked() {
    let folder = project();
    let mut value = bank(json!(["sounds/click.wav"]));
    value["events"][0]["id"] = json!("Door Open");
    value["events"][0]["pitch"] = json!([1.2, 0.9]);
    let error = check(folder.path(), value).expect_err("bad id and pitch");
    assert_eq!(pointers(&error), ["/events/0/id", "/events/0/pitch"]);

    let mut wrong_kind = bank(json!(["sounds/click.wav"]));
    wrong_kind["kind"] = json!("steelgum.surface-materials");
    assert!(check(folder.path(), wrong_kind).is_err());
    let mut headless = bank(json!(["sounds/click.wav"]));
    headless.as_object_mut().expect("an object").remove("kind");
    assert!(check(folder.path(), headless).is_err());
}

#[test]
fn the_project_loads_its_banks_and_refuses_shared_event_ids() {
    let folder = project();
    let root = folder.path();
    std::fs::write(
        root.join("sounds.json"),
        bank(json!(["sounds/click.wav"])).to_string(),
    )
    .expect("the bank");
    let banks = load_banks(root, crate::kinds::NamedFiles::Check).expect("the project's banks");
    assert_eq!(banks.len(), 1);
    let twice = [
        banks[0].clone(),
        (PathBuf::from("more.json"), banks[0].1.clone()),
    ];
    assert!(check_unique_events(&twice).is_err_and(|error| error.contains("door.open")));
}

#[test]
fn skipping_named_files_checks_bank_data_without_opening_clips() {
    let folder = project();
    let root = folder.path();
    std::fs::write(
        root.join("sounds.json"),
        bank(json!(["sounds/missing.wav"])).to_string(),
    )
    .expect("the bank");
    assert!(load_banks(root, crate::kinds::NamedFiles::Check).is_err());
    let banks = load_banks(root, crate::kinds::NamedFiles::Skip).expect("data only");
    assert_eq!(banks[0].1.events[0].id, "door.open");
    let mut broken = bank(json!(["sounds/missing.wav"]));
    broken["events"][0]["pitch"] = json!([2, 1]);
    std::fs::write(root.join("sounds.json"), broken.to_string()).expect("the bank");
    let error = load_banks(root, crate::kinds::NamedFiles::Skip).expect_err("bad data");
    assert!(error.contains("pitch"), "{error}");
}

#[test]
fn validation_reports_an_event_two_banks_share() {
    let folder = project();
    let root = folder.path();
    let manifest = manifest().replace(
        r#""kind":"steelgum.sound-bank"}]"#,
        r#""kind":"steelgum.sound-bank"},
          {"id":"more-sounds","label":"More","path":"more.json","kind":"steelgum.sound-bank"}]"#,
    );
    std::fs::write(root.join("steelgum.json"), manifest).expect("the manifest");
    let bank = bank(json!(["sounds/click.wav"])).to_string();
    std::fs::write(root.join("sounds.json"), &bank).expect("a bank");
    std::fs::write(root.join("more.json"), &bank).expect("another bank");
    let report = crate::compatibility::check_project(root);
    assert!(
        report
            .errors
            .iter()
            .any(|problem| problem.field == "/data_documents"
                && problem.message.contains("door.open")),
        "{:?}",
        report.errors
    );
}

#[test]
fn declared_patterns_must_fit_a_bank_event() {
    assert!(valid_sound_pattern("weapon.*.shot"));
    assert!(!valid_sound_pattern("weapon.**"));
    assert!(matches_pattern("weapon.*.shot", "weapon.m4a1.shot"));
    assert!(!matches_pattern("weapon.*.shot", "weapon.m4a1.reload"));
    assert!(!matches_pattern("weapon.*", "weapon.m4a1.shot"));
    assert!(matches_pattern("door.open", "door.open"));
    let folder = project();
    let bank = check(folder.path(), bank(json!(["sounds/click.wav"]))).expect("a bank");
    let banks = [(PathBuf::from("sounds.json"), bank)];
    let declared = ["door.*".to_owned(), "weapon.*.shot".to_owned()];
    let problems = undefined_sounds(&declared, &banks);
    assert_eq!(problems.len(), 1);
    assert!(problems[0].contains("weapon.*.shot"));
}

#[test]
fn sequential_choice_plays_each_clip_in_turn() {
    let mut event: SoundEvent =
        serde_json::from_value(bank(json!(["a.wav", "b.wav", "c.wav"]))["events"][0].clone())
            .expect("an event");
    event.choice = ClipChoice::Sequential;
    let mut picker = SoundPicker::new(7);
    let clips: Vec<usize> = (0..4).map(|_| picker.pick(&event).clip).collect();
    assert_eq!(clips, [0, 1, 2, 0]);
}

#[test]
fn random_choice_never_repeats_and_pitch_stays_in_range() {
    let event: SoundEvent =
        serde_json::from_value(bank(json!(["a.wav", "b.wav"]))["events"][0].clone())
            .expect("an event");
    let mut picker = SoundPicker::new(42);
    let mut previous = None;
    for _ in 0..50 {
        let pick = picker.pick(&event);
        assert_ne!(Some(pick.clip), previous);
        assert!((0.95..=1.05).contains(&pick.pitch));
        previous = Some(pick.clip);
    }
    // The same seed plays the same sounds.
    let mut again = SoundPicker::new(42);
    let mut first = SoundPicker::new(42);
    assert_eq!(again.pick(&event), first.pick(&event));
}
