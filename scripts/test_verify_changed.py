"""Tests for the package selection behind `verify.py --changed`."""

from pathlib import Path
import tempfile
import unittest

import verify_changed
from verify_changed import ALL, Package


def package(name, directory, *dependencies):
    return Package(name, directory, frozenset(dependencies))


PACKAGES = {
    "crates/steelgum-user-folders": package("steelgum-user-folders", "crates/steelgum-user-folders"),
    "crates/steelgum": package("steelgum", "crates/steelgum", "crates/steelgum-user-folders"),
    "crates/steelgum-model": package("steelgum-model", "crates/steelgum-model", "crates/steelgum"),
    "examples/door-game": package("door-game", "examples/door-game", "crates/steelgum"),
    "tools/steelgum-dev": package("steelgum-dev", "tools/steelgum-dev", "crates/steelgum"),
    "crates/steelgum-bevy": package("steelgum-bevy", "crates/steelgum-bevy", "crates/steelgum"),
    "apps/steelgum-gpui": package(
        "steelgum-gpui", "apps/steelgum-gpui", "crates/steelgum-model", "crates/steelgum-bevy"),
    "apps/door-game-bevy": package(
        "door-game-bevy", "apps/door-game-bevy", "examples/door-game", "crates/steelgum-bevy"),
}
WORKSPACES = {
    "": ["crates/steelgum-user-folders", "crates/steelgum", "crates/steelgum-model",
         "examples/door-game", "tools/steelgum-dev"],
    "apps/door-game-bevy": ["apps/door-game-bevy"],
    "apps/steelgum-gpui": ["apps/steelgum-gpui"],
    "crates/steelgum-bevy": ["crates/steelgum-bevy"],
}


def plan(*paths):
    return verify_changed.plan(list(paths), PACKAGES, WORKSPACES)


class PlanTests(unittest.TestCase):
    def test_documentation_and_scripts_need_no_cargo_checks(self):
        result = plan("docs/architecture.md", "README.md", "scripts/hygiene.py")
        self.assertEqual(result.workspaces, {})
        self.assertFalse(result.dependency_checks or result.desktop_build or result.demo)

    def test_leaf_tool_checks_only_itself(self):
        result = plan("tools/steelgum-dev/src/main.rs")
        self.assertEqual(result.workspaces, {"": ["steelgum-dev"]})
        self.assertFalse(result.demo)

    def test_core_change_reaches_dependents_in_every_workspace(self):
        result = plan("crates/steelgum/src/lib.rs")
        self.assertEqual(result.workspaces, {
            "": ["door-game", "steelgum", "steelgum-dev", "steelgum-model"],
            "apps/door-game-bevy": ["door-game-bevy"],
            "apps/steelgum-gpui": ["steelgum-gpui"],
            "crates/steelgum-bevy": ["steelgum-bevy"],
        })
        self.assertTrue(result.demo)
        self.assertFalse(result.desktop_build)

    def test_desktop_build_only_for_desktop_files(self):
        result = plan("apps/steelgum-gpui/src/main.rs")
        self.assertEqual(result.workspaces, {"apps/steelgum-gpui": ["steelgum-gpui"]})
        self.assertTrue(result.desktop_build)

    def test_nested_lock_file_checks_its_workspace_and_dependencies(self):
        result = plan("apps/door-game-bevy/Cargo.lock")
        self.assertEqual(result.workspaces, {"apps/door-game-bevy": ALL})
        self.assertTrue(result.dependency_checks)

    def test_root_lock_file_checks_only_the_root_workspace(self):
        self.assertEqual(plan("Cargo.lock").workspaces, {"": ALL})

    def test_root_configuration_checks_every_workspace(self):
        for path in ("clippy.toml", "Cargo.toml", ".cargo/config.toml", "rust-toolchain.toml"):
            with self.subTest(path=path):
                self.assertEqual(set(plan(path).workspaces.values()), {ALL})

    def test_data_outside_packages_checks_the_root_workspace(self):
        result = plan("schemas/scene/v1.json")
        self.assertEqual(result.workspaces, {"": ALL})
        self.assertTrue(result.demo)

    def test_package_manifest_change_runs_dependency_checks(self):
        result = plan("crates/steelgum-model/Cargo.toml")
        self.assertTrue(result.dependency_checks)
        self.assertEqual(result.workspaces["apps/steelgum-gpui"], ["steelgum-gpui"])


class ManifestTests(unittest.TestCase):
    def test_reads_members_and_path_dependencies(self):
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            (root / "Cargo.toml").write_text('[workspace]\nmembers = ["crates/a", "crates/b"]\n')
            for name, extra in (("a", ""), ("b", '[target.\'cfg(windows)\'.dev-dependencies]\n'
                                              'a = { path = "../a" }\nserde = "1"\n')):
                (root / "crates" / name).mkdir(parents=True)
                (root / "crates" / name / "Cargo.toml").write_text(
                    f'[package]\nname = "{name}"\n{extra}')
            packages = verify_changed.read_packages(root, [""])
        self.assertEqual(packages["crates/b"].path_dependencies, frozenset({"crates/a"}))
        self.assertEqual(packages["crates/a"].path_dependencies, frozenset())


if __name__ == "__main__":
    unittest.main()
