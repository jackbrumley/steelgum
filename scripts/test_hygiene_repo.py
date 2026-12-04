"""Tests for the repository-wide and comment hygiene rules."""

import unittest

import hygiene_comments as comments
import hygiene_repo as repo


def rules_of(findings):
    return [(item.rule, item.line) for item in findings]


class FileSizeTest(unittest.TestCase):
    def test_limits(self):
        self.assertEqual(rules_of(repo.file_size("a.rs", "x\n" * 600)), [])
        self.assertEqual(rules_of(repo.file_size("a.rs", "x\n" * 601)), [(repo.FILE_SIZE_SOFT, 0)])
        self.assertEqual(rules_of(repo.file_size("a.rs", "x\n" * 999)), [(repo.FILE_SIZE_SOFT, 0)])
        self.assertEqual(rules_of(repo.file_size("a.rs", "x\n" * 1000)), [(repo.FILE_SIZE, 0)])


def package(name, dependencies=(), manifest="/w/crates/x/Cargo.toml"):
    return {"name": name, "manifest_path": manifest, "dependencies": list(dependencies)}


class HeadlessBoundaryTest(unittest.TestCase):
    engine = package("steelgum", manifest="/w/crates/steelgum/Cargo.toml")
    link = {"name": "steelgum", "kind": None, "path": "/w/crates/steelgum"}

    def test_clean_workspace(self):
        metadata = {"packages": [self.engine, package("door-game", [self.link])]}
        self.assertEqual(list(repo.headless_boundary(metadata)), [])

    def test_missing_link_and_bevy(self):
        bevy = {"name": "bevy_ecs", "kind": None}
        metadata = {"packages": [self.engine, package("door-game", [bevy])]}
        messages = [item.message for item in repo.headless_boundary(metadata)]
        self.assertEqual(len(messages), 2)
        self.assertIn("consume", messages[0])
        self.assertIn("bevy_ecs", messages[1])
        metadata = {"packages": [self.engine, package("door-game", [self.link, bevy])]}
        self.assertIn("bevy_ecs", next(repo.headless_boundary(metadata)).message)

    def test_listed_algorithm_crates_pass(self):
        tangents = {"name": "bevy_mikktspace", "kind": None}
        metadata = {"packages": [self.engine, package("door-game", [self.link]),
                                 package("steelgum-model", [tangents])]}
        self.assertEqual(list(repo.headless_boundary(metadata)), [])


class EditorUiTest(unittest.TestCase):
    def test_selects_editor_sources(self):
        paths = ["apps/steelgum-gpui/src/editor/a.rs", "apps/steelgum-gpui/src/viewport.rs",
                 "apps/steelgum-gpui/src/main.rs", "crates/steelgum/src/editor/a.rs"]
        self.assertEqual(list(repo.editor_paths(paths)), paths[:2])

    def test_colour_and_icon_rules(self):
        text = "let a = rgb(0xffffff);\nlet b = svg().path(x);\n"
        self.assertEqual(rules_of(repo.editor_ui("apps/steelgum-gpui/src/editor/a.rs", text)),
                         [(repo.EDITOR_COLOUR, 1), (repo.EDITOR_ICON, 2)])
        self.assertEqual(rules_of(repo.editor_ui("apps/steelgum-gpui/src/ui/icon.rs", text)),
                         [(repo.EDITOR_COLOUR, 1)])
        self.assertEqual(rules_of(repo.editor_ui("apps/steelgum-gpui/src/ui/tokens.rs", text)), [])


class CommentRulesTest(unittest.TestCase):
    def test_task_markers_in_comments_only(self):
        found = comments.comments_for("a.py", 'x = "TODO"  # FIXME later\n# todo is fine\n')
        self.assertEqual(rules_of(comments.task_markers("a.py", found)),
                         [(comments.TODO_COMMENT, 1)])
        rust = {4: " HACK around it"}
        self.assertEqual(rules_of(comments.task_markers("a.rs", comments.comments_for("a.rs", "", rust))),
                         [(comments.TODO_COMMENT, 4)])

    def test_script_suppressions(self):
        python = "import a  # noqa: E402\nb = 1  # type: ignore\nc = '# noqa'\n"
        found = comments.comments_for("a.py", python)
        self.assertEqual(rules_of(comments.script_bypasses("a.py", found)),
                         [(comments.LINT_BYPASS, 1), (comments.LINT_BYPASS, 2)])
        script = "// eslint-disable-next-line\nconst a = '// @ts-ignore';\n"
        found = comments.comments_for("a.mjs", script)
        self.assertEqual(rules_of(comments.script_bypasses("a.mjs", found)),
                         [(comments.LINT_BYPASS, 1)])
        self.assertEqual(list(comments.script_bypasses("a.sh", [(1, "# noqa")])), [])


if __name__ == "__main__":
    unittest.main()
