import importlib.util
import hashlib
from pathlib import Path
import subprocess
import tempfile
import unittest


SPEC = importlib.util.spec_from_file_location("refresh_pins", Path(__file__).with_name("refresh_ci_workflow_pins.py"))
pins = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(pins)


class RotationTests(unittest.TestCase):
    def test_generated_rotation_is_complete_idempotent_and_preserves_legacy(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            paths = set(pins.REFERENCES) | set(pins.SOURCES) | {pins.AUDIT, pins.CONTRACT_TEST, pins.PR_WORKFLOW, pins.RUST_WORKFLOW}
            for relative in paths:
                target = root / relative
                target.parent.mkdir(parents=True, exist_ok=True)
                target.write_bytes((pins.ROOT / relative).read_bytes())
            pr_harness = root / ".github/workflows/pr-postgres-harness.yml"
            legacy = [line for line in pr_harness.read_text().splitlines() if "readonly LEGACY_" in line]
            self.assertEqual({line.strip().split("=")[0] for line in legacy},
                             {"readonly LEGACY_HELPER_SHA", "readonly LEGACY_BUILD_SHA", "readonly LEGACY_PLANNER_SHA"})
            for relative in (*pins.SOURCES, pins.RUST_WORKFLOW):
                with (root / relative).open("a") as stream:
                    stream.write("\n# Changed source for a new reviewed candidate.\n")
            pr_gate = root / pins.PR_WORKFLOW
            pr_text = pr_gate.read_text()
            for job in pins.PR_JOB_PINS:
                pr_text = pr_text.replace(f"  {job}:\n", f"  {job}:\n    # Changed job\n", 1)
            pr_gate.write_text(pr_text)
            changes = pins.proposal(root)
            self.assertIn(pins.CORE, changes)
            self.assertIn(pins.AUDIT, changes)
            for relative, content in changes.items():
                (root / relative).write_text(content)
            self.assertEqual(pins.proposal(root), {})
            self.assertEqual([line for line in pr_harness.read_text().splitlines() if "readonly LEGACY_" in line], legacy)
            gate = (root / ".github/workflows/merge-group-gate.yml").read_bytes()
            actual_git = subprocess.check_output(["git", "hash-object", "--stdin"], input=gate).decode().strip()
            self.assertIn(f'EXPECTED_MERGE_GROUP_GATE_BLOB: "{actual_git}"', (root / pins.AUDIT).read_text())
            self.assertIn(f'EXPECTED_MERGE_GROUP_GATE_BLOB = "{actual_git}"', (root / pins.CORE).read_text())
            rust_digest = hashlib.sha256((root / pins.RUST_WORKFLOW).read_bytes()).hexdigest()
            self.assertIn(f'EXPECTED_POST_MERGE_RUST_SHA256 = "{rust_digest}"', (root / pins.CORE).read_text())
            for job, name in pins.PR_JOB_PINS.items():
                block = pins.indented_yaml_mapping_block(pr_text, job, 2)
                self.assertIn("    # Changed job\n", block)
                digest = hashlib.sha256(block.encode()).hexdigest()
                self.assertIn(f'{name} = "{digest}"', (root / pins.CORE).read_text())

    def test_ambiguous_or_missing_authority_pin_fails(self):
        for text in ('EXPECTED_MERGE_GATE_BLOB = "bad"\n', 'nothing\n',
                     ('EXPECTED_MERGE_GATE_BLOB = "' + "a" * 40 + '"\n') * 2):
            with self.subTest(text=text), self.assertRaises(ValueError):
                pins.replace_constant(text, "EXPECTED_MERGE_GATE_BLOB", "b" * 40)

    def test_invalid_digest_or_ambiguous_sha256_pin_fails(self):
        pin = 'EXPECTED_POST_MERGE_RUST_SHA256 = "' + "a" * 64 + '"\n'
        for digest in ("b" * 39, "g" * 64, "B" * 64, ""):
            with self.subTest(digest=digest), self.assertRaises(ValueError):
                pins.replace_constant(pin, "EXPECTED_POST_MERGE_RUST_SHA256", digest)
        for source in ("nothing\n", pin + pin):
            with self.subTest(source=source), self.assertRaises(ValueError):
                pins.replace_constant(source, "EXPECTED_POST_MERGE_RUST_SHA256", "b" * 64)


if __name__ == "__main__":
    unittest.main()
