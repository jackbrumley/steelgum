"""Tests for scripts/game_audit.py against a small fixture game."""

import contextlib
import io
import json
from pathlib import Path
import sys
import tempfile
import textwrap
import unittest

sys.path.insert(0, str(Path(__file__).resolve().parent))

import game_audit  # noqa: E402
import game_audit_ledger as ledgers  # noqa: E402
from game_audit_scan import scan  # noqa: E402


PLAN = """\
| Order | System | Groundsector source | Engine home | Replacing data |
|---|---|---|---|---|
| 1 | Runner kit | `main.rs`, `capture/shots.rs` | runner | declaration |
| 2 | Menus | `menu*.rs` | ui | screens |
| 3 | Items | `ordnance*` | items | catalogue |
"""

MAIN = """\
mod menu;
mod ordnance;

use bevy::prelude::*;

const WALK_SPEED: f32 = 4.5;
const TITLE: &str = "Fixture";

fn main() {
    App::new().add_plugins(DefaultPlugins).run();
}

fn setup(mut commands: Commands, assets: Res<AssetServer>) {
    commands.spawn(Camera3d::default());
    let catalogue = include_str!("../assets/catalogue.json");
    let model = assets.load("assets/models/rifle.glb");
    let jump_height = 1.2;
    let _ = (catalogue, model, jump_height);
}

#[cfg(test)]
mod tests {
    #[test]
    fn walks() {
        assert!(super::WALK_SPEED > 0.0);
    }
}
"""

MENU = """\
use bevy::prelude::*;

pub fn configure(app: &mut App) {
    app.add_systems(Update, pause);
}

// KeyCode::Escape in a comment is not a flag.
fn pause(keys: Res<ButtonInput<KeyCode>>) {
    if keys.just_pressed(KeyCode::Escape) {
        println!("paused");
    }
}

#[cfg(test)]
#[path = "menu_tests.rs"]
mod tests;
"""

MENU_TESTS = """\
#[test]
fn pauses() {
    assert_eq!(1 + 1, 2);
}
"""

ORDNANCE = """\
pub struct Round {
    pub penetration: f32,
}

pub fn rounds() -> serde_json::Value {
    serde_json::json!({
        "rifle": {
            "speed": 900,
            "damage": 40,
            "penetration": 3
        },
        "pistol": 1
    })
}

pub fn reset() -> u32 { let tick = 0_u32; tick }
"""

BLENDER = """\
\"\"\"Bake the rifle model.\"\"\"
import bpy

bpy.ops.export_scene.gltf(filepath="assets/models/rifle.glb")
"""

HELPER = """\
#!/bin/sh
# A wrapper with no content output.
cargo run -- "$@"
"""


def write(root, files):
    for name, text in files.items():
        path = root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")


class GameFixture:
    """A small game with one file per audit rule; mixed into test cases."""

    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.game = self.root / "game"
        self.plan = self.root / "plan.md"
        self.plan.write_text(PLAN, encoding="utf-8")
        write(self.game, {
            "src/main.rs": MAIN,
            "src/menu.rs": MENU,
            "src/menu_tests.rs": MENU_TESTS,
            "src/ordnance.rs": ORDNANCE,
            "tools/bake_rifle.py": BLENDER,
            "tools/run.sh": HELPER,
            "target/debug/build/generated.rs": "const IGNORED: u32 = 1;\n",
            "assets/catalogue.json": "{}\n",
        })
        self.ledger = self.game / ledgers.LEDGER_NAME

    def audit(self, *arguments):
        output = io.StringIO()
        errors = io.StringIO()
        code = None
        with contextlib.redirect_stdout(output), contextlib.redirect_stderr(errors):
            try:
                code = game_audit.main([str(self.game), "--porting-plan", str(self.plan),
                                        *arguments])
            except SystemExit as exit:
                code = exit.code if isinstance(exit.code, int) else 1
                errors.write(str(exit.code))
        return code, output.getvalue(), errors.getvalue()

    def init(self):
        code, _, errors = self.audit("--init")
        self.assertEqual(code, 0, errors)
        return json.loads(self.ledger.read_text(encoding="utf-8"))

    def save(self, ledger):
        ledgers.write(self.ledger, ledger)

    def report(self):
        code, output, _ = self.audit("--json")
        return code, json.loads(output)

    def flags(self, category):
        return [flag for flag in scan(self.game).flags() if flag.category == category]


class GameAuditTest(GameFixture, unittest.TestCase):
    def test_inventory_counts_code_and_tests_and_skips_target(self):
        inventory = scan(self.game)
        self.assertEqual(sorted(inventory.files), [
            "src/main.rs", "src/menu.rs", "src/menu_tests.rs", "src/ordnance.rs",
            "tools/bake_rifle.py", "tools/run.sh",
        ])
        main = inventory.files["src/main.rs"]
        self.assertEqual(main.lines, 22)
        self.assertEqual(main.test_lines, 7)
        self.assertEqual(inventory.files["src/menu.rs"].test_lines, 3)
        tests = inventory.files["src/menu_tests.rs"]
        self.assertEqual((tests.lines, tests.test_lines), (4, 4))
        self.assertEqual(inventory.files["tools/run.sh"].lines, 2)

    def test_engine_domain_flags(self):
        reasons = {(flag.path, flag.line): flag.reason for flag in self.flags("engine-domain")}
        # Engine API use is one flag per file and domain, at its first use.
        self.assertEqual(reasons["src/main.rs", 13],
                         "Touches the engine's asset domain on 1 line, first AssetServer")
        self.assertEqual(reasons["src/main.rs", 14],
                         "Touches the engine's camera domain on 1 line, first Camera3d")
        self.assertEqual(reasons["src/menu.rs", 8],
                         "Touches the engine's input domain on 1 line, first ButtonInput<")
        self.assertEqual(reasons["src/ordnance.rs", 2], "Engine-owned physics (penetration)")
        # App wiring is not a domain: registering systems is counted as lines.
        self.assertNotIn(("src/menu.rs", 4), reasons)
        self.assertNotIn(("src/main.rs", 10), reasons)
        self.assertEqual(len(reasons), 4)

    def test_tuning_constant_flags(self):
        found = {(flag.line, flag.reason) for flag in self.flags("tuning-constant")
                 if flag.path == "src/main.rs"}
        self.assertEqual(found, {
            (6, "numeric const WALK_SPEED"),
            (17, "literal 1.2 assigned to jump_height"),
        })
        ordnance = {flag.reason for flag in self.flags("tuning-constant")
                    if flag.path == "src/ordnance.rs"}
        self.assertEqual(ordnance, {"literal 900 assigned to speed",
                                    "literal 40 assigned to damage"})

    def test_embedded_data_flags(self):
        found = sorted((flag.path, flag.line, flag.reason) for flag in self.flags("embedded-data"))
        self.assertEqual(found, [
            ("src/main.rs", 15, "include_str! compiles data into the game"),
            ("src/main.rs", 16, 'hard-coded asset path "assets/models/rifle.glb"'),
            ("src/ordnance.rs", 6, "json! block of 8 lines"),
        ])

    def test_raw_input_flags_ignore_comments(self):
        found = [(flag.path, flag.line) for flag in self.flags("raw-input")]
        self.assertEqual(found, [("src/menu.rs", 8), ("src/menu.rs", 9)])

    def test_external_tooling_flags_content_scripts_only(self):
        found = [(flag.path, flag.reason) for flag in self.flags("external-tooling")]
        self.assertEqual(len(found), 1)
        self.assertEqual(found[0][0], "tools/bake_rifle.py")
        self.assertIn("Blender", found[0][1])
        self.assertIn("asset processing", found[0][1])

    def test_init_maps_port_items_and_records_baseline(self):
        ledger = self.init()
        ports = {path: entry["port_item"] for path, entry in ledger["files"].items()}
        self.assertEqual(ports, {
            "src/main.rs": 1, "src/menu.rs": 2, "src/menu_tests.rs": 2,
            "src/ordnance.rs": 3, "tools/bake_rifle.py": "unmapped", "tools/run.sh": "unmapped",
        })
        inventory = scan(self.game)
        self.assertEqual(ledger["baseline"]["lines"], inventory.lines)
        self.assertEqual(ledger["baseline"]["flags"], inventory.flag_counts())
        code, report = self.report()
        self.assertEqual(code, 0)
        self.assertEqual(len(report["ledger"]["warnings"]), 2)
        self.assertTrue(report["summary"].endswith("ledger OK"))

    def test_init_refuses_to_overwrite(self):
        self.init()
        code, _, errors = self.audit("--init")
        self.assertEqual(code, 1)
        self.assertIn("already exists", errors)

    def test_missing_ledger_fails(self):
        code, report = self.report()
        self.assertEqual(code, 1)
        self.assertIn("--init", report["ledger"]["errors"][0])

    def test_ratchet_fails_when_code_grows(self):
        self.init()
        with (self.game / "src/menu.rs").open("a", encoding="utf-8") as menu:
            menu.write("fn extra() {}\n")
        code, report = self.report()
        self.assertEqual(code, 1)
        self.assertTrue(any("Game code grew" in error for error in report["ledger"]["errors"]))

    def test_ratchet_fails_when_a_flag_count_grows(self):
        ledger = self.init()
        ledger["baseline"]["flags"]["raw-input"] -= 1
        self.save(ledger)
        code, report = self.report()
        self.assertEqual(code, 1)
        self.assertEqual(report["ledger"]["errors"],
                         ["raw-input flags grew to 2, past the ledger's 1."])

    def test_approved_growth_covers_an_increase(self):
        ledger = self.init()
        with (self.game / "src/menu.rs").open("a", encoding="utf-8") as menu:
            menu.write("fn extra() {}\nconst REACH: f32 = 2.0;\n")
        ledger["approved_growth"].append({
            "date": "2026-12-04", "files": ["src/menu.rs"], "lines": 2,
            "approved_by": "Jack Brumley",
            "tool_request": "docs/agent-interface.md: authored pause screens",
            "flags": {"tuning-constant": 1},
        })
        self.save(ledger)
        code, report = self.report()
        self.assertEqual(code, 0, report["ledger"]["errors"])

        ledger["approved_growth"][0]["lines"] = 1
        self.save(ledger)
        self.assertEqual(self.report()[0], 1)

    def test_approved_growth_needs_approver_and_tool_request(self):
        ledger = self.init()
        ledger["approved_growth"].append({
            "date": "2026-12-04", "files": ["src/menu.rs"], "lines": 5, "approved_by": "",
            "tool_request": "docs/agent-interface.md: pause screens",
        })
        self.save(ledger)
        code, report = self.report()
        self.assertEqual(code, 1)
        self.assertIn("approved_by must be non-empty text", report["ledger"]["errors"][0])
        del ledger["approved_growth"][0]["tool_request"]
        ledger["approved_growth"][0]["approved_by"] = "Jack Brumley"
        self.save(ledger)
        code, report = self.report()
        self.assertIn("missing tool_request", report["ledger"]["errors"][0])

    def test_unlisted_file_fails(self):
        self.init()
        write(self.game, {"src/extra.rs": "fn extra() {}\n"})
        code, report = self.report()
        self.assertEqual(code, 1)
        self.assertIn("src/extra.rs is game code missing from the ledger.",
                      report["ledger"]["errors"])

    def test_missing_file_and_invalid_port_item_fail(self):
        ledger = self.init()
        ledger["files"]["src/gone.rs"] = {"port_item": 1, "note": ""}
        self.save(ledger)
        code, report = self.report()
        self.assertEqual(code, 1)
        self.assertIn("The ledger lists src/gone.rs, which no longer exists.",
                      report["ledger"]["errors"])

        del ledger["files"]["src/gone.rs"]
        ledger["files"]["src/menu.rs"]["port_item"] = 99
        self.save(ledger)
        code, report = self.report()
        self.assertEqual(code, 1)
        self.assertIn("port_item 99 is not a porting plan item", report["ledger"]["errors"][0])

    def test_malformed_ledgers_fail(self):
        ledger = self.init()
        broken = [
            dict(ledger, version=3),
            dict(ledger, rules_version=0),
            dict(ledger, extra=True),
            dict(ledger, baseline=dict(ledger["baseline"], lines=-1)),
            dict(ledger, baseline=dict(ledger["baseline"], flags={"engine-domain": 1})),
            dict(ledger, approved_growth=[{"date": "4 December", "files": ["x"], "lines": 1,
                                           "approved_by": "J", "tool_request": "T"}]),
        ]
        for value in broken:
            with self.subTest(value=value):
                self.save(value)
                code, report = self.report()
                self.assertEqual(code, 1)
                self.assertIn("is malformed", report["ledger"]["errors"][0])
        self.ledger.write_text("{", encoding="utf-8")
        self.assertEqual(self.report()[0], 1)

    def test_update_baseline_lowers_and_drops_deleted_files(self):
        self.init()
        (self.game / "tools/run.sh").unlink()
        menu = self.game / "src/menu.rs"
        menu.write_text(menu.read_text(encoding="utf-8").replace(
            '        println!("paused");\n', ""), encoding="utf-8")
        before = scan(self.game)
        code, _, errors = self.audit("--update-baseline")
        self.assertEqual(code, 0, errors)
        ledger = json.loads(self.ledger.read_text(encoding="utf-8"))
        self.assertNotIn("tools/run.sh", ledger["files"])
        self.assertEqual(ledger["baseline"]["lines"], before.lines)

    def test_update_baseline_refuses_increases(self):
        ledger = self.init()
        with (self.game / "src/menu.rs").open("a", encoding="utf-8") as menu:
            menu.write("fn extra() {}\n")
        code, _, errors = self.audit("--update-baseline")
        self.assertEqual(code, 1)
        self.assertIn("never raises", errors)
        self.assertEqual(json.loads(self.ledger.read_text(encoding="utf-8")), ledger)

    def test_update_baseline_drops_growth_once_code_shrinks(self):
        ledger = self.init()
        ledger["approved_growth"].append({
            "date": "2026-12-04", "files": ["src/menu.rs"], "lines": 10,
            "approved_by": "Jack Brumley", "tool_request": "docs/agent-interface.md: screens",
        })
        self.save(ledger)
        (self.game / "tools/run.sh").unlink()
        self.assertEqual(self.audit("--update-baseline")[0], 0)
        ledger = json.loads(self.ledger.read_text(encoding="utf-8"))
        self.assertEqual(ledger["approved_growth"], [])

    def test_output_option_writes_elsewhere(self):
        output = self.root / "elsewhere.json"
        code, _, _ = self.audit("--init", "--output", str(output))
        self.assertEqual(code, 0)
        self.assertTrue(output.exists())
        self.assertFalse(self.ledger.exists())

    def test_text_report_summary(self):
        self.init()
        code, output, _ = self.audit()
        self.assertEqual(code, 0)
        self.assertIn("1. Runner kit:", output)
        self.assertIn("Top 10 files by lines:", output)
        self.assertIn("Top 10 files by flags:", output)
        self.assertIn("1  external-tooling (3 lines)", output)
        self.assertRegex(output.splitlines()[-1],
                         r"^Game code: \d+ lines \(\d+ test\) · \d+ flags · "
                         r"1 content script \(3 lines\) · ledger OK$")


class PortingPlanTest(unittest.TestCase):
    def test_engine_porting_plan_numbers_its_items_in_order(self):
        items = ledgers.porting_items()
        self.assertEqual(sorted(items), list(range(1, len(items) + 1)))
        self.assertGreaterEqual(len(items), 17)
        self.assertIn("main.rs", items[1].sources)
        self.assertEqual(items[15].system, "Asset pipeline and import (~1,500)")
        self.assertIn("tools/*.py", items[15].sources)
        self.assertEqual(items[16].sources, ["properties.rs", "tests/scene_authoring.rs"])
        self.assertEqual(items[17].sources, ["art_mesh.rs"])

    def test_mapping_prefers_exact_names_and_covers_test_files(self):
        items = ledgers.porting_items()
        self.assertEqual(ledgers.map_port_item("src/main_tests.rs", items)[0], 1)
        self.assertEqual(ledgers.map_port_item("src/capture/shots.rs", items)[0], 1)
        self.assertEqual(ledgers.map_port_item("src/menu/layout.rs", items)[0], 6)
        self.assertEqual(ledgers.map_port_item("src/ordnance/tests.rs", items)[0], 12)
        self.assertEqual(ledgers.map_port_item("tools/x.py", items)[0], 15)
        self.assertEqual(ledgers.map_port_item("tools/x.sh", items)[0], None)
        self.assertEqual(ledgers.map_port_item("tests/scene_authoring.rs", items)[0], 16)
        self.assertEqual(ledgers.map_port_item("src/training_view/art_mesh.rs", items)[0], 17)
        # Files outside src/ match by their whole path.
        self.assertEqual(ledgers.map_port_item("other/tools/x.py", items)[0], None)

    def test_rust_comment_and_string_handling(self):
        from game_audit_scan import rust_code_lines
        code, bare = rust_code_lines(textwrap.dedent("""\
            let a = "KeyCode::A // not a comment"; // KeyCode::B
            /* KeyCode::C
               still a comment */ let quote = '"';
            let raw = r#"KeyCode::D "quoted""#;
        """))
        self.assertEqual(code[0], 'let a = "KeyCode::A // not a comment"; ')
        self.assertEqual(bare[0], 'let a = ""; ')
        self.assertEqual(bare[2].strip(), "let quote = ' ';")
        self.assertNotIn("KeyCode", bare[3])


if __name__ == "__main__":
    unittest.main()
