"""Tests for the owner concern registry loader, one malformed field per case."""

import copy
import json
from pathlib import Path
import tempfile
import unittest

import registry_data
from hygiene_source import ROOT


FIRST_UUID = "01938a5e-7c1d-7b40-9e2f-4a6c0d8b1e23"
SECOND_UUID = "01938a5e-7c1d-7b40-9e2f-4a6c0d8b1e24"
RETIRED_UUID = "01938a5e-7c1d-7b40-9e2f-4a6c0d8b1e25"


def concern(**changes):
    value = {
        "uuid": FIRST_UUID,
        "name": "file-writes",
        "group": "data",
        "concern": "Writing authored files",
        "owners": [{"files": [{"path": "src/file_edit.rs", "detail": "with publishing"}]}],
        "use": [{"kind": "symbol", "name": "file_edit::replace_unchanged"},
                {"kind": "text", "text": "Bevy games through `Placed`"}],
        "never": "Write an authored file with `fs::write`.",
        "tests": [],
    }
    value.update(changes)
    return value


def registry(*concerns, **changes):
    value = {"version": 1, "groups": [{"key": "data", "title": "Authored data"}],
             "concerns": list(concerns) or [concern()], "retired": []}
    value.update(changes)
    return value


def problems(data):
    with ExpectRegistryError() as caught:
        registry_data.parse(json.dumps(data))
    return caught.problems


class ExpectRegistryError:
    """Capture the RegistryError a parse must raise."""

    def __enter__(self):
        return self

    def __exit__(self, kind, error, trace):
        if not isinstance(error, registry_data.RegistryError):
            raise AssertionError(f"expected a RegistryError, got {error!r}")
        self.problems = error.problems
        return True


class ParseTest(unittest.TestCase):
    def test_a_valid_registry_parses(self):
        parsed = registry_data.parse(json.dumps(registry()))
        only = parsed.concerns[0]
        self.assertEqual(only.name, "file-writes")
        self.assertEqual(only.owner_paths(), ["src/file_edit.rs"])
        self.assertEqual(only.use[1].kind, "text")
        self.assertFalse(only.is_split)
        self.assertEqual(only.line, 1)

    def test_the_line_of_a_concern_is_its_uuid_line(self):
        text = json.dumps(registry(), indent=2)
        line = next(number for number, item in enumerate(text.splitlines(), start=1)
                    if FIRST_UUID in item)
        self.assertEqual(registry_data.parse(text).concerns[0].line, line)

    def test_unknown_and_missing_fields_fail(self):
        extra = concern(colour="red")
        self.assertIn("concerns[0]: has unknown fields colour.", problems(registry(extra)))
        missing = concern()
        del missing["never"]
        self.assertIn("concerns[0]: is missing never.", problems(registry(missing)))
        self.assertIn("registry: has unknown fields extra.", problems(registry(extra=1)))

    def test_unknown_fields_in_owners_and_uses_fail(self):
        owners = [{"files": [{"path": "a.rs", "role": "main"}]}]
        self.assertIn("concerns[0].owners[0].files[0]: has unknown fields role.",
                      problems(registry(concern(owners=owners))))
        uses = [{"kind": "text", "text": "prose", "detail": "more"}]
        self.assertIn("concerns[0].use[0]: has unknown fields detail.",
                      problems(registry(concern(use=uses))))

    def test_a_uuid_must_be_a_canonical_v7(self):
        for bad in ("01938a5e-7c1d-4b40-9e2f-4a6c0d8b1e23",   # version 4
                    "01938A5E-7C1D-7B40-9E2F-4A6C0D8B1E23",   # upper case
                    "01938a5e-7c1d-7b40-1e2f-4a6c0d8b1e23",   # wrong variant
                    "01938a5e7c1d7b409e2f4a6c0d8b1e23"):
            found = problems(registry(concern(uuid=bad)))
            self.assertTrue(any("is not a lowercase canonical UUIDv7" in item for item in found),
                            bad)

    def test_repeated_uuids_and_names_fail(self):
        twin = concern(name="other")
        self.assertIn(f"registry: UUID '{FIRST_UUID}' is used more than once.",
                      problems(registry(concern(), twin)))
        same_name = concern(uuid=SECOND_UUID)
        self.assertIn("registry: concern name 'file-writes' is used more than once.",
                      problems(registry(concern(), same_name)))
        retired = [{"uuid": FIRST_UUID, "name": "old", "on": "2026-12-01", "reason": "Gone."}]
        self.assertIn(f"registry: UUID '{FIRST_UUID}' is used more than once.",
                      problems(registry(retired=retired)))

    def test_names_and_groups_are_checked(self):
        self.assertTrue(any("must be lowercase words joined by hyphens" in item
                            for item in problems(registry(concern(name="File_Writes")))))
        self.assertIn("concern file-writes: names unknown group 'other'.",
                      problems(registry(concern(group="other"))))
        groups = [{"key": "data", "title": "Authored data"}, {"key": "empty", "title": "Empty"}]
        self.assertIn("group empty: has no concern with a single owner, so its table would be "
                      "empty.", problems(registry(groups=groups)))

    def test_table_text_stays_on_one_line_without_pipes(self):
        found = problems(registry(concern(never="Write | read")))
        self.assertTrue(any(item.startswith("concerns[0].never: must stay on one line")
                            for item in found))
        self.assertTrue(problems(registry(concern(concern=" padded"))))

    def test_paths_must_be_relative(self):
        for bad in ("/abs/file.rs", "src/../file.rs", "src/", "src\\file.rs"):
            owners = [{"files": [{"path": bad}]}]
            found = problems(registry(concern(owners=owners)))
            self.assertTrue(any("must be a relative path" in item for item in found), bad)

    def test_a_path_named_twice_fails(self):
        owners = [{"files": [{"path": "a.rs"}, {"path": "a.rs"}]}]
        self.assertIn("concerns[0].owners: names a.rs more than once.",
                      problems(registry(concern(owners=owners))))

    def test_split_fix_belongs_to_splits_only(self):
        two = [{"files": [{"path": "a.rs"}]}, {"files": [{"path": "b.rs"}]}]
        self.assertIn("concerns[1]: has more than one owner, so it needs split_fix: how the "
                      "split ends.", problems(registry(concern(), concern(
                          uuid=SECOND_UUID, name="split", owners=two))))
        self.assertIn("concerns[0].split_fix: is only for a concern with more than one owner.",
                      problems(registry(concern(split_fix="Merge them."))))
        split = concern(uuid=SECOND_UUID, name="split", owners=two, split_fix="Merge them.")
        parsed = registry_data.parse(json.dumps(registry(concern(), split)))
        self.assertTrue(parsed.concerns[1].is_split)

    def test_use_entries_are_checked_by_kind(self):
        cases = [
            ({"kind": "tool", "name": "x"}, "must be an object whose kind is one of"),
            ({"kind": "mcp-tool", "name": "play"}, "is not a valid mcp-tool"),
            ({"kind": "kind-id", "name": "game.scene"}, "is not a valid kind-id"),
            ({"kind": "symbol", "name": "not a symbol"}, "is not a valid symbol"),
            ({"kind": "command-line", "name": "--x", "defined_in": "a.rs"}, "is only for a symbol"),
        ]
        for entry, message in cases:
            found = problems(registry(concern(use=[entry])))
            self.assertTrue(any(message in item for item in found), entry)
        self.assertIn("concerns[0].use: must not be empty.", problems(registry(concern(use=[]))))

    def test_version_and_retired_entries_are_checked(self):
        self.assertIn("version: must be 1, found 2.", problems(registry(version=2)))
        retired = [{"uuid": RETIRED_UUID, "name": "old", "on": "1 Dec", "reason": "Gone."}]
        self.assertIn("retired[0].on: must be a date written YYYY-MM-DD.",
                      problems(registry(retired=retired)))

    def test_invalid_json_fails(self):
        with ExpectRegistryError() as caught:
            registry_data.parse("{")
        self.assertTrue(caught.problems[0].startswith("invalid JSON"))

    def test_every_problem_is_reported_at_once(self):
        data = registry(concern(name="Bad", never=""))
        self.assertGreaterEqual(len(problems(data)), 2)


class LoadTest(unittest.TestCase):
    def write(self, folder, data):
        path = Path(folder) / registry_data.REGISTRY_PATH
        path.parent.mkdir(parents=True)
        path.write_text(json.dumps(data), encoding="utf-8")

    def test_load_refuses_a_missing_path(self):
        data = registry(concern(tests=["src/tests.rs"]))
        data["concerns"][0]["use"][0]["defined_in"] = "src/other.rs"
        with tempfile.TemporaryDirectory() as folder:
            self.write(folder, data)
            (Path(folder) / "src").mkdir()
            (Path(folder) / "src/file_edit.rs").write_text("", encoding="utf-8")
            with ExpectRegistryError() as caught:
                registry_data.load(folder)
        self.assertEqual(caught.problems, [
            "concern file-writes: src/other.rs does not exist.",
            "concern file-writes: src/tests.rs does not exist.",
        ])

    def test_load_accepts_existing_paths_and_finds_a_concern(self):
        with tempfile.TemporaryDirectory() as folder:
            self.write(folder, registry())
            (Path(folder) / "src").mkdir()
            (Path(folder) / "src/file_edit.rs").write_text("", encoding="utf-8")
            loaded = registry_data.load(folder)
        self.assertEqual(loaded.concern(FIRST_UUID).name, "file-writes")
        with self.assertRaises(KeyError):
            loaded.concern(SECOND_UUID)

    def test_the_committed_registry_loads(self):
        loaded = registry_data.load(ROOT)
        self.assertGreater(len(loaded.concerns), 100)

    def test_parse_does_not_change_its_input(self):
        data = registry()
        before = copy.deepcopy(data)
        registry_data.parse(json.dumps(data))
        self.assertEqual(data, before)


if __name__ == "__main__":
    unittest.main()
