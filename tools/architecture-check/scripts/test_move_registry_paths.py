import hashlib
import json
import tempfile
import unittest
from pathlib import Path

import move_registry_paths as tool

OLD = "crates/gameplay/dispatch/src/gameplay_transport/market.rs"
NEW = "crates/gameplay/dispatch-market/src/gameplay_transport/market.rs"
CODE = """//! Market.
impl Market {
    pub(super) fn execute(&self) {
        let brace = "}";
        self.run();
        self.run();
    }

    fn quiet(&self) {
        self.run();
        eprintln!("late");
    }
}

impl fmt::Display for First {
    fn fmt(&self) { write(1) }
}
impl fmt::Display for Second {
    fn fmt(&self) { write(1) }
}
"""


class Tree:
    """A checkout whose base texts are a dictionary."""

    def __init__(self, case, files):
        directory = tempfile.TemporaryDirectory()
        case.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.base = dict(files)
        for name, text in files.items():
            self.put(name, text)

    def put(self, name, text):
        (self.root / name).parent.mkdir(parents=True, exist_ok=True)
        (self.root / name).write_text(text, encoding="utf-8")

    def move(self, old, new, text):
        (self.root / old).unlink()
        self.put(new, text)

    def text(self, name):
        return (self.root / name).read_text(encoding="utf-8")

    def follow(self, *pairs, write=True):
        return tool.follow(self.root, self.base.get, pairs, write)

    def moves(self, *pairs):
        return tool.Moves(self.root, self.base.get, pairs)


class LineTest(unittest.TestCase):
    def tree(self, new, code=CODE):
        tree = Tree(self, {OLD: code})
        tree.move(OLD, NEW, new)
        return tree.moves((OLD, NEW))

    def test_the_same_code_is_followed_through_a_shift_and_a_wider_visibility(self):
        moves = self.tree("// one\n// two\n" + CODE.replace("pub(super) fn", "pub fn"))
        self.assertEqual(moves.line(OLD, 3), (NEW, 5))
        self.assertEqual(moves.line(OLD, 5), (NEW, 7))
        self.assertEqual(moves.line(OLD, 6), (NEW, 8))
        self.assertEqual(moves.line(OLD, 10), (NEW, 12))

    def test_equal_functions_keep_their_order(self):
        moves = self.tree("\n" + CODE)
        self.assertEqual(moves.line(OLD, 16), (NEW, 17))
        self.assertEqual(moves.line(OLD, 19), (NEW, 20))

    def test_changed_gone_and_doubtful_code_is_refused(self):
        changed = self.tree(CODE.replace('"late"', '"later"'))
        with self.assertRaisesRegex(tool.Refused, "changed or is gone"):
            changed.line(OLD, 11)
        one_less = self.tree(CODE.replace("        self.run();\n        self.run();\n",
                                          "        self.run();\n"))
        with self.assertRaisesRegex(tool.Refused, "changed or is gone"):
            one_less.line(OLD, 5)
        renamed = self.tree(CODE.replace("fn quiet", "fn silent"))
        with self.assertRaisesRegex(tool.Refused, "changed or is gone"):
            renamed.line(OLD, 11)
        other_function = self.tree(CODE.replace('        eprintln!("late");\n', "").replace(
            'let brace = "}";', 'eprintln!("late");'))
        with self.assertRaisesRegex(tool.Refused, "changed or is gone"):
            other_function.line(OLD, 11)

    def test_only_the_visibility_of_code_is_left_out(self):
        self.assertEqual(tool.plain("  pub(super) fn a(b: &str) {"), "fn a(b: &str) {")
        self.assertEqual(tool.plain('    pub const A: &str = "pub b";'), 'const A: &str = "pub b";')
        self.assertNotEqual(tool.plain('event("pub foo");'), tool.plain('event("foo");'))

    def test_a_split_finds_the_part_and_a_copy_is_refused(self):
        tree = Tree(self, {OLD: CODE})
        head, tail = CODE.split("impl fmt::Display for First", 1)
        tree.put(OLD, head)
        tree.put(NEW, "impl fmt::Display for First" + tail)
        moves = tree.moves((OLD, OLD), (OLD, NEW))
        self.assertEqual(moves.line(OLD, 11), (OLD, 11))
        self.assertEqual(moves.line(OLD, 19), (NEW, 5))
        tree.put(NEW, CODE)
        with self.assertRaisesRegex(tool.Refused, "2 places"):
            tree.moves((OLD, OLD), (OLD, NEW)).line(OLD, 11)


class RegistryTest(unittest.TestCase):
    def test_a_baseline_entry_goes_to_its_new_owner(self):
        name = tool.BASELINES[0]
        other = "crates/gameplay/dispatch/src/old.rs:9"
        tree = Tree(self, {OLD: CODE, name: json.dumps(
            {"crates/gameplay/dispatch": [f"{OLD}:11", other]})})
        tree.move(OLD, NEW, "\n" + CODE)
        errors, followed, changed, _ = tree.follow((OLD, NEW))
        self.assertEqual((errors, len(followed), changed), ([], 1, [name]))
        self.assertEqual(json.loads(tree.text(name)), {
            "crates/gameplay/dispatch": [other],
            "crates/gameplay/dispatch-market": [f"{NEW}:12"],
        })

    def test_a_drifted_baseline_entry_stays_until_its_file_moves(self):
        name = tool.BASELINES[0]
        text = json.dumps({"crates/gameplay/dispatch": [f"{OLD}:4"]}, indent=2) + "\n"
        tree = Tree(self, {OLD: CODE, name: text})
        tree.put(OLD, "\n" + CODE)
        self.assertEqual(tree.follow()[:3], ([], [], []))
        tree.move(OLD, NEW, CODE)
        self.assertIn("names other code", tree.follow((OLD, NEW))[0][0])
        self.assertEqual(tree.text(name), text)

    def parity(self, digest=None):
        row = f"known-1 lane-a {OLD}:10 run"
        history = f"formulas\told lane-b {OLD}:3 gone"
        inventory = f"{history}\nformulas\t{row}\n"
        digest = digest or hashlib.sha256(inventory.encode()).hexdigest()
        tree = Tree(self, {
            OLD: CODE,
            f"{tool.PARITY}/formulas.allowlist": f"# id lane | x\n{row} | why it stays\n",
            tool.INVENTORY: inventory,
            tool.INVENTORY_DIGEST: f'const APPROVED: &str = "{digest}";\n',
        })
        tree.move(OLD, NEW, "\n" + CODE)
        return tree, history

    def test_the_parity_inventory_and_its_digest_move_with_the_active_entry(self):
        tree, history = self.parity()
        self.assertEqual(tree.follow((OLD, NEW))[0], [])
        inventory = tree.text(tool.INVENTORY)
        self.assertEqual(inventory, f"{history}\nformulas\tknown-1 lane-a {NEW}:11 run\n")
        self.assertIn(hashlib.sha256(inventory.encode()).hexdigest(),
                      tree.text(tool.INVENTORY_DIGEST))
        self.assertIn(f"known-1 lane-a {NEW}:11 run | why it stays\n",
                      tree.text(f"{tool.PARITY}/formulas.allowlist"))

    def test_an_inventory_that_was_not_approved_is_never_approved_here(self):
        tree, _ = self.parity(digest="0" * 64)
        self.assertIn("does not approve", tree.follow((OLD, NEW))[0][0])
        self.assertIn("0" * 64, tree.text(tool.INVENTORY_DIGEST))

    def test_liveness_rows_and_the_worker_inventory_follow_together(self):
        tsv = tool.LIVENESS_TSV[1]
        tree = Tree(self, {
            OLD: CODE,
            tsv: f"worker\t{OLD}:9\twhy\n",
            tool.LIVENESS_INVENTORY: f'Worker {{\n    owner: "quiet",\n    source: "{OLD}",\n    line: 9,\n}}\n',
        })
        tree.move(OLD, NEW, "\n" + CODE)
        self.assertEqual(tree.follow((OLD, NEW))[0], [])
        self.assertEqual(tree.text(tsv), f"worker\t{NEW}:10\twhy\n")
        self.assertIn(f'source: "{NEW}",\n    line: 10,', tree.text(tool.LIVENESS_INVENTORY))

    def test_a_worker_whose_line_is_not_its_function_is_refused(self):
        text = f'owner: "quiet",\n    source: "{OLD}",\n    line: 10,\n'
        tree = Tree(self, {OLD: CODE, tool.LIVENESS_INVENTORY: text})
        self.assertEqual(tree.follow()[0], [])
        tree.move(OLD, NEW, CODE)
        self.assertIn("names other code already in the base", tree.follow((OLD, NEW))[0][0])

    def test_a_sealed_impl_follows_its_impl(self):
        rows = f"{OLD} | fmt::Display | First\n{OLD} | fmt::Display | Second\n"
        tree = Tree(self, {OLD: CODE, tool.SEALED: rows})
        head, tail = CODE.split("impl fmt::Display for Second", 1)
        tree.put(OLD, head)
        tree.put(NEW, "impl fmt::Display for Second" + tail)
        self.assertEqual(tree.follow((OLD, OLD), (OLD, NEW))[0], [])
        self.assertEqual(tree.text(tool.SEALED),
                         f"{OLD} | fmt::Display | First\n{NEW} | fmt::Display | Second\n")
        tree.put(tool.SEALED, rows)
        tree.put(NEW, "")
        self.assertIn("0 of the new files", tree.follow((OLD, OLD), (OLD, NEW))[0][0])

    def test_literal_and_relative_paths_follow_a_whole_file_only(self):
        part = OLD.replace("market.rs", "market/part.rs")
        lib = tool.PATH_LITERALS[0]
        tree = Tree(self, {
            OLD: CODE,
            lib: f'const A: &str = "{OLD}";\n',
            tool.BELOW_SRC: '("gameplay_transport/market.rs", 1), ("src/gameplay_transport/market.rs")',
            tool.BELOW_TRANSPORT: '("market.rs", 1), ("dispatch/market.rs", 2), ("old_market.rs", 3)',
        })
        tree.move(OLD, part, CODE)
        self.assertEqual(tree.follow((OLD, part))[0], [])
        self.assertEqual(tree.text(lib), f'const A: &str = "{part}";\n')
        self.assertEqual(tree.text(tool.BELOW_SRC),
                         '("gameplay_transport/market/part.rs", 1), '
                         '("src/gameplay_transport/market/part.rs")')
        self.assertEqual(tree.text(tool.BELOW_TRANSPORT),
                         '("market/part.rs", 1), ("dispatch/market/part.rs", 2), ("old_market.rs", 3)')
        split = Tree(self, {OLD: CODE, lib: f'"{OLD}"'})
        split.put(NEW, CODE)
        self.assertIn("name the part by hand", split.follow((OLD, OLD), (OLD, NEW))[0][0])

    def test_one_error_writes_nothing_and_a_dry_run_writes_nothing(self):
        name = tool.LIVENESS_TSV[0]
        rows = f"a\t{OLD}:10\tlane\twhy\nb\t{OLD}:11\tlane\twhy\n"
        tree = Tree(self, {OLD: CODE, name: rows})
        tree.move(OLD, NEW, CODE.replace('"late"', '"later"'))
        self.assertEqual(len(tree.follow((OLD, NEW))[0]), 1)
        self.assertEqual(tree.text(name), rows)
        tree.put(NEW, CODE)
        errors, _, changed, _ = tree.follow((OLD, NEW), write=False)
        self.assertEqual((errors, changed), ([], [name]))
        self.assertEqual(tree.text(name), rows)

    def test_other_mentions_are_named_for_a_person(self):
        script = "tools/ci/pick.py"
        user = "crates/gameplay/dispatch/src/gameplay_transport/guard_tests.rs"
        tree = Tree(self, {OLD: CODE, script: f'\nX = "{OLD}"\n',
                           user: 'const M: &str = include_str!("market.rs");\n'})
        tree.move(OLD, NEW, CODE)
        self.assertEqual(tree.follow((OLD, NEW))[3], [
            f"{user}:1: includes market.rs, which is gone", f"{script}:2: names {OLD}"])


if __name__ == "__main__":
    unittest.main()
