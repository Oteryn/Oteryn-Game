"""Check required nullable ADM members at each delivery embedding site."""

import unittest
from copy import deepcopy

from jsonschema import Draft202012Validator, ValidationError

from tools.agents.tests.test_gpo0_disposition_fixtures import FIXTURES, _load


class Gpo0AdmRequiredMembersTests(unittest.TestCase):
    def test_nullable_members_require_presence(self):
        schema = _load(FIXTURES / "contract.schema.json")
        wire = _load(FIXTURES / "wire.json")
        control = _load(FIXTURES / "control.json")
        execute_poll = wire["701"]["poll_item"]
        replay_poll = wire["704"]["poll_item"]
        # The execute fixture has a null reason. Use the replay reason to exercise ticket_ref.
        execute_poll["request"]["reason"] = deepcopy(replay_poll["request"]["reason"])

        sites = (
            ("execute poll", "poll_item", execute_poll, ("request",)),
            ("replay poll", "poll_item", replay_poll, ("request",)),
            ("bare issuance lookup", "lookup_bare_issuance_exchange",
             control["lookup_bare_issuance"], ("response", "request")),
        )
        member_paths = (
            ("reason",),
            ("actor", "step_up_at"),
            ("reason", "ticket_ref"),
            ("target", "account_ref"),
            ("target", "character_id"),
            ("target", "node_id"),
            ("target", "world_id"),
        )

        for site, definition, fixture, request_path in sites:
            validator = Draft202012Validator({**schema, "$ref": f"#/$defs/{definition}"})
            with self.subTest(site=site, form="base"):
                validator.validate(fixture)

            for member_path in member_paths:
                envelope = deepcopy(fixture)
                *parents, member = member_path
                container = envelope
                for key in (*request_path, *parents):
                    container = container[key]

                field = ".".join(member_path)
                with self.subTest(site=site, field=field, form="null"):
                    container[member] = None
                    validator.validate(envelope)

                with self.subTest(site=site, field=field, form="omitted"):
                    del container[member]
                    with self.assertRaises(ValidationError):
                        validator.validate(envelope)
