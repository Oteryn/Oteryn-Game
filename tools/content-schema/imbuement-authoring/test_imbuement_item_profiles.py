import hashlib
import json
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "content-migration"))
import imbuement_item_profiles as profiles


class CrystalCaptureTests(unittest.TestCase):
    def test_application_pin_writer_enforces_composed_item_limit(self):
        from import_spell_families import canonical_bytes
        from register_spell_families import FAMILY_INDEXES, NATIVE_MANIFEST

        def record(key):
            return {"production_definition": {"production_key": f"test:item.{key}"}}

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)

            def write(path, document):
                target = root / path
                target.parent.mkdir(parents=True, exist_ok=True)
                raw = canonical_bytes(document)
                target.write_bytes(raw)
                return {"path": path.removeprefix("content/"), "sha256": hashlib.sha256(raw).hexdigest()}

            schema = "OTERYN_NATIVE_ITEM_PROFILES/v1"
            native_path = "content/items/definitions/base.json"
            rows = [record(key) for key in range(12_637)]
            base = write(native_path, {"schema": schema, "records": rows})
            updates = write("content/items/definitions/updates.json", {
                "schema": "OTERYN_NATIVE_ITEM_UPDATES/v1", "records": [record(0), record(12_637)],
                "base_sha256": base["sha256"],
            })
            descriptor = {"path": native_path, "sha256": base["sha256"], "record_count": len(rows)}
            write(FAMILY_INDEXES["Item"], {"spell_imports": [descriptor]})
            for path in ("content/manifest.json", "content/content.lock.json"):
                write(path, {"spell_import": {"collections": {"Item": [descriptor]}}})
            with patch.object(profiles, "application_audit_rows", return_value={}):
                for count in (12_639, 12_640):
                    supplement = write("content/items/definitions/starter.json", {
                        "schema": schema, "records": [record(key) for key in range(12_638, count)],
                    })
                    write(NATIVE_MANIFEST, {"item_profiles": base, "item_profile_updates": updates,
                                            "starting_loadout_item_profiles": supplement})
                    if count == 12_639:
                        self.assertIn(native_path, profiles.application_outputs(root))
                    else:
                        with self.assertRaisesRegex(ValueError, r"ITEM_PROFILE_RECORD_BOUND 12640 > 12639"):
                            profiles.application_outputs(root)

    def test_stage_crystal_checks_historical_facts_with_expanded_native_catalogue(self):
        crystal = b"""
        <items>
          <item id="2854">
            <attribute key="imbuementslot" value="1">
              <attribute key="increase capacity" value="3"/>
            </attribute>
          </item>
          <item id="13997"><attribute key="imbuementslot" value="1"/></item>
          <item id="16112">
            <attribute key="imbuementslot" value="1">
              <attribute key="increase speed" value="3"/>
              <attribute key="paralysis removal" value="3"/>
            </attribute>
          </item>
        </items>
        """
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            canary = root / profiles.CANARY
            canary.parent.mkdir(parents=True)
            canary.write_text("""
                <items>
                  <item id="13997">
                    <attribute key="imbuementslot" value="1">
                      <attribute key="paralysis deflection" value="3"/>
                    </attribute>
                  </item>
                  <item id="50251">
                    <attribute key="imbuementslot" value="1"/>
                    <attribute key="imbuementslot" value="2"/>
                  </item>
                </items>
            """)
            native = root / "content/items/definitions/spell-native-profiles.json"
            native.parent.mkdir(parents=True)
            native.write_text(
                json.dumps(
                    {
                        "records": [
                            {"production_binding": {"external_id": str(i)}}
                            for i in (2854, 13997, 16112, 50251)
                        ]
                    }
                )
            )
            source = root / "crystal.xml"
            source.write_bytes(crystal)
            facts = root / profiles.CRYSTAL_FACTS
            facts.parent.mkdir(parents=True)

            with (
                patch.object(profiles, "__file__", str(root / "tools/capture/main.py")),
                patch.object(
                    profiles,
                    "CRYSTAL_SHA256",
                    hashlib.sha256(crystal).hexdigest(),
                ),
                patch("sys.argv", ["capture", "--stage-crystal", str(source)]) as argv,
            ):
                self.assertEqual(profiles.main(), 0)
                self.assertEqual(
                    json.loads(facts.read_bytes())["records"],
                    {
                        "13997": {"slot_count": 1, "families": {}},
                        "16112": {
                            "slot_count": 1,
                            "families": {"INCREASE_SPEED": "3", "PARALYSIS_REMOVAL": "3"},
                        },
                        "2854": {
                            "slot_count": 1,
                            "families": {"INCREASE_CAPACITY": "3"},
                        },
                    },
                )
                argv.append("--check")
                self.assertEqual(profiles.main(), 0)
