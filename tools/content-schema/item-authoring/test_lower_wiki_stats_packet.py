"""No-network checks for `lower_wiki_stats_packet.py` (ITEM-SEM-2b-1, 2b-2).

Synthetic snapshots cover parsing, agreement between pages, the malformed and conflict
reports, the content-Item filter, weight in hundredths of an ounce and weapon typing; the
committed packet must rebuild byte for byte.
"""

from __future__ import annotations

import hashlib
import json

import lower_wiki_stats_packet as lower


def snapshot(records):
    return {
        "batch_id": "test",
        "snapshot_sha256": "0" * 64,
        "records": {
            f"oteryn:item.tibia.i{item_id}": {
                "item_id": item_id,
                "observations": [
                    {"page_id": page_id, "revision_id": 1, "fields": fields}
                    for page_id, fields in pages
                ],
            }
            for item_id, pages in records.items()
        },
    }


def rows_by(rows):
    return {(row["item_key"], row["field_path"]): row["typed_value"] for row in rows}


def test_lowering_types_values():
    rows, report, _counts = lower.build(
        snapshot(
            {
                1234: [
                    (
                        1,
                        {
                            "attack": "6",
                            "defensemod": "+3",
                            "ice_attack": "46",
                            "fire_attack": "2",
                            "imbueslots": "2",
                            "weapontype": "Club",
                            "weight": "41.00",
                        },
                    )
                ],
                3074: [(2, {"primarytype": "Wands", "weight": "0.50"})],
            }
        ),
        {1234, 3074},
    )
    got = rows_by(rows)
    key = "oteryn:item.tibia.i1234"
    assert got[(key, "weapon.attack")] == {"kind": "SIGNED_POINTS", "value": 6}
    assert got[(key, "weapon.extra_defense")] == {"kind": "SIGNED_POINTS", "value": 3}
    assert got[(key, "weapon.elemental")]["value"] == [
        {"element": "FIRE", "points": 2},
        {"element": "ICE", "points": 46},
    ]
    assert got[(key, "physical.weight")] == {"kind": "WEIGHT_CENTI_OZ", "value": 4100}
    assert got[(key, "weapon.weapon_type")]["value"] == "CLUB"
    wand = "oteryn:item.tibia.i3074"
    assert got[(wand, "weapon.weapon_type")]["value"] == "WAND"
    assert got[(wand, "physical.weight")]["value"] == 50
    assert not report["malformed"] and not report["conflict"], report


def test_disagreement_malformed_and_non_items():
    rows, report, _counts = lower.build(
        snapshot(
            {
                1: [(1, {"weight": "1.00"}), (2, {"weight": "2.00"})],
                2: [(3, {"weight": "0.501"}), (4, {"range": "?"})],
                3: [(5, {"weight": "1.00"}), (6, {"weight": "1.00"})],
                4: [(7, {"attack": "9"})],
            }
        ),
        {1, 2, 3},
    )
    got = rows_by(rows)
    assert ("oteryn:item.tibia.i1", "physical.weight") not in got
    assert report["conflict"]["physical.weight"] == 1, report
    assert (
        report["malformed"]["physical.weight"] == 1
        and report["malformed"]["weapon.range_cells"] == 1
    )
    agreed = got[("oteryn:item.tibia.i3", "physical.weight")]
    assert agreed["value"] == 100
    sources = next(row for row in rows if row["item_key"] == "oteryn:item.tibia.i3")[
        "sources"
    ]
    assert [source["page_id"] for source in sources] == [5, 6]
    assert not any(row["item_key"] == "oteryn:item.tibia.i4" for row in rows), (
        "not an Item"
    )


def test_committed_packet_rebuilds():
    committed = lower.OUTPUT.read_bytes()
    snap = json.loads(lower.SNAPSHOT.read_text(encoding="utf-8"))
    compiler_sha256 = hashlib.sha256(
        (lower.ROOT / lower.COMPILER_PATH).read_bytes()
    ).hexdigest()
    rebuilt = lower.packet_bytes(snap, lower.content_item_ids(), compiler_sha256)
    assert rebuilt == committed, "committed packet drifted"
    assert lower.record_bytes(rebuilt) == lower.RECORD.read_bytes(), "record drifted"
    packet = json.loads(committed)
    assert packet["source"]["snapshot_sha256"] == snap["snapshot_sha256"]
    crystal_rows, crystal_source = lower.crystal_modifier_source()
    assert packet["source"]["crystal_modifier_qualification"] == crystal_source
    promoted = {
        (row["item_key"], row["field_path"]): row for row in packet["promotions"]
    }
    for row in crystal_rows.values():
        assert promoted[row["item_key"], row["field_path"]] == row
    assert ("oteryn:item.tibia.i50147", "temporal.duration") not in promoted
    # ITEM-ADD-1 (owner 2a): appearance-only Items (no source binding) take no stats.
    for item_id in (40522, 53197):
        assert item_id not in lower.content_item_ids()
        assert not any(
            row["item_key"] == f"oteryn:item.tibia.i{item_id}"
            for row in packet["promotions"]
        )
    return packet["counts"]


def test_equipment_requirements_and_holds():
    fields = {
        "slot": "Both Hands",
        "hands": "Two",
        "levelrequired": "400",
        "vocrequired": "knights and paladins",
    }
    rows, report, _ = lower.build(snapshot({1: [(1, fields)]}), {1})
    pattern = rows_by(rows)[("oteryn:item.tibia.i1", "equipment.patterns")]["value"][0]
    assert pattern["primary_slot"] == lower.known("WEAPON")
    assert pattern["additional_reserved_slots"] == lower.known(["SHIELD"])
    assert pattern["level"] == lower.known(400)
    assert pattern["vocations"] == lower.known(["KNIGHT", "PALADIN"])
    assert pattern["mutually_exclusive_groups"] == lower.known([])
    assert not report["malformed"]
    _, missing = lower.equipment({"slot": "Head"})
    assert missing["value"][0]["vocations"] == {"state": "UNKNOWN"}
    assert missing["value"][0]["level"] == {"state": "UNKNOWN"}
    assert lower.equipment({"primarytype": "Attack Runes", "levelrequired": "27"}) == (
        None,
        None,
    )
    for override in (
        {"hands": "One"},
        {"vocrequired": "knights and dragons"},
        {"vocrequired": "knights and knights"},
        {"levelrequired": "65536"},
    ):
        assert lower.equipment(fields | override)[1] == "MALFORMED"
    assert lower.equipment({"slot": "Weapon Hand", "hands": "Two"})[1] == "MALFORMED"
    rows, report, _ = lower.build(
        snapshot(
            {
                1: [(1, fields), (2, fields | {"levelrequired": "300"})],
                2854: [(3, {"slot": "Container"})],
            }
        ),
        {1, 2854},
    )
    assert not rows and report["conflict"]["equipment.patterns"] == 1
    # A rune page next to a gear page is a conflict; an ammunition page in the Extra slot
    # disagrees with a gear page like any two patterns (ITEM-SEM-2b-3).
    for primary in ("Attack Runes", "Ammunition"):
        excluded = {"primarytype": primary, "slot": "Extra Slot", "levelrequired": "27"}
        for pages in ([(1, fields), (2, excluded)], [(2, excluded), (1, fields)]):
            rows, report, _ = lower.build(snapshot({1: pages}), {1})
            assert not any(row["field_path"] == "equipment.patterns" for row in rows)
            assert report["equipment_holds"][0]["classification"] == "CONFLICT"
            assert {
                row["page_id"] for row in report["equipment_holds"][0]["sources"]
            } == {1, 2}
        _, report, _ = lower.build(snapshot({1: [(2, excluded)]}), {1})
        assert not report["equipment_holds"]


def pattern_of(fields):
    _raw, typed = lower.equipment(fields)
    return typed["value"][0]


def test_slot_mappings():
    unknown = {"state": "UNKNOWN"}
    for slot, expected in lower.EQUIPMENT_SLOTS.items():
        assert pattern_of({"slot": slot})["primary_slot"] == lower.known(expected), slot
    assert {
        "Head": "HEAD",
        "Neck": "AMULET",
        "Body": "TORSO",
        "Torso": "TORSO",
        "Legs": "LEGS",
        "Feet": "FEET",
        "Finger": "RING",
        "Container": "CONTAINER",
        "Weapon Hand": "WEAPON",
        "Both Hands": "WEAPON",
        "Shield Hand": "SHIELD",
        "Shield": "SHIELD",
        "Extra Slot": "EXTRA",
    } == lower.EQUIPMENT_SLOTS
    assert lower.equipment({"slot": "Tail"})[1] == "MALFORMED"
    assert lower.equipment({"primarytype": "Valuables"}) == (None, None)
    group = lower.known([lower.NON_QUIVER_LEFT_HAND])
    # A two-handed bow takes the group; a two-handed sword reserves the shield slot.
    bow = pattern_of(
        {"slot": "Both Hands", "hands": "Two", "primarytype": "Distance Weapons"}
    )
    assert bow["mutually_exclusive_groups"] == group
    assert bow["additional_reserved_slots"] == lower.known([])
    sword = pattern_of({"slot": "Both Hands", "primarytype": "Sword Weapons"})
    assert sword["additional_reserved_slots"] == lower.known(["SHIELD"])
    assert sword["mutually_exclusive_groups"] == lower.known([])
    for primary in ("Shields", "Spellbooks"):
        assert (
            pattern_of({"slot": "Shield Hand", "primarytype": primary})[
                "mutually_exclusive_groups"
            ]
            == group
        )
    quiver = pattern_of({"slot": "Shield Hand", "primarytype": "Quivers"})
    assert quiver["mutually_exclusive_groups"] == lower.known([])
    # A bow and a quiver stay legal together: neither claims what the other holds.
    bow_claims = set(bow["additional_reserved_slots"]["value"]) | {"WEAPON"}
    quiver_claims = set(quiver["additional_reserved_slots"]["value"]) | {"SHIELD"}
    assert not bow_claims & quiver_claims
    assert not set(bow["mutually_exclusive_groups"]["value"]) & set(
        quiver["mutually_exclusive_groups"]["value"]
    )
    other = pattern_of({"slot": "Shield Hand", "primarytype": "Valuables"})
    assert other["mutually_exclusive_groups"] == unknown
    one_hand = pattern_of({"slot": "Weapon Hand", "primarytype": "Distance Weapons"})
    assert one_hand["mutually_exclusive_groups"] == lower.known([])
    # Ammunition without a slot takes the Extra slot; its level binds use (ITEM-SEM-2b-3).
    for ammo in (
        {"primarytype": "Ammunition", "levelrequired": "20"},
        {"primarytype": "Ammunition", "slot": "Extra Slot"},
    ):
        ammo_pattern = pattern_of(ammo)
        assert ammo_pattern["primary_slot"] == lower.known("EXTRA")
        assert ammo_pattern["level"] == unknown and ammo_pattern["vocations"] == unknown
    extra = pattern_of({"slot": "Extra Slot", "hands": "One", "vocrequired": "knights"})
    assert extra["vocations"] == unknown and extra["level"] == unknown


def test_vocations_and_levels():
    unknown = {"state": "UNKNOWN"}
    for raw, expected in (
        ("Knights", ["KNIGHT"]),
        ("sorcerer", ["SORCERER"]),
        ("Sorcerers and Druids", ["DRUID", "SORCERER"]),
        ("knights, paladins and monks", ["KNIGHT", "MONK", "PALADIN"]),
        (
            "monks, druids, sorcerers, paladins, knights",
            ["DRUID", "KNIGHT", "MONK", "PALADIN", "SORCERER"],
        ),
    ):
        assert pattern_of({"slot": "Head", "vocrequired": raw})["vocations"] == (
            lower.known(expected)
        ), raw
    # `None` is no restriction; `without` is the A13 key `none` (ITEM-SEM-2b-3).
    assert pattern_of({"slot": "Head", "vocrequired": "None"})["vocations"] == unknown
    assert pattern_of({"slot": "Finger", "vocrequired": "without"})[
        "vocations"
    ] == lower.known(["NONE"])
    assert pattern_of(
        {
            "slot": "Shield Hand",
            "primarytype": "Quivers",
            "vocrequired": "paladins and without",
        }
    )["vocations"] == lower.known(["PALADIN", "NONE"])
    assert pattern_of({"slot": "Weapon Hand", "vocrequired": "Without"})[
        "vocations"
    ] == lower.known(["NONE"])
    assert pattern_of({"slot": "Head", "levelrequired": "0"})["level"] == unknown
    assert pattern_of({"slot": "Head", "levelrequired": "8"})["level"] == lower.known(8)
    rows, report, _ = lower.build(
        snapshot(
            {
                1: [(1, {"slot": "Finger", "vocrequired": "without"})],
                2: [
                    (
                        2,
                        {
                            "slot": "Shield Hand",
                            "primarytype": "Quivers",
                            "hands": "Two",
                        },
                    )
                ],
                3: [(3, {"primarytype": "Attack Runes", "levelrequired": "0"})],
                4: [
                    (
                        4,
                        {
                            "primarytype": "Healing Runes",
                            "levelrequired": "24",
                            "mlrequired": "4",
                        },
                    )
                ],
                5: [(5, {"primarytype": "Ammunition", "levelrequired": "20"})],
                6: [(6, {"primarytype": "Attack Runes", "mlrequired": "0"})],
                7: [
                    (
                        7,
                        {
                            "primarytype": "Attack Runes",
                            "levelrequired": "27",
                            "mlrequired": "4",
                            "vocrequired": "monks, druids, sorcerers, paladins, knights",
                        },
                    )
                ],
                8: [
                    (
                        8,
                        {
                            "primarytype": "Liquids",
                            "vocrequired": "Sorcerers and Druids",
                        },
                    )
                ],
                9: [(9, {"primarytype": "Attack Runes", "mlrequired": "four"})],
            }
        ),
        {1, 2, 3, 4, 5, 6, 7, 8, 9},
    )
    assert {
        hold["item_key"][-2:]: hold["reason"] for hold in report["equipment_holds"]
    } == {"i2": "SLOT_HANDS_DISAGREE"}
    got = rows_by(rows)
    unknown_requirement = {"state": "UNKNOWN"}
    assert got[("oteryn:item.tibia.i1", "equipment.patterns")]["value"][0][
        "vocations"
    ] == lower.known(["NONE"])
    assert ("oteryn:item.tibia.i4", "equipment.patterns") not in got
    assert got[("oteryn:item.tibia.i4", "use_requirements")] == {
        "kind": "USE_REQUIREMENTS",
        "value": {
            "min_level": lower.known(24),
            "min_magic_level": lower.known(4),
            "vocations": unknown_requirement,
            "enforcement_mode": "ON_USE",
        },
    }
    assert got[("oteryn:item.tibia.i5", "equipment.patterns")]["value"][0][
        "primary_slot"
    ] == lower.known("EXTRA")
    assert got[("oteryn:item.tibia.i5", "use_requirements")]["value"] == {
        "min_level": lower.known(20),
        "min_magic_level": unknown_requirement,
        "vocations": unknown_requirement,
        "enforcement_mode": "ON_USE",
    }
    # A zero level or magic level is no requirement and writes nothing.
    assert ("oteryn:item.tibia.i3", "use_requirements") not in got
    assert ("oteryn:item.tibia.i6", "use_requirements") not in got
    # All five vocations are kept as written, not collapsed.
    assert got[("oteryn:item.tibia.i7", "use_requirements")]["value"]["vocations"] == (
        lower.known(["DRUID", "KNIGHT", "MONK", "PALADIN", "SORCERER"])
    )
    assert got[("oteryn:item.tibia.i8", "use_requirements")]["value"]["vocations"] == (
        lower.known(["DRUID", "SORCERER"])
    )
    assert ("oteryn:item.tibia.i9", "use_requirements") not in got
    assert [
        (hold["item_key"][-2:], hold["reason"]) for hold in report["requirement_holds"]
    ] == [("i9", "UNSUPPORTED_OR_MALFORMED_USE_REQUIREMENT")]
    assert lower.use_requirement_row({"slot": "Head", "levelrequired": "8"}) == (
        None,
        None,
    )


def test_sealed_state_hold():
    # D310: i3450's definition is pinned by the sealed reward stack proof.
    ammo = {"primarytype": "Ammunition", "levelrequired": "55"}
    rows, report, _ = lower.build(snapshot({3450: [(1, ammo)]}), {3450})
    assert [row["field_path"] for row in rows] == ["weapon.weapon_type"]
    assert [
        (hold["field_path"], hold["decision"]) for hold in report["sealed_state_holds"]
    ] == [
        ("equipment.patterns", "D310"),
        ("use_requirements", "D310"),
    ]
    try:
        lower.build(snapshot({3450: [(1, {"primarytype": "Ammunition"})]}), {3450})
    except ValueError as error:
        assert "D289 hold scope drift" in str(error)
    else:
        raise AssertionError("a D310 hold that hits nothing must fail closed")


def test_charges_and_duration_qualification():
    key = "oteryn:item.tibia.i1"
    definition = {
        "semantics": {"charges": {"state": "UNKNOWN"}, "temporal": {"state": "UNKNOWN"}}
    }
    snap = snapshot({1: [(1, {"charges": "250", "duration": "7.5 minutes"})]})
    rows, report, _ = lower.build(snap, {1}, {key: definition})
    got = rows_by(rows)
    assert got[(key, "charges.count")] == {"kind": "COUNT_U32", "value": 250}
    assert got[(key, "temporal.duration")] == {"kind": "DURATION_MS", "value": 450000}
    assert not report["physical_field_holds"]
    assert lower.duration("1 hour") == lower.duration("60 minutes") == 3600000
    assert lower.duration("19 days") == 1641600000
    for raw in (
        "unknown",
        "1 second",
        "0 minutes",
        "1/2 hours",
        "0.000001 minutes",
        "999999999999999999999 days",
    ):
        assert lower.duration(raw) is None
    for raw in ("0", "-1", "4294967296", "unknown"):
        assert lower.positive_count(raw) is None
    assert lower.positive_count("4294967295") == 4294967295
    try:
        lower.packet_bytes(snap, {1}, "0" * 64)
    except ValueError as error:
        assert "wiki snapshot digest mismatch" in str(error)
    else:
        raise AssertionError("modified snapshot records kept a stale source digest")
    assert lower.build(snapshot({1: [(1, {})]}), {1}, {key: definition})[0] == []
    for field, member, raw in (
        ("charges", "count", "250"),
        ("duration", "duration", "10 minutes"),
    ):
        group = "charges" if field == "charges" else "temporal"
        for state in ("CONFLICT", "NOT_APPLICABLE"):
            blocked = {"semantics": {group: {"state": state}}}
            _, held, _ = lower.build(
                snapshot({1: [(1, {field: raw})]}), {1}, {key: blocked}
            )
            assert held["physical_field_holds"][0]["reason"] == "BLOCKED_EVIDENCE_STATE"
            blocked["semantics"][group] = {
                "state": "KNOWN",
                "value": {member: {"state": state}},
            }
            _, held, _ = lower.build(
                snapshot({1: [(1, {field: raw})]}), {1}, {key: blocked}
            )
            assert held["physical_field_holds"][0]["reason"] == "BLOCKED_EVIDENCE_STATE"
        for value, reason in (
            (1, "KNOWN_FIELD_CONFLICT"),
            (250 if field == "charges" else 600000, None),
        ):
            known = {
                "semantics": {
                    group: {"state": "KNOWN", "value": {member: lower.known(value)}}
                }
            }
            rows, held, _ = lower.build(
                snapshot({1: [(1, {field: raw})]}), {1}, {key: known}
            )
            assert bool(rows) == (reason is None)
            if reason:
                assert held["physical_field_holds"][0]["reason"] == reason
    for pages, reason in (
        (
            [(1, {"duration": "10 minutes"}), (2, {"duration": "20 minutes"})],
            "WIKI_PAGE_DISAGREEMENT",
        ),
        ([(1, {"duration": "unknown"})], "MALFORMED_WIKI_VALUE"),
    ):
        rows, held, _ = lower.build(snapshot({1: pages}), {1}, {key: definition})
        assert not rows and held["physical_field_holds"][0]["reason"] == reason
    agreed = snapshot(
        {1: [(1, {"duration": "1 hour"}), (2, {"duration": "60 minutes"})]}
    )
    rows, held, _ = lower.build(agreed, {1}, {key: definition})
    assert rows_by(rows)[(key, "temporal.duration")]["value"] == 3600000
    assert not held["physical_field_holds"]
    # A source ID outside the candidate and binding sets still makes a page shared.
    shared = snapshot({1: [(1, {"duration": "10 minutes"})], 999: [(1, {})]})
    rows, held, _ = lower.build(shared, {1}, {key: definition})
    assert not rows and held["physical_field_holds"][0]["sources"][0][
        "page_item_ids"
    ] == [1, 999]
    assert (
        held["physical_field_holds"][0]["reason"] == "SHARED_PAGE_VARIANT_UNQUALIFIED"
    )
    rows, held, _ = lower.build(snap, {1}, {key: definition}, {key})
    assert not rows and {row["reason"] for row in held["physical_field_holds"]} == {
        "EXISTING_MAP_OWNER"
    }


def test_released_rattica_equipment():
    path = (
        lower.ROOT
        / "tools/content-schema/item-authoring/samples/rattica-15-40-stats.json"
    )
    release = json.loads(path.read_bytes())
    records = release["records"]
    canonical = json.dumps(
        records, ensure_ascii=False, sort_keys=True, separators=(",", ":")
    )
    assert hashlib.sha256(canonical.encode()).hexdigest() == release["snapshot_sha256"]
    assert release["schema"] == "OTERYN_ITEM_WIKI_STATS_SNAPSHOT/v1"
    # Weight in centi-ounces, vocation, defense, and imbuement slots.
    quiver_ids = (55494, 55495, 55496, 55497, 55498)
    expected = {
        55433: (6400, "MONK", 16, 2),
        **dict.fromkeys(quiver_ids, (1750, "PALADIN", None, None)),
        55504: (6200, "KNIGHT", 50, 1),
        55505: (1800, "DRUID", 30, 1),
        55506: (1800, "SORCERER", 30, 1),
    }
    item_ids = set(expected)
    assert set(records) == {str(item_id) for item_id in item_ids}
    assert all(record["item_id"] == int(key) for key, record in records.items())
    # Scope the live catalog to this sample so unrelated production holds are excluded.
    admitted_ids = item_ids & lower.content_item_ids()
    assert lower.build(release, admitted_ids)[0] == []
    rows, report, counts = lower.build(release, item_ids)
    assert counts == {
        "equipment.patterns": len(item_ids),
        "physical.weight": len(item_ids),
        "weapon.defense": 4,
        "imbuement.slot_count": 4,
        "weapon.attack": 1,
        "weapon.weapon_type": 1,
    }
    assert not report["conflict"] and not report["malformed"], report
    values = rows_by(rows)
    for item_id, (weight, vocation, defense, slots) in expected.items():
        key = lower.ITEM_KEY.format(item_id)
        (pattern,) = values[key, "equipment.patterns"]["value"]
        assert pattern["level"]["value"] == 150
        assert pattern["vocations"]["value"] == [vocation]
        assert values[key, "physical.weight"]["value"] == weight
        if defense is not None:
            assert values[key, "weapon.defense"]["value"] == defense
            assert values[key, "imbuement.slot_count"]["value"] == slots
    assert values[lower.ITEM_KEY.format(55433), "weapon.attack"]["value"] == 40
    assert values[lower.ITEM_KEY.format(55433), "weapon.weapon_type"]["value"] == "FIST"

    for item_id, bonus in zip(quiver_ids, (None, 4, 8, 12, 20), strict=True):
        (observation,) = records[str(item_id)]["observations"]
        fields = observation["fields"]
        assert fields["volume"] == "8"
        modifier = None if bonus is None else f"Ethereal Spear - Base Damage +{bonus}%"
        assert fields.get("resist") == modifier
    for book, spell in (("55505", "Forked Thorns"), ("55506", "Death Echo")):
        (observation,) = records[book]["observations"]
        assert (
            observation["fields"]["augments"] == f"{spell} -> +5% critical extra damage"
        )


def main():
    for raw, expected in (("22", 2200), ("0.5", 50), ("1.3", 130), ("41.00", 4100)):
        assert lower.weight(raw) == expected
    for raw in ("0.501", "1.", "1e2", "-1", "unknown", "1,30"):
        assert lower.weight(raw) is None
    test_lowering_types_values()
    test_disagreement_malformed_and_non_items()
    test_equipment_requirements_and_holds()
    test_slot_mappings()
    test_vocations_and_levels()
    test_sealed_state_hold()
    test_charges_and_duration_qualification()
    test_released_rattica_equipment()
    counts = test_committed_packet_rebuilds()
    print(
        f"lower_wiki_stats_packet tests: PASS fields={counts['fields']} items={counts['items']}"
    )


if __name__ == "__main__":
    main()
