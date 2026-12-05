"""Tests for the dependency refresh summary."""

import textwrap
import unittest

import dependency_refresh as refresh
from dependency_refresh import Change, HeldBack


def lock(*packages):
    """Cargo.lock text for (name, version) pairs."""
    entries = [f'[[package]]\nname = "{name}"\nversion = "{version}"\n'
               for name, version in packages]
    return "version = 4\n\n" + "\n".join(entries)


def versions(*packages):
    return refresh.lock_versions(lock(*packages), "Cargo.lock")


class LockDiffTest(unittest.TestCase):
    def test_updates_additions_and_removals(self):
        old = versions(("anyhow", "1.0.86"), ("gone", "0.1.0"), ("same", "2.0.0"))
        new = versions(("anyhow", "1.0.89"), ("fresh", "0.3.1"), ("same", "2.0.0"))
        self.assertEqual(refresh.diff_locks(old, new), [
            Change("anyhow", "1.0.86", "1.0.89"),
            Change("fresh", None, "0.3.1"),
            Change("gone", "0.1.0", None),
        ])

    def test_pairs_versions_of_one_crate_by_compatibility_range(self):
        old = versions(("hashbrown", "0.14.5"), ("hashbrown", "0.15.2"))
        new = versions(("hashbrown", "0.14.6"), ("hashbrown", "0.15.4"))
        self.assertEqual(refresh.diff_locks(old, new), [
            Change("hashbrown", "0.14.5", "0.14.6"),
            Change("hashbrown", "0.15.2", "0.15.4"),
        ])

    def test_unmatched_versions_pair_in_version_order(self):
        old = versions(("num-conv", "0.1.0"), ("syn", "1.0.109"), ("syn", "2.0.80"))
        new = versions(("num-conv", "0.2.2"), ("syn", "2.0.90"))
        self.assertEqual(refresh.diff_locks(old, new), [
            Change("num-conv", "0.1.0", "0.2.2"),
            Change("syn", "1.0.109", None),
            Change("syn", "2.0.80", "2.0.90"),
        ])

    def test_pre_release_sorts_before_its_release(self):
        self.assertLess(refresh.version_key("1.0.0-rc.1"), refresh.version_key("1.0.0"))
        self.assertEqual(refresh.compatible("0.0.3"), (0, 0, 3))
        self.assertEqual(refresh.compatible("0.4.1"), (0, 4))
        self.assertEqual(refresh.compatible("3.1.0+build"), (3,))

    def test_invalid_lockfile_names_the_file(self):
        with self.assertRaisesRegex(refresh.RefreshError, "apps/x/Cargo.lock"):
            refresh.lock_versions("[[package]\n", "apps/x/Cargo.lock")
        with self.assertRaisesRegex(refresh.RefreshError, "without a name or version"):
            refresh.lock_versions('[[package]]\nname = "a"\n', "Cargo.lock")


class CargoOutputTest(unittest.TestCase):
    def test_reads_changes_and_held_back_crates(self):
        output = textwrap.dedent("""\
                Updating crates.io index
                 Locking 3 packages to highest Rust 1.99.1 compatible versions
                Updating allocator-api2 v0.2.21 -> v0.2.22
                Updating rand v0.8.5 -> v0.8.6 (available: v0.9.2)
               Unchanged base64 v0.22.1 (available: v0.23.1)
                  Adding fresh v1.2.0
                Removing gone v0.1.0
             Downgrading pinned v1.4.0 -> v1.3.9
            warning: not updating lockfile due to dry run
            """)
        changes, held = refresh.parse_cargo_output(output)
        self.assertEqual(changes, [
            Change("allocator-api2", "0.2.21", "0.2.22"),
            Change("fresh", None, "1.2.0"),
            Change("gone", "0.1.0", None),
            Change("pinned", "1.4.0", "1.3.9"),
            Change("rand", "0.8.5", "0.8.6"),
        ])
        self.assertEqual(held, [
            HeldBack("base64", "0.22.1", "0.23.1"),
            HeldBack("rand", "0.8.6", "0.9.2"),
        ])


class SummaryTest(unittest.TestCase):
    def test_table_merges_workspaces_and_marks_reasons(self):
        changes = refresh.merge([
            ("", [Change("bytes", "1.12.1", "1.12.2")]),
            ("apps/steelgum-gpui", [Change("bytes", "1.12.1", "1.12.2"),
                                    Change("fresh", None, "0.3.1")]),
        ])
        held = refresh.merge([
            ("", [HeldBack("glam", "0.33.12", "0.34.3"),
                  HeldBack("generic-array", "0.14.7", "0.14.9")]),
        ])
        text = refresh.summary(changes, held, "1.99.1")
        self.assertIn("### Changed crates (2)", text)
        self.assertIn("| `bytes` | 1.12.1 | 1.12.2 | root, apps/steelgum-gpui |", text)
        self.assertIn("| `fresh` | (added) | 0.3.1 | apps/steelgum-gpui |", text)
        self.assertIn("### Needs a manual upgrade (2)", text)
        self.assertIn("| `glam` | 0.33.12 | 0.34.3 | semver-incompatible | root |", text)
        self.assertIn(
            "| `generic-array` | 0.14.7 | 0.14.9 | pinned or needs a newer Rust | root |", text)

    def test_empty_summary(self):
        text = refresh.summary([], [], "1.99.1")
        self.assertIn("No lockfile changes.", text)
        self.assertIn("### Needs a manual upgrade (0)\n", text)

    def test_truncate_keeps_whole_lines_under_the_limit(self):
        text = "".join(f"| row {index} |\n" for index in range(100))
        cut = refresh.truncate(text, limit=400)
        self.assertLessEqual(len(cut), 400)
        self.assertIn("Summary truncated", cut)
        self.assertTrue(cut.split("\n\n_Summary")[0].endswith("|"))
        self.assertEqual(refresh.truncate(text), text)


if __name__ == "__main__":
    unittest.main()
