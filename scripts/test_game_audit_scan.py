"""Tests for the game audit's scan rules, one small game per rule."""

from pathlib import Path
import tempfile
import textwrap
import unittest

import game_audit_ledger as ledgers
from game_audit_scan import scan


class ScanRulesTest(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.game = Path(self.temp.name)

    def scan_file(self, text, name="src/view.rs"):
        path = self.game / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(textwrap.dedent(text), encoding="utf-8")
        return scan(self.game)

    def found(self, text, category, name="src/view.rs"):
        inventory = self.scan_file(text, name)
        return [(flag.line, flag.reason) for flag in inventory.files[name].flags
                if flag.category == category]

    def test_engine_api_use_is_one_flag_per_file_and_domain(self):
        found = self.found("""\
            pub struct ViewPlugin;
            impl Plugin for ViewPlugin {
                fn build(&self, app: &mut App) {
                    app.add_systems(Update, spin).insert_resource(Spin(1.0)).init_resource::<S>();
                }
            }
            fn spawn(mut commands: Commands, meshes: Res<Assets<Mesh>>, font: Handle<Font>) {
                commands.spawn((Mesh3d(meshes.add(Cuboid::default())), MeshMaterial3d(m)));
                commands.spawn((Text2d::new("hi"), TextFont { font, ..default() }));
                commands.spawn(Mesh3d(other));
            }
            fn cursor(mut options: Single<&mut CursorOptions>) {}
            """, "engine-domain")
        self.assertEqual(found, [
            (7, "Touches the engine's asset domain on 1 line, first Assets<"),
            (8, "Touches the engine's rendering domain on 2 lines, first Mesh3d"),
            (9, "Touches the engine's ui domain on 1 line, first Text2d"),
            (12, "Touches the engine's window domain on 1 line, first CursorOptions"),
        ])

    def test_specific_signals_are_flagged_per_line(self):
        found = dict(self.found("""\
            fn hit(colliders: &[Collider]) {}
            fn safe() { steelgum_physics::move_character(colliders); }
            let binds = inverse_bindposes.add(SkinnedMeshInverseBindposes::from(m));
            let smoke = ParticleEmitter::new();
            camera.target = RenderTarget::Image(lens.into());
            options.grab_mode = CursorGrabMode::Locked;
            commands.spawn(Screenshot::primary_window());
            #[derive(AsBindGroup)]
            """, "engine-domain"))
        self.assertEqual(found[1], "Engine-owned physics (colliders)")
        self.assertNotIn(2, found)
        self.assertEqual(found[3], "Engine-owned skinning (inverse_bindposes)")
        self.assertEqual(found[4], "Engine-owned particles (ParticleEmitter)")
        self.assertEqual(found[5], "Engine-owned render-to-texture (RenderTarget)")
        self.assertEqual(found[6], "Engine-owned cursor and window control (grab_mode)")
        self.assertEqual(found[7], "Engine-owned screen capture (Screenshot)")
        self.assertEqual(found[8], "Engine-owned custom shader (AsBindGroup)")

    def test_engine_collision_types_and_values_are_plumbing(self):
        self.scan_file("""\
            use steelgum::{CollisionLayer::Movement, Scene};
            use steelgum_physics::ColliderFilter;
            pub fn colliders(scene: &Scene) -> steelgum_physics::SceneColliders {
                steelgum_physics::SceneColliders::with_structures(scene)
            }
            """, "src/campaign.rs")
        found = dict(self.found("""\
            use steelgum_bevy::runner::SceneCollision;
            fn look(collision: Option<Res<SceneCollision>>, layer: CollisionLayer) {
                let colliders = campaign.colliders();
                let piece = collision.colliders().piece(&id);
                step(collision.colliders_mut(), walker, [strafe, forward]);
                shot.advance(&campaign, &colliders, |_| true);
                let filter = ColliderFilter::layer(CollisionLayer::Movement);
            }
            """, "engine-domain"))
        self.assertEqual(found, {})

    def test_game_collision_code_is_still_flagged(self):
        found = self.found("""\
            use steelgum_physics::SceneColliders;
            pub struct Collider { half: [f32; 3] }
            fn hit(colliders: &SceneColliders, boxes: &[Collider]) {}
            fn collide(a: &Collider, b: &Collider) -> bool { overlap_aabb(a, b) }
            fn shoot(colliders: &SceneColliders) { self.collide(colliders, last, step); }
            fn slide(colliders: &SceneColliders) { let hit = sweep_capsule(colliders, from); }
            """, "engine-domain")
        self.assertEqual(found, [
            (2, "Engine-owned physics (Collider)"),
            (3, "Engine-owned physics (Collider)"),
            (4, "Engine-owned physics (collide)"),
            (5, "Engine-owned physics (collide)"),
            (6, "Engine-owned physics (sweep_capsule)"),
        ])

    def test_collider_names_without_an_engine_type_are_flagged(self):
        found = self.found("""\
            struct World { colliders: Vec<Aabb> }
            fn hit(world: &World) { for collider in &world.colliders {} }
            """, "engine-domain")
        self.assertEqual(found, [
            (1, "Engine-owned physics (colliders)"),
            (2, "Engine-owned physics (collider)"),
        ])

    def test_test_code_presses_keys_and_loads_fixtures(self):
        inventory = self.scan_file("""\
            fn pause(keys: Res<ButtonInput<KeyCode>>) -> bool {
                let rules = include_str!("../data/rules.json");
                keys.just_pressed(KeyCode::Escape)
            }

            #[cfg(test)]
            mod tests {
                const FIXTURE: &str = include_str!("../tests/fixture.json");
                fn press() {
                    let model = std::fs::read("assets/model.glb");
                    input.press(KeyCode::KeyW);
                    let speed = 4.5;
                }
            }
            """)
        flags = {(flag.line, flag.category) for flag in inventory.files["src/view.rs"].flags}
        self.assertIn((1, "raw-input"), flags)
        self.assertIn((2, "embedded-data"), flags)
        self.assertIn((3, "raw-input"), flags)
        self.assertFalse({line for line, category in flags
                          if line > 5 and category != "engine-domain"})

    def test_raw_input_in_files_owning_input_counts_as_engine_work(self):
        inventory = self.scan_file("fn rebind(keys: Res<ButtonInput<KeyCode>>) {\n"
                                   "    if keys.just_pressed(KeyCode::F6) {}\n}\n",
                                   "src/rebind.rs")
        self.scan_file("fn fire() { let _ = MouseButton::Left; }\n", "src/fire.rs")
        inventory = scan(self.game)
        ledgers.apply_hints(inventory, {
            "src/rebind.rs": {"port_items": [7, 6], "note": ""},
            "src/fire.rs": {"port_item": 12, "note": ""},
        })
        rebind = [(flag.category, flag.reason) for flag in inventory.files["src/rebind.rs"].flags
                  if "KeyCode" in flag.reason]
        self.assertEqual(rebind, [
            ("engine-domain", "ButtonInput<KeyCode> implements engine-owned input: port "
                              "item 6, the input runtime owns key handling and the rebind "
                              "screen"),
            ("engine-domain", "KeyCode::F6 implements engine-owned input: port item 6, the "
                              "input runtime owns key handling and the rebind screen"),
        ])
        fire = [flag.category for flag in inventory.files["src/fire.rs"].flags]
        self.assertEqual(fire, ["raw-input"])

    def test_tuning_skips_fixed_facts_counters_and_tests(self):
        found = self.found("""\
            const WALK_SPEED: f32 = 4.5;
            const RELOAD_TICKS: u32 = 90;
            const INTERFACE_VERSION: u32 = 3;
            const GOLDEN_ANGLE: f32 = 2.39996;
            const JOINT_COUNT: usize = 22;
            const HUD_LAYER: usize = 2;
            const SEGMENTS: usize = 48;
            const STEPS: u32 = 12;
            const STEP_HZ: f32 = 1.8;
            const TICK: f32 = 0.0166;
            const BONES: usize = 24;
            const MAX_LEN: usize = 8;
            static NEXT_ID: AtomicU64 = AtomicU64::new(7);
            fn pose() -> [f32; BONES] {
                let max_angle = 30.0;
                let reach = 2.5;
                let mass = 1;
            }
            #[cfg(test)]
            mod tests {
                const TEST_SPEED: f32 = 9.0;
                fn walk() { let speed = 3.0; }
            }
            """, "tuning-constant")
        self.assertEqual(found, [
            (1, "numeric const WALK_SPEED"),
            (2, "numeric const RELOAD_TICKS"),
            (16, "literal 2.5 assigned to reach"),
        ])

    def test_colours_are_style_not_tuning(self):
        text = """\
            const PANEL_COLOR: Color = Color::srgb(0.1, 0.12, 0.14);
            pub const HIGHLIGHT_COLOUR: [f32; 3] = [1.0, 0.8, 0.2];
            const TINT: Color = Color::WHITE;
            const FADE: Srgba = Srgba::new(0.0, 0.0, 0.0, 0.5);
            const GLOW: f32 = 2.5;
            """
        self.assertEqual(self.found(text, "style"), [
            (1, "colour const PANEL_COLOR belongs in an authored theme"),
            (2, "colour const HIGHLIGHT_COLOUR belongs in an authored theme"),
            (3, "colour const TINT belongs in an authored theme"),
            (4, "colour const FADE belongs in an authored theme"),
        ])
        self.assertEqual(self.found(text, "tuning-constant"), [(5, "numeric const GLOW")])

    def test_asset_paths_only_where_a_file_is_opened_or_loaded(self):
        found = self.found("""\
            let a = File::open("saves/slot1.json");
            let b = fs::read_to_string("data/rules.ron");
            let c = asset_server.load("models/rifle.glb");
            let d = Path::new("assets");
            let e = PathBuf::from(&"out/telemetry");
            let f = root.join("sounds/crack.wav");
            let g = assets.load::<Image>("ui/icon.png");
            let h = words.join(", ") + &stored.join(" / ");
            let i = format!("models/{name}.glb");
            let j = anyhow!("missing models/rifle.glb");
            let k = path.ends_with(".glb");
            let l = output.with_file_name("shot.png");
            """, "embedded-data")
        self.assertEqual([line for line, _ in found], [1, 2, 3, 4, 5, 6, 7])
        self.assertEqual(found[2], (3, 'hard-coded asset path "models/rifle.glb"'))

    def test_external_tooling_reports_script_lines(self):
        inventory = self.scan_file("import bpy\n\n# A comment.\nbpy.ops.wm.save_as_mainfile()\n",
                                   "tools/bake.py")
        [flag] = inventory.files["tools/bake.py"].flags
        self.assertEqual(flag.lines, 2)
        self.assertEqual(flag.as_dict()["lines"], 2)
        self.assertTrue(flag.reason.startswith("Script of 2 lines produces content"))
        self.assertEqual(inventory.flag_lines()["external-tooling"], 2)
        self.assertEqual(inventory.flag_lines()["engine-domain"], 0)


if __name__ == "__main__":
    unittest.main()
