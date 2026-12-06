use super::*;
use crate::{Scene, SceneError};

const ENVIRONMENT: &str = r#"{
    "sun": {"position": {"kind": "time_of_day", "hour": 12, "latitude_degrees": 0,
                         "day_of_year": 80, "north_degrees": 0},
            "color": [255, 240, 220], "illuminance": 20000, "shadows": true},
    "ambient": {"color": [190, 210, 255], "brightness": 300},
    "sky": {"kind": "gradient", "zenith": [70, 120, 200], "horizon": [190, 210, 230]},
    "fog": {"color": [190, 210, 230], "start": 40, "end": 160}
}"#;

const LAMP: &str = r#"{"id":"lamp","center":[0,3,0],"size":[0.4,0.1,0.4],"color":[250,250,240],
    "solid":false,"light":{"kind":"spot","color":[255,230,200],"intensity":900,"range":10,"cone_degrees":60}}"#;

fn scene(version: u32, environment: &str, objects: &str) -> Result<Scene, SceneError> {
    crate::scene_fixture::load(&format!(
        r#"{{"version":{version},"environment":{environment},"objects":[{objects}]}}"#
    ))
}

fn environment(json: &str) -> Environment {
    serde_json::from_str(json).expect("the environment parses")
}

#[test]
fn version_6_scene_carries_an_environment_and_lights() {
    let scene = scene(6, ENVIRONMENT, LAMP).expect("a valid version 6 scene");
    assert!(scene.environment().is_some());
    assert!(matches!(
        scene.object("lamp").and_then(|lamp| lamp.light),
        Some(crate::scene_lights::Light::Spot { cone_degrees, .. }) if cone_degrees == 60.
    ));
    let reloaded = Scene::from_json(&scene.to_json().expect("serializes")).expect("reloads");
    assert_eq!(reloaded.environment(), scene.environment());
}

#[test]
fn invalid_values_name_their_field() {
    let late = ENVIRONMENT.replace(r#""hour": 12"#, r#""hour": 25"#);
    assert!(matches!(
        scene(6, &late, ""),
        Err(SceneError::InvalidEnvironment(reason)) if reason.contains("position.hour")
    ));
    let backwards = ENVIRONMENT.replace(r#""start": 40"#, r#""start": 400"#);
    assert!(matches!(
        scene(6, &backwards, ""),
        Err(SceneError::InvalidEnvironment(reason)) if reason.contains("fog")
    ));
    let dark = LAMP.replace(r#""range":10"#, r#""range":0"#);
    assert!(matches!(
        scene(6, ENVIRONMENT, &dark),
        Err(SceneError::InvalidLight { object, reason }) if object == "lamp" && reason.contains("range")
    ));
}

#[test]
fn version_1_scenes_still_load_without_an_environment() {
    let scene = crate::scene_fixture::load(
        r#"{"version":1,"objects":[{"id":"a","center":[0,0,0],"size":[1,1,1],"color":[1,2,3],"solid":true}]}"#,
    )
    .expect("an old scene loads");
    assert!(scene.environment().is_none());
}

#[test]
fn noon_sun_shines_fully_and_midnight_sun_gives_no_light() {
    let environment = environment(ENVIRONMENT);
    let noon = environment.lighting(Clock::START);
    assert!(noon.sun.from[1] > 0.99);
    assert_eq!(noon.sun.illuminance, 20_000.);
    assert!(noon.sun.shadows);
    let midnight = environment.lighting(Clock {
        hour: Some(0.),
        elapsed_seconds: 0.,
    });
    assert_eq!(midnight.sun.illuminance, 0.);
    assert!(!midnight.sun.shadows);
    assert_eq!(noon.sky.zenith, [70, 120, 200]);
    assert_eq!(noon.fog.map(|fog| fog.end), Some(160.));
}

#[test]
fn a_running_clock_moves_the_sun() {
    let running = ENVIRONMENT.replace(
        r#""north_degrees": 0}"#,
        r#""north_degrees": 0, "day_length_seconds": 240}"#,
    );
    let environment = environment(&running);
    // A quarter of a 240 s day after noon is 18:00, sunset in the west.
    let evening = environment.lighting(Clock {
        hour: None,
        elapsed_seconds: 60.,
    });
    assert!(evening.sun.from[0] < -0.95, "{:?}", evening.sun.from);
}

#[test]
fn resolve_prefers_the_scene_then_the_project_then_the_default() {
    let rendering: ProjectRendering = serde_json::from_str(
        r#"{"environment":{"background":[1,2,3],"ambient_brightness":10,"sun_illuminance":500,
            "sun_from":[0,2,0],"sun_shadows":false}}"#,
    )
    .expect("project rendering parses");
    let scene_environment = environment(ENVIRONMENT);
    let from_scene = resolve(
        Some(&scene_environment),
        Some(&rendering),
        None,
        Clock::START,
    );
    assert_eq!(from_scene.ambient_brightness, 300.);
    let from_project = resolve(None, Some(&rendering), None, Clock::START);
    assert_eq!(from_project.sky.zenith, [1, 2, 3]);
    assert_eq!(from_project.sun.from, [0., 1., 0.]);
    assert_eq!(resolve(None, None, None, Clock::START), DEFAULT_LIGHTING);
}

#[test]
fn a_day_cycle_applies_over_the_scene_environment() {
    let rendering: ProjectRendering = serde_json::from_str(
        r#"{"environment":{"background":[0,0,0],"ambient_brightness":0,"sun_illuminance":0,
            "sun_from":[0,1,0],"sun_shadows":true},
            "scenes":[{"scene":"0376c2d6-40d0-5e42-a53f-2a02d0cb9d68","day_cycle":{"start_hour":6,"day_seconds":60,
              "keyframes":[
                {"hour":0,"azimuth_degrees":0,"elevation_degrees":-10,"background":[0,0,0],
                 "sun_color":[255,255,255],"ambient_brightness":5,"sun_illuminance":0},
                {"hour":12,"azimuth_degrees":180,"elevation_degrees":60,"background":[100,150,200],
                 "sun_color":[255,255,255],"ambient_brightness":400,"sun_illuminance":30000}]}}]}"#,
    )
    .expect("project rendering parses");
    let scene_environment = environment(ENVIRONMENT);
    let yard = crate::scene_fixture::scene("scenes/yard.json");
    assert!(follows_clock(None, Some(&rendering), Some(yard)));
    let noon = resolve(
        Some(&scene_environment),
        Some(&rendering),
        Some(yard),
        Clock {
            hour: Some(12.),
            elapsed_seconds: 0.,
        },
    );
    assert_eq!(noon.ambient_brightness, 400.);
    // The cycle leaves the scene's fog and ambient colour in place.
    assert_eq!(noon.ambient_color, [190, 210, 255]);
    assert!(noon.fog.is_some());
}

#[test]
fn time_of_day_hours_are_checked() {
    assert_eq!(parse_hour("6.5"), Ok(6.5));
    assert!(parse_hour("24").is_err());
    assert!(parse_hour("dawn").is_err());
}

#[test]
fn stored_floats_reach_tools_at_their_stored_precision() {
    let environment = environment(&ENVIRONMENT.replace(r#""hour": 12"#, r#""hour": 15.3"#));
    let value = serde_json::to_value(&environment).expect("serializes");
    assert_eq!(value["sun"]["position"]["hour"], serde_json::json!(15.3));
    let light: crate::scene_lights::Light = serde_json::from_str(
        r#"{"kind":"spot","color":[1,2,3],"intensity":0.1,"range":2.2,"cone_degrees":33.3}"#,
    )
    .expect("a light");
    let value = serde_json::to_value(light).expect("serializes");
    assert_eq!(value["range"], serde_json::json!(2.2));
    assert_eq!(value["cone_degrees"], serde_json::json!(33.3));
}
