import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from preview_pages import pages, registry, update


class ToolbarPages(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.root = Path(folder.name)
        self.file = self.root / "preview-toolbar.json"
        self.groups = pages(registry())

    def test_native_registry(self):
        ids = registry()
        self.assertEqual(len(ids), 81)
        self.assertEqual(len(ids), len(set(ids)))
        self.assertEqual([len(g) for g in self.groups], [8] * 10 + [1])
        self.assertEqual(sum(self.groups, []), ids)
        self.assertNotIn("shell.options", ids)
        self.assertNotIn("store", ids)
        self.assertTrue({"battle", "shell.skills", "tibia.quest_tracker"} <= set(ids))

    def test_restore_exact_bytes_after_every_page(self):
        original = b'["vip"]\r\n'
        self.file.write_bytes(original)
        for group in self.groups:
            update(self.root, group)
            self.assertEqual(json.loads(self.file.read_bytes()), group)
        update(self.root)
        self.assertEqual(self.file.read_bytes(), original)
        self.assertEqual(list(self.root.iterdir()), [self.file])

    def test_restore_missing_file(self):
        update(self.root, self.groups[0])
        update(self.root)
        self.assertEqual(list(self.root.iterdir()), [])

    def test_external_change_is_not_overwritten(self):
        update(self.root, self.groups[0])
        self.file.write_bytes(b'["vip"]')
        for action in (None, self.groups[1]):
            with self.assertRaisesRegex(ValueError, "externally"):
                update(self.root, action)
        self.assertEqual(self.file.read_bytes(), b'["vip"]')

    def test_external_revert_to_a_previous_page_is_preserved(self):
        update(self.root, self.groups[0])
        previous = self.file.read_bytes()
        update(self.root, self.groups[1])
        self.file.write_bytes(previous)
        with self.assertRaisesRegex(ValueError, "externally"):
            update(self.root)
        self.assertEqual(self.file.read_bytes(), previous)

    def test_replace_failure_preserves_original(self):
        self.file.write_bytes(b'[]')
        replace = Path.replace
        def fail_target(source, dest):
            if dest == self.file:
                raise PermissionError
            return replace(source, dest)
        with patch.object(Path, "replace", fail_target):
            with self.assertRaises(PermissionError):
                update(self.root, self.groups[0])
        self.assertEqual(self.file.read_bytes(), b'[]')
        update(self.root)
        self.assertEqual(list(self.root.iterdir()), [self.file])


if __name__ == "__main__":
    unittest.main()
