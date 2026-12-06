"""Tests for the kind history layout rule."""

import json
import pathlib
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
