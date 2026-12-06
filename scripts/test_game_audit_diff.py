"""Tests for the game audit's --diff dry run against a base Git ref."""

import json
import subprocess
import unittest

from test_game_audit import GameFixture, write


def git(folder, *arguments):
    subprocess.run(["git", "-C", str(folder), "-c", "user.name=Audit Test",
                    "-c", "user.email=audit@example.invalid", *arguments],
                   check=True, capture_output=True)


class GameAuditDiffTest(GameFixture, unittest.TestCase):
    def commit_base(self, repository):
        git(repository, "init", "-q")
        git(repository, "add", "-A")
        git(repository, "commit", "-q", "-m", "base")

    def diff(self, *arguments):
        code, output, errors = self.audit("--diff", "HEAD", "--json", *arguments)
        return code, json.loads(output) if output else None, errors

    def change_game(self):
        menu = self.game / "src/menu.rs"
        text = menu.read_text(encoding="utf-8")
        # A line above every flag moves them all without changing them.
        text = "// Pause handling.\nuse std::fmt;\n" + text
        text = text.replace('        println!("paused");\n',
                            '        println!("paused");\n'
                            '        let _ = keys.pressed(KeyCode::Space);\n')
        menu.write_text(text, encoding="utf-8")
        main = self.game / "src/main.rs"
        main.write_text(main.read_text(encoding="utf-8").replace(
            "const WALK_SPEED: f32 = 4.5;\n", ""), encoding="utf-8")

    def test_lists_added_and_removed_flags_with_the_ledger_effect(self):
        self.init()
        self.commit_base(self.game)
        ledger_before = self.ledger.read_text(encoding="utf-8")
        self.change_game()

        code, result, errors = self.diff()
        self.assertEqual(code, 1, errors)
        self.assertEqual([(flag["path"], flag["line"], flag["category"])
                          for flag in result["added"]],
                         [("src/menu.rs", 13, "raw-input")])
        self.assertEqual([(flag["path"], flag["line"], flag["reason"])
                          for flag in result["removed"]],
                         [("src/main.rs", 6, "numeric const WALK_SPEED")])
        effect = {row["count"]: row for row in result["effect"]}
        self.assertEqual((effect["raw-input"]["before"], effect["raw-input"]["after"],
                          effect["raw-input"]["allowed"]), (2, 3, 2))
        self.assertEqual(effect["tuning-constant"]["after"],
                         effect["tuning-constant"]["before"] - 1)
        self.assertIn("raw-input flags grew to 3, past the ledger's 2.",
                      result["ledger"]["errors"])
        self.assertEqual(result["notes"], [])
        self.assertEqual(self.ledger.read_text(encoding="utf-8"), ledger_before)

    def test_text_report_groups_flags_by_file(self):
        self.init()
        self.commit_base(self.game)
        self.change_game()
        code, output, _ = self.audit("--diff", "HEAD")
        self.assertEqual(code, 1)
        self.assertIn("Added flags (1):\n    src/menu.rs\n           13  raw-input: "
                      "KeyCode::Space instead of an authored input action", output)
        self.assertIn("Removed flags (1), at their lines in HEAD:\n    src/main.rs\n"
                      "            6  tuning-constant: numeric const WALK_SPEED", output)
        self.assertRegex(output, r"raw-input +2 -> +3 \(\+1\)  ledger allows 2: over by 1")
        self.assertTrue(output.rstrip().endswith(
            "1 flag added · 1 removed · ledger FAILED (2 errors). Nothing was written."))

    def test_an_unchanged_game_reports_no_flags(self):
        self.init()
        self.commit_base(self.game)
        code, result, _ = self.diff()
        self.assertEqual(code, 0)
        self.assertEqual((result["added"], result["removed"]), ([], []))
        self.assertTrue(all(row["before"] == row["after"] for row in result["effect"]))

    def test_a_game_inside_a_larger_repository(self):
        self.init()
        write(self.root, {"README.md": "Monorepo.\n"})
        self.commit_base(self.root)
        self.change_game()
        code, result, errors = self.diff()
        self.assertEqual(code, 1, errors)
        self.assertEqual(len(result["added"]), 1)
        self.assertEqual(len(result["removed"]), 1)

    def test_a_base_without_a_ledger_is_noted(self):
        self.commit_base(self.game)
        self.init()
        code, result, _ = self.diff()
        self.assertEqual(code, 0)
        self.assertEqual(result["notes"], [
            "HEAD: ledger mapping not applied, steelgum-game-ledger.json does not exist."])

    def test_an_unknown_ref_fails_with_the_git_error(self):
        self.init()
        self.commit_base(self.game)
        code, _, errors = self.audit("--diff", "no-such-ref")
        self.assertEqual(code, 1)
        self.assertIn("--diff could not run git archive", errors)
        self.assertIn("no-such-ref", errors)

    def test_diff_cannot_be_combined_with_a_ledger_write(self):
        self.init()
        code, _, errors = self.audit("--diff", "HEAD", "--update-baseline")
        self.assertEqual(code, 2)
        self.assertIn("not allowed with argument", errors)


if __name__ == "__main__":
    unittest.main()
