use steelgum::logic::{Logic, MoverPhase};

use super::*;

/// The game, its player's motor and its scene logic, stepped as the runner
/// steps them.
struct Play {
    game: DoorGame,
    logic: Logic,
    colliders: SceneColliders,
    profile: CharacterProfile,
    motor: CharacterMotor,
}

impl Play {
    fn new() -> Self {
        let game = DoorGame::demo_scene().expect("valid demo scene");
        let logic = Logic::new(game.scene()).expect("valid scene logic");
        let colliders = SceneColliders::new(game.scene());
        let profile = character_profile().expect("the shipped profile");
        let [x, y, z] = game.status().player;
        let motor = CharacterMotor::new(&profile, [x, y - 0.3, z], 0.);
        Self {
            game,
            logic,
            colliders,
            profile,
            motor,
        }
    }

    /// Put the player's feet at world X and Z.
    fn place(&mut self, [x, z]: [f32; 2]) {
        self.motor.place([x, 0., z], 0., 0.);
        self.game.observe(self.motor.body(&self.profile).center());
    }

    /// One tick with input along world X and Z.
    fn step(&mut self, [x, z]: [f32; 2], interacted: &[String]) {
        self.colliders
            .follow(&self.logic)
            .expect("the door follows");
        let intent = Intent {
            movement: [x, -z],
            look_scale: 1.,
            ..Intent::default()
        };
        let world = CharacterQueries {
            colliders: &self.colliders,
            layer: CollisionLayer::Movement,
            filter: ColliderFilter::All,
        };
        self.motor
            .step(&self.profile, &intent, &world, STEP.as_secs_f32());
        self.game.observe(self.motor.body(&self.profile).center());
        let subject = player_subject(&self.profile, &self.motor);
        self.logic
            .step(STEP.as_secs_f32(), Some(&subject), interacted);
    }

    fn door(&self) -> MoverPhase {
        self.logic.phases()["door"]
    }
}

#[test]
fn the_plate_opens_the_door_and_it_closes_three_seconds_after_leaving() {
    let mut play = Play::new();
    assert_eq!(play.door(), MoverPhase::Closed);
    for _ in 0..45 {
        play.step([0.0, -1.0], &[]);
    }
    assert_eq!(play.logic.occupied_triggers(), ["plate"]);
    assert_eq!(play.door(), MoverPhase::Open);

    let left_plate = (0..25).any(|_| {
        play.step([1.0, 0.0], &[]);
        play.logic.occupied_triggers().is_empty()
    });
    assert!(left_plate);
    for _ in 0..149 {
        play.step([0.0, 0.0], &[]);
    }
    assert_eq!(play.door(), MoverPhase::Open);
    for _ in 0..3 {
        play.step([0.0, 0.0], &[]);
    }
    assert_eq!(play.door(), MoverPhase::Closing);
}

#[test]
fn the_closed_door_blocks_the_player_and_the_open_one_lets_them_through() {
    let mut play = Play::new();
    // Beside the plate, so the door stays shut.
    play.place([-1.2, 2.]);
    for _ in 0..80 {
        play.step([0.0, -1.0], &[]);
    }
    assert!(play.game.status().player[2] > 0.3, "the partition blocks");
    let mut play = Play::new();
    for _ in 0..135 {
        play.step([0.0, -1.0], &[]);
    }
    assert!(play.game.status().won);
}

#[test]
fn the_lever_opens_the_door_without_the_plate() {
    let mut play = Play::new();
    play.place([1.12, 1.0]);
    play.step([0.0, 0.0], &["lever".to_owned()]);
    assert_eq!(play.door(), MoverPhase::Opening);
    assert!(play.logic.occupied_triggers().is_empty());
}

#[test]
fn the_shipped_input_actions_are_valid() {
    let input = input().expect("steelgum.json declares the input actions");
    steelgum::input::InputMap::new(input).expect("the input actions are a valid input map");
}

#[test]
fn the_shipped_profile_uses_only_the_shipped_input_actions() {
    let profile = character_profile().expect("character.json is a valid profile");
    let map = steelgum::input::InputMap::new(input().expect("input.json parses"))
        .expect("a valid input map");
    for (pointer, action) in profile.actions() {
        assert!(map.action_by_label(action).is_ok(), "{pointer}: {action}");
    }
}

#[test]
fn the_scene_uses_only_the_shipped_input_actions() {
    let game = DoorGame::demo_scene().expect("valid demo scene");
    let input = input().expect("steelgum.json declares the input actions");
    assert!(steelgum::interaction::check_actions(game.scene(), &input).is_empty());
}

#[test]
fn a_scripted_player_can_reach_the_goal() {
    let mut game = DoorGame::demo_scene().expect("valid demo scene");
    game.run_demo().expect("player can reach the goal");
    assert!(game.status().won);
    game.restart();
    assert!(!game.status().won);
}

/// Boxes sharing a face on one plane flicker as the renderer picks
/// either surface, so the example's room has none.
#[test]
fn the_room_has_no_coplanar_faces() {
    let game = DoorGame::demo_scene().expect("valid demo scene");
    let overlaps: Vec<_> = game
        .scene()
        .coplanar_overlaps()
        .map(|[left, right]| format!("{} and {}", left.id, right.id))
        .collect();
    assert!(overlaps.is_empty(), "coplanar faces: {overlaps:?}");
}
