"""Tests for the kind history layout rule."""

import json
import os
import pathlib
import subprocess
import tempfile
import unittest

import hygiene_schemas as schemas


def messages(kinds, exchange=frozenset()):
    return [(item.path, item.message) for item in schemas.kind_history(kinds, exchange)]


COMPLETE = [
    "example.json",
    "v1-to-v2.after.json",
    "v1-to-v2.before.json",
    "v1.json",
    "v2.json",
]


class KindHistoryTest(unittest.TestCase):
    def test_complete_history_passes(self):
        self.assertEqual(messages({"steelgum.panel": COMPLETE}), [])
        self.assertEqual(messages({"steelgum.panel": ["example.json", "v1.json"]}), [])

    def test_missing_snapshot_fixture_and_example(self):
        names = ["v2.json", "v1-to-v2.before.json"]
        found = [message for _, message in messages({"steelgum.panel": names})]
        self.assertEqual(found, [
            "has no snapshot v1.json below v2.json",
            "has no v1-to-v2.after.json",
            "has no example.json",
        ])

    def test_stray_files_and_names(self):
        found = messages({
            "Panel": ["example.json", "v1.json", "notes.txt", "v1-to-v3.before.json"],
            "readme.md": None,
        })
        self.assertIn(("schemas/Panel", "a kind folder is named by its kind ID, steelgum.NAME"), found)
        self.assertIn(("schemas/Panel/notes.txt",
                       "not a snapshot, a step fixture or example.json"), found)
        self.assertIn(("schemas/Panel/v1-to-v3.before.json",
                       "not a snapshot, a step fixture or example.json"), found)
        self.assertIn(("schemas/readme.md", "schemas/ holds only kind folders"), found)

    def test_fixtures_beyond_the_current_version(self):
        names = ["example.json", "v1.json", "v1-to-v2.before.json", "v1-to-v2.after.json"]
        found = [message for _, message in messages({"steelgum.panel": names})]
        self.assertEqual(found, [
            "has v1-to-v2.after.json beyond v1.json",
            "has v1-to-v2.before.json beyond v1.json",
        ])

    def test_an_exchange_kind_keeps_one_snapshot_and_no_fixtures(self):
        exchange = {"steelgum.packet"}
        current = {"steelgum.packet": ["example.json", "v3.json"]}
        self.assertEqual(messages(current, exchange), [])
        stray = {"steelgum.packet": ["v1.json", "v2.json", "v1-to-v2.before.json"]}
        found = [message for _, message in messages(stray, exchange)]
        self.assertEqual(found, [
            "an exchange kind has no migrations, so no step fixtures",
            "an exchange kind keeps only the snapshot of its current version",
            "has no example.json",
        ])

    def test_exchange_kinds_are_found_by_the_snapshot_comment(self):
        with tempfile.TemporaryDirectory() as folder:
            root = pathlib.Path(folder)
            for kind, schema in [
                ("steelgum.packet", {"$comment": schemas.EXCHANGE_MARK + " only now"}),
                ("steelgum.scene", {"type": "object"}),
            ]:
                (root / "schemas" / kind).mkdir(parents=True)
                (root / "schemas" / kind / "v1.json").write_text(json.dumps(schema))
            self.assertEqual(schemas.exchange_kinds(root), {"steelgum.packet"})


if __name__ == "__main__":
    unittest.main()


PANEL = "schemas/steelgum.panel"
# Git for the test repositories, free of the person's own configuration.
GIT_ENVIRONMENT = {
    **os.environ,
    "GIT_CONFIG_GLOBAL": os.devnull,
    "GIT_CONFIG_NOSYSTEM": "1",
    "GIT_AUTHOR_NAME": "Test",
    "GIT_AUTHOR_EMAIL": "test@example.invalid",
    "GIT_COMMITTER_NAME": "Test",
    "GIT_COMMITTER_EMAIL": "test@example.invalid",
}


class FrozenVersionTest(unittest.TestCase):
    """A repository whose dev holds steelgum.panel versions 1 and 2."""

    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = pathlib.Path(folder.name)
        self.git("init", "--quiet", "--initial-branch", "dev")
        for name in COMPLETE:
            self.write(f"{PANEL}/{name}", {"name": name})
        self.commit("panel versions 1 and 2")
        self.git("checkout", "--quiet", "-b", "feature")

    def git(self, *arguments):
        return subprocess.run(["git", *arguments], cwd=self.root, env=GIT_ENVIRONMENT,
                              check=True, capture_output=True, text=True).stdout

    def write(self, path, value):
        target = self.root / path
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_text(json.dumps(value) + "\n")

    def commit(self, message):
        self.git("add", "--all")
        self.git("commit", "--quiet", "-m", message)

    def found(self, exchange=frozenset()):
        return [str(item) for item in schemas.frozen_versions(self.root, exchange=exchange)]

    def changed(self, name, version, fix="with a migration step"):
        return (f"frozen-version: {PANEL}/{name}: changed, but version {version} is already "
                f"on dev and frozen. Add version 3 {fix} instead.")

    def test_unchanged_frozen_files_pass(self):
        self.assertEqual(self.found(), [])

    def test_a_changed_frozen_snapshot_fails_committed_or_not(self):
        self.write(f"{PANEL}/v1.json", {"name": "edited"})
        self.assertEqual(self.found(), [self.changed("v1.json", 1)])
        self.commit("edit version 1")
        self.assertEqual(self.found(), [self.changed("v1.json", 1)])

    def test_every_offending_file_is_named(self):
        self.write(f"{PANEL}/v1.json", {"name": "edited"})
        self.write(f"{PANEL}/v2.json", {"name": "edited"})
        self.assertEqual(self.found(), [self.changed("v1.json", 1), self.changed("v2.json", 2)])

    def test_a_deleted_frozen_snapshot_fails(self):
        (self.root / PANEL / "v2.json").unlink()
        [message] = self.found()
        self.assertTrue(message.startswith(
            f"frozen-version: {PANEL}/v2.json: was deleted, but version 2 is already on dev "
            "and frozen. Restore it: git checkout "), message)

    def test_a_new_version_is_free_until_it_reaches_dev(self):
        for name in ["v3.json", "v2-to-v3.before.json", "v2-to-v3.after.json"]:
            self.write(f"{PANEL}/{name}", {"name": name})
        self.commit("add version 3")
        self.write(f"{PANEL}/v3.json", {"name": "changed in place"})
        self.write(f"{PANEL}/v2-to-v3.after.json", {"name": "changed in place"})
        self.assertEqual(self.found(), [])

    def test_the_example_may_change(self):
        self.write(f"{PANEL}/example.json", {"name": "a newer example"})
        self.assertEqual(self.found(), [])

    def test_a_checkout_line_ending_conversion_is_not_a_change(self):
        (self.root / ".gitattributes").write_text("* text=auto eol=lf\n")
        snapshot = self.root / PANEL / "v1.json"
        snapshot.write_bytes(snapshot.read_bytes().replace(b"\n", b"\r\n"))
        self.assertEqual(self.found(), [])

    def test_a_changed_frozen_fixture_fails(self):
        self.write(f"{PANEL}/v1-to-v2.after.json", {"name": "edited"})
        self.assertEqual(self.found(), [self.changed("v1-to-v2.after.json", 2)])

    def test_a_commit_on_dev_compares_with_itself(self):
        self.git("checkout", "--quiet", "dev")
        self.write(f"{PANEL}/v1.json", {"name": "edited"})
        self.commit("edit version 1 on dev")
        self.assertEqual(self.found(), [])

    def test_origin_dev_is_the_base_without_a_local_dev(self):
        self.git("update-ref", "refs/remotes/origin/dev", "dev")
        self.git("branch", "--quiet", "-D", "dev")
        self.write(f"{PANEL}/v1.json", {"name": "edited"})
        self.assertEqual(self.found(), [self.changed("v1.json", 1)])

    def test_no_base_branch_fails_and_says_why(self):
        self.git("branch", "--quiet", "-D", "dev")
        self.assertEqual(self.found(), [
            "frozen-version: schemas: neither the branch dev nor origin/dev exists, so the "
            "frozen versions cannot be checked. Fetch it: git fetch origin dev:dev"])

    def test_a_replaced_exchange_snapshot_may_go_but_not_change(self):
        exchange = {"steelgum.panel"}
        self.write(f"{PANEL}/v2.json", {"name": "edited"})
        self.assertEqual(self.found(exchange), [
            self.changed("v2.json", 2, "and delete this snapshot")])
        (self.root / PANEL / "v2.json").unlink()
        self.assertEqual(len(self.found(exchange)), 1)
        self.write(f"{PANEL}/v3.json", {"name": "v3.json"})
        self.assertEqual(self.found(exchange), [])
