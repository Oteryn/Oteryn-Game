"""Guards: what a row asks of the fixture, the harness and the node must provide."""

import importlib.util
from pathlib import Path
import re
import unittest


HERE = Path(__file__).resolve().parent
SERVER = HERE.parents[2] / "apps/game-server/src"
PHASES = SERVER / "qualification/client_phases"
SPEC = importlib.util.spec_from_file_location("node_boot_provision_rows", HERE / "provision.py")
PROVISION = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(PROVISION)

NAME = r"[a-z][a-z0-9_]*(?:-[a-z0-9_{}]+)*"


def phases():
    return "\n".join(path.read_text() for path in sorted(PHASES.rglob("*.rs")))


def requested_profiles(source):
    """Literal profile names at the request sites; a `{placeholder}` reads as 1."""
    constants = dict(re.findall(r'const (\w+): &str = "([^"]*)";', source))
    names = set()
    for literal, constant in re.findall(
        r'"--profile",\s*(?:Some\()?(?:(?:format!\()?"([^"]*)"|([A-Z][A-Z0-9_]*)\b)', source
    ):
        # A constant owned by the node is checked there, not here.
        names.add(literal or constants.get(constant))
    for call in re.findall(
        r"\b(?:provision_profile|prepare_build|prepared_slot|dedicated_slot|seed_build|provision_role)\("
        r"([^;]*?)\)\s*(?:\.await|\?|;)",
        source,
    ):
        names.update(re.findall(rf'"({NAME})"', call))
    for choice in re.findall(r"let \(\w+, profile\) = ([^;]*);", source):
        names.update(re.findall(rf', "({NAME})"\)', choice))
    names.update(re.findall(rf'\bprofile: "({NAME})"', source))
    return {re.sub(r"\{[^}]*\}", "1", name) for name in names if name}


def node_accepts():
    fixture = (SERVER / "node/serve/qualification_fixture.rs").read_text()
    request = fixture.split("\nfn request(", 1)[1].split("\n}\n", 1)[0]
    build = fixture.split("\nfn spell_build(", 1)[1].split("\n}\n", 1)[0]
    names = set(re.findall(rf'"({NAME})"', request))
    for arm in re.findall(r'^\s*((?:"[^"]*"\s*\|?\s*)+)=>', build, flags=re.MULTILINE):
        names.update(re.findall(r'"([^"]*)"', arm))
    constants = dict(re.findall(r'const (\w+): &str = "([^"]*)";', fixture))
    for arm in re.findall(r"^\s*([A-Z][A-Z0-9_]*)\s*=>", build, flags=re.MULTILINE):
        names.add(constants[arm])
    vocations = (SERVER / "qualification_spell_character.rs").read_text()
    playable = re.search(r"PLAYABLE_VOCATIONS: \[&str; \d+\] = \[([^\]]*)\]", vocations)[1]
    names.update(re.findall(r'"([^"]*)"', playable))
    return names


class RowFixtureTests(unittest.TestCase):
    def test_every_dedicated_account_a_row_names_is_staged(self):
        source = phases()
        named = set(re.findall(r'"(NODE_BOOT_[A-Z0-9_]*ACCOUNT[A-Z0-9_]*)"', source))
        self.assertTrue(
            set(re.findall(r'dedicated_character\([^"()]*"([A-Z0-9_]+)"', source)) <= named
        )
        self.assertIn("NODE_BOOT_P10_ACCOUNT", named)
        stage = (HERE / "stage_scenarios.sh").read_text()
        self.assertEqual(sorted(name for name in named if f'"{name}=' not in stage), [])

    def test_every_profile_a_row_requests_is_accepted_by_the_tool_and_the_node(self):
        names = requested_profiles(phases())
        self.assertGreaterEqual(names, {"premium", "w10-primal", "c12-monk-augment", "gem-use"})
        node = node_accepts()

        def tool_refuses(name):
            try:
                PROVISION.profile_value(name)
            except ValueError:
                return True
            return False

        self.assertEqual(sorted(name for name in names if tool_refuses(name)), [])
        self.assertEqual(
            sorted(
                name for name in names
                if name not in node and not re.fullmatch(r"p04-max-item-[1-9][0-9]*", name)
            ),
            [],
        )


if __name__ == "__main__":
    unittest.main()
