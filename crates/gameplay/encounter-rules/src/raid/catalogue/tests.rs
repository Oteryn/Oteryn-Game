use super::*;
use crate::raid::{RaidRunAction, RaidRunCursor};

#[test]
fn pale_count_catalogue_admits_the_source_lair_and_exact_warning_window()
-> Result<(), Box<dyn std::error::Error>> {
    let catalogue = RaidCatalogue::embedded()?;
    let raid = catalogue
        .get(&ProductionKey::new(PALE_COUNT_RAID)?)
        .ok_or("Pale Count")?
        .select([1; 32], [2; 16])?;
    let lair = raid.pale_count_lair.ok_or("Pale Count lair")?;
    let entrances = lair.entrance.ok_or("Pale Count stairs")?;
    assert!(
        entrances
            .iter()
            .all(|tile| lair.blocks_entry(tile.position()))
    );
    assert!(!lair.blocks_entry(lair.exit.position()));
    let definition = raid.definition;
    let warnings = definition.announcement_sequence(0)?;
    let first_warning = warnings.first().ok_or("Pale Count warning")?.0;
    assert_eq!(
        definition.deadline(0)? - first_warning,
        PALE_COUNT_EXIT_DELAY_MS
    );
    Ok(())
}

#[test]
fn iceberg_raid_waves_wait_for_their_offsets_and_expire() -> Result<(), Box<dyn std::error::Error>>
{
    let catalogue = RaidCatalogue::embedded()?;
    let raid = catalogue
        .get(&ProductionKey::new("raid:porthope.chakoya_iceberg")?)
        .ok_or("iceberg raid")?
        .select([1; 32], [2; 16])?;
    let definition = raid.definition;
    let mut cursor = RaidRunCursor::default();
    let announcement_at = i64::from(definition.announcements[0].delay_ms);
    let announcement = cursor
        .next_due(&definition, 0, announcement_at)?
        .ok_or("iceberg announcement")?;
    assert!(matches!(
        announcement.action,
        RaidRunAction::Announce { .. }
    ));
    cursor = cursor.commit(&announcement)?;
    assert_eq!(definition.waves.len(), 3);
    for (index, wave) in definition.waves.iter().enumerate() {
        let due = i64::from(wave.delay_ms);
        assert!(cursor.next_due(&definition, 0, due - 1)?.is_none());
        let step = cursor
            .next_due(&definition, 0, due)?
            .ok_or("iceberg wave")?;
        assert!(matches!(step.action, RaidRunAction::SpawnWave { .. }));
        assert_eq!(step.due_at_ms, due);
        assert_eq!(due, 2_000 + 90_000 * i64::try_from(index)?);
        cursor = cursor.commit(&step)?;
    }
    let deadline = definition.deadline(0)?;
    assert!(cursor.next_due(&definition, 0, deadline - 1)?.is_none());
    assert_eq!(
        cursor
            .next_due(&definition, 0, deadline)?
            .ok_or("expiry")?
            .action,
        RaidRunAction::Complete
    );
    Ok(())
}

#[test]
fn q115_opening_and_prison_raid_follow_world_defeat() -> Result<(), Box<dyn std::error::Error>> {
    let catalogue = RaidCatalogue::embedded()?;
    let opening = catalogue
        .get(&ProductionKey::new("raid:roshamuul.gaz_haragoth_opening")?)
        .ok_or("opening raid")?;
    let prison = catalogue
        .get(&ProductionKey::new("raid:roshamuul.gaz_haragoth")?)
        .ok_or("prison raid")?;
    let first = opening.defeat_gate.as_ref().ok_or("opening gate")?;
    let later = prison.defeat_gate.as_ref().ok_or("prison gate")?;
    assert!(opening.active && prison.active);
    assert_eq!(first, &RaidDefeatGate::BeforeFirstDefeat);
    assert_eq!(
        later,
        &RaidDefeatGate::AfterFirstDefeat {
            opening_raid: opening.key.clone()
        }
    );
    for (defeated, fired, hill, prison) in [
        (false, false, true, false),
        (false, true, false, false),
        (true, false, false, true),
        (true, true, false, true),
    ] {
        assert_eq!(first.is_open(defeated, fired), hill);
        assert_eq!(later.is_open(defeated, fired), prison);
    }
    Ok(())
}

#[test]
fn every_active_catalogue_raid_parses_and_inactive_has_reasons()
-> Result<(), Box<dyn std::error::Error>> {
    let catalogue = RaidCatalogue::embedded()?;
    // RAIDS-GLOBAL 2026-11-01 replaces the former single-Badger catalogue:
    // 160 Crystal XML definitions + Sugar Mommy + 78 unresolved wiki identities,
    // plus Crystal a_piece_of_cake_config.lua:394-400's seasonal raid.
    // Train 8 admits Ab'Dendriel Dragons and Warwolves, Ankrahmun Cobras, Gargoyles,
    // Nomads and Terramites, and Carlin Amazons, Lesser Undeads, Trolls and Undeads (10),
    // plus Blightfather, Kazordoon Goblins, Liberty Bay Quaras, Port Hope Serpent Spawns,
    // Svargrond Barbarians, Ghazbaran, Thais Orcs, Venore Hunters and Old Widow (9),
    // plus Oteryn's iceberg raid.
    // Regenerate pins: tools/content-migration/refresh_season_creature_inventory.py.
    assert_eq!(catalogue.records().len(), 246);
    assert_eq!(catalogue.active().count(), 168);
    for record in catalogue.records() {
        if record.active {
            record.select([7; 32], [9; 16])?.definition.validate()?;
        } else {
            assert!(!record.inactive_reasons.is_empty());
            assert!(record.select([7; 32], [9; 16]).is_err());
        }
    }
    Ok(())
}

#[test]
fn crystal_xml_raids_preserve_evidence_and_follow_reviewed_admissions()
-> Result<(), Box<dyn std::error::Error>> {
    let catalogue = RaidCatalogue::embedded()?;
    for (key, admitted) in [
        ("raid:abdendriel.chayenne", false),
        ("raid:abdendriel.dragons", true),
        ("raid:abdendriel.warwolves", true),
        ("raid:ankrahmun.cobras", true),
        ("raid:ankrahmun.gargoyles", true),
        ("raid:ankrahmun.nomads", true),
        ("raid:ankrahmun.terramites", true),
        ("raid:carlin.amazons", true),
        ("raid:carlin.lesserundeads", true),
        ("raid:carlin.trolls", true),
        ("raid:carlin.undeads", true),
        ("raid:farmine.blightfather", true),
        ("raid:farmine.zulazzathecorruptor", false),
        ("raid:kazordoon.goblins", true),
        ("raid:libertybay.quaras", true),
        ("raid:oramond.ravenger", false),
        ("raid:porthope.gorga", false),
        ("raid:porthope.serpentspawns", true),
        ("raid:svargrond.barbarianssvargrond1", true),
        ("raid:svargrond.ghazbaran", true),
        ("raid:thais.orcs", true),
        ("raid:venore.hunters", true),
    ] {
        let raid = catalogue.get(&ProductionKey::new(key)?).ok_or(key)?;
        assert!(
            matches!(raid.schedule, CatalogueSchedule::LegacyXml { .. }),
            "{key}"
        );
        assert_eq!(raid.active, admitted, "{key}");
        assert_eq!(raid.inactive_reasons.is_empty(), admitted, "{key}");
        let selection = raid.select([1; 32], [2; 16]);
        if admitted {
            selection?.definition.validate()?;
        } else {
            assert!(selection.is_err(), "{key}");
        }
    }
    let orc_sam = catalogue
        .get(&ProductionKey::new("raid:venore.orcsambackpack")?)
        .ok_or("Orc Sam raid")?;
    assert!(matches!(
        orc_sam.schedule,
        CatalogueSchedule::LegacyXml { .. }
    ));
    assert!(orc_sam.active);
    orc_sam.select([1; 32], [2; 16])?.definition.validate()?;
    Ok(())
}

#[test]
fn halloween_hare_searches_adjacent_tiles_around_the_mapper_landmark()
-> Result<(), Box<dyn std::error::Error>> {
    let catalogue = RaidCatalogue::embedded()?;
    let key = ProductionKey::new("oteryn:raid.kazordoon_raids.the_halloween_hare")?;
    let selected = catalogue
        .get(&key)
        .ok_or("Halloween Hare")?
        .select([1; 32], [2; 16])?;
    assert_eq!(
        selected.spawn_modes.get(&(0, 0)),
        Some(&CatalogueSpawnMode::Zone)
    );
    let area = selected.areas.values().next().ok_or("Hare zone")?;
    assert_eq!(
        (area.from.x, area.from.y, area.from.floor),
        (32623, 32017, 7)
    );
    assert_eq!((area.to.x, area.to.y, area.to.floor), (32625, 32019, 7));
    Ok(())
}

#[test]
fn halloween_raids_keep_source_cells_and_require_anchored_schedule()
-> Result<(), Box<dyn std::error::Error>> {
    let catalogue = RaidCatalogue::embedded()?;
    for (key, last_day, post_save, cells) in [
        (
            "kazordoon_raids.the_halloween_hare",
            (10, 31),
            true,
            &[(32624, 32018)][..],
        ),
        (
            "northern_darama_raids.the_mutated_pumpkin",
            (11, 2),
            false,
            &[(33115, 32398), (33095, 32381), (33092, 32418)][..],
        ),
    ] {
        let key = ProductionKey::new(&format!("oteryn:raid.{key}"))?;
        let raid = catalogue.get(&key).ok_or("Halloween raid")?;
        let window = match raid.schedule {
            CatalogueSchedule::PostSave { window } if post_save => {
                assert!(raid.active);
                assert!(raid.inactive_reasons.is_empty());
                window
            }
            CatalogueSchedule::Calendar {
                window: Some(window),
                interval_ms,
                repeat,
            } if !post_save => {
                assert_eq!(interval_ms, None);
                assert!(!repeat);
                assert!(
                    raid.inactive_reasons
                        .iter()
                        .any(|reason| reason == "calendar_firing_anchor_unbound:server_open")
                );
                window
            }
            _ => return Err("Halloween calendar window".into()),
        };
        assert_eq!((window.start_month, window.start_day), (10, 31));
        assert_eq!((window.end_month, window.end_day), last_day);
        assert_eq!(raid.variants.len(), cells.len());
        for (variant, &(x, y)) in raid.variants.iter().zip(cells) {
            let area = &variant.waves[0].entries[0].area;
            assert_eq!((area.from.x, area.from.y, area.from.floor), (x, y, 7));
            assert_eq!((area.to.x, area.to.y, area.to.floor), (x, y, 7));
        }
        assert_eq!(raid.select([1; 32], [2; 16]).is_ok(), post_save);
        for variant in &raid.variants {
            assert_eq!(variant.announcements.len(), 1);
            assert_eq!(variant.waves.len(), 1);
            assert_eq!(variant.waves[0].entries[0].amount.min, 1);
            assert_eq!(variant.waves[0].entries[0].amount.max, 1);
        }
    }
    Ok(())
}

#[test]
fn a_mutated_pumpkin_record_can_repeat_from_the_server_save()
-> Result<(), Box<dyn std::error::Error>> {
    let source: serde_json::Value = serde_json::from_str(CATALOGUE)?;
    let record = source["records"]
        .as_array()
        .ok_or("catalogue records")?
        .iter()
        .find(|record| record["key"] == "oteryn:raid.northern_darama_raids.the_mutated_pumpkin")
        .ok_or("Mutated Pumpkin record")?;
    let scheduled = |interval_ms: u32| {
        let mut record = record.clone();
        record["active"] = true.into();
        record["inactive_reasons"] = serde_json::json!([]);
        record["schedule"] = serde_json::json!({
            "kind": "save_interval",
            "interval_ms": interval_ms,
            "window": record["schedule"]["window"],
        });
        serde_json::json!({ "schema": source["schema"], "records": [record] }).to_string()
    };
    let catalogue = RaidCatalogue::from_json(&scheduled(14_400_000))?;
    let raid = catalogue.active().next().ok_or("active raid")?;
    assert_eq!(
        raid.select([1; 32], [2; 16])?.definition.policy,
        RaidPolicy::SourceScheduled
    );
    assert!(RaidCatalogue::from_json(&scheduled(0)).is_err());
    assert!(RaidCatalogue::from_json(&scheduled(59_999)).is_err());
    Ok(())
}

#[test]
fn old_widow_with_reviewed_canary_clock_allows_selection() -> Result<(), Box<dyn std::error::Error>>
{
    let catalogue = RaidCatalogue::embedded()?;
    let raid = catalogue
        .get(&ProductionKey::new("raid:venore.the_old_widow")?)
        .ok_or("Old Widow raid")?;
    assert!(matches!(
        raid.schedule,
        CatalogueSchedule::Lua {
            min_active_players: 3,
            checks_per_day: 1_380,
            initial_chance_milli_percent: 20,
            target_chance_per_day_milli_percent: 20,
            max_chance_per_check_milli_percent: 800,
            ..
        }
    ));
    assert!(raid.active);
    assert!(raid.inactive_reasons.is_empty());
    raid.select([1; 32], [1; 16])?.definition.validate()?;
    Ok(())
}

#[test]
fn old_widow_refuses_second_successful_roll_while_first_is_alive()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::raid::{RaidAction, RaidRunAction, RaidRunCursor, RaidSchedule};
    use oteryn_protocol_oteryn::WorldId;

    let catalogue = RaidCatalogue::embedded()?;
    let key = ProductionKey::new("raid:venore.the_old_widow")?;
    let raid = catalogue.get(&key).ok_or("Old Widow raid")?;
    let mut firing_id = [1; 16];
    firing_id[6] = 0x71;
    firing_id[8] = 0x81;
    let world = WorldId::decode(&firing_id).map_err(|error| format!("world: {error:?}"))?;
    let bundle_digest = [1; 32];
    let definition = raid.select(bundle_digest, firing_id)?.definition;
    let first_check_ms = CHECK_INTERVAL_MS;
    let started = RaidSchedule::initial(1, 0)?.plan_with_advance_warning(
        world,
        &key,
        &definition,
        RaidAction::ResolvedCheck {
            now_ms: first_check_ms,
            selected: true,
            firing_id,
            bundle_digest,
        },
    )?;
    let firing = started
        .after()
        .latest_firing
        .as_ref()
        .ok_or("first firing")?;
    let boss_at_ms =
        firing.fired_at_ms + i64::from(definition.waves.last().ok_or("boss wave")?.delay_ms);
    let next_check_ms = boss_at_ms + CHECK_INTERVAL_MS;
    let closed = started.after().plan(
        world,
        &key,
        &definition,
        RaidAction::Close {
            now_ms: next_check_ms,
        },
    )?;
    firing_id[15] = 2;
    let retried = closed.after().plan_with_advance_warning(
        world,
        &key,
        &definition,
        RaidAction::ResolvedCheck {
            now_ms: next_check_ms,
            selected: true,
            firing_id,
            bundle_digest,
        },
    )?;
    assert_eq!(retried.after().latest_firing.as_ref(), Some(firing));
    assert_eq!(firing.deadline_ms, boss_at_ms + 86_400_000);

    let mut cursor = RaidRunCursor::default();
    let mut boss_spawned = false;
    while let Some(step) = cursor.next_due(&definition, firing.fired_at_ms, next_check_ms)? {
        assert!(!matches!(step.action, RaidRunAction::Complete));
        boss_spawned |= matches!(
            step.action,
            RaidRunAction::SpawnWave {
                boss_step: true,
                ..
            }
        );
        cursor = cursor.commit(&step)?;
    }
    assert!(boss_spawned);
    let end = cursor
        .next_due(&definition, firing.fired_at_ms, firing.deadline_ms)?
        .ok_or("completion at the donor deadline")?;
    assert_eq!(end.action, RaidRunAction::Complete);

    let completed = retried.after().plan(
        world,
        &key,
        &definition,
        RaidAction::Close {
            now_ms: firing.deadline_ms,
        },
    )?;
    let restarted = completed.after().plan_with_advance_warning(
        world,
        &key,
        &definition,
        RaidAction::ResolvedCheck {
            now_ms: firing.deadline_ms,
            selected: true,
            firing_id,
            bundle_digest,
        },
    )?;
    assert_eq!(
        restarted
            .after()
            .latest_firing
            .as_ref()
            .map(|firing| firing.firing_id),
        Some(firing_id)
    );
    Ok(())
}

#[test]
fn gorga_raid_is_held_with_its_exact_crystal_spawn_as_evidence()
-> Result<(), Box<dyn std::error::Error>> {
    let catalogue = RaidCatalogue::embedded()?;
    let raid = catalogue
        .get(&ProductionKey::new("raid:porthope.gorga")?)
        .ok_or("Gorga raid is missing")?;
    assert!(raid.select([7; 32], [9; 16]).is_err());
    let [variant] = raid.variants.as_slice() else {
        return Err("expected one Gorga raid variant".into());
    };
    let [source_wave] = variant.waves.as_slice() else {
        return Err("expected one Gorga donor wave".into());
    };
    let [source_entry] = source_wave.entries.as_slice() else {
        return Err("expected one Gorga donor entry".into());
    };
    assert_eq!(source_wave.delay_ms, 1_000);
    assert_eq!(source_entry.creature.as_str(), "oteryn:creature.gorga");
    assert_eq!(source_entry.amount.min, 1);
    assert_eq!(source_entry.amount.max, 1);
    let at = source_entry.area.from;
    assert_eq!((at.x, at.y, at.floor), (32867, 32829, 1));
    assert_eq!(source_entry.area.to.position(), at.position());
    Ok(())
}

#[test]
fn catalogue_capacity_accepts_512_and_rejects_513() -> Result<(), Box<dyn std::error::Error>> {
    let mut source: serde_json::Value = serde_json::from_str(CATALOGUE)?;
    let template = source["records"]
        .as_array()
        .ok_or("records")?
        .iter()
        .find(|record| record["key"] == "raid:badger")
        .ok_or("badger")?
        .clone();
    let mut records = Vec::with_capacity(MAX_CANDIDATES);
    for index in 0..MAX_CANDIDATES {
        let mut record = template.clone();
        record["key"] = serde_json::json!(format!("raid:capacity-{index}"));
        records.push(record);
    }
    source["records"] = serde_json::Value::Array(records);
    let maximum = RaidCatalogue::from_json(&serde_json::to_string(&source)?)?;
    assert_eq!(maximum.records().len(), MAX_CANDIDATES);
    let mut excess = template;
    excess["key"] = serde_json::json!("raid:capacity-excess");
    source["records"]
        .as_array_mut()
        .ok_or("records")?
        .push(excess);
    assert!(RaidCatalogue::from_json(&serde_json::to_string(&source)?).is_err());
    Ok(())
}

#[test]
fn inactive_reason_and_native_area_cannot_be_bypassed() -> Result<(), Box<dyn std::error::Error>> {
    let mut source: serde_json::Value = serde_json::from_str(CATALOGUE)?;
    let records = source["records"].as_array_mut().ok_or("records")?;
    let inactive = records
        .iter_mut()
        .find(|r| r["active"] == false)
        .ok_or("inactive")?;
    inactive["inactive_reasons"] = serde_json::json!([]);
    assert!(RaidCatalogue::from_json(&serde_json::to_string(&source)?).is_err());
    let mut source: serde_json::Value = serde_json::from_str(CATALOGUE)?;
    let records = source["records"].as_array_mut().ok_or("records")?;
    let active = records
        .iter_mut()
        .find(|r| r["active"] == true)
        .ok_or("active")?;
    active["variants"][0]["waves"][0]["entries"][0]["area"]["regions"] = serde_json::json!([]);
    assert!(RaidCatalogue::from_json(&serde_json::to_string(&source)?).is_err());
    Ok(())
}

#[test]
fn a_firing_selects_one_variant_and_replays_same_amounts() -> Result<(), Box<dyn std::error::Error>>
{
    let catalogue = RaidCatalogue::embedded()?;
    let mut raid = catalogue
        .get(&ProductionKey::new("raid:badger")?)
        .ok_or("badger")?
        .clone();
    let mut variant = raid.variants[0].clone();
    variant.key = "alternate-source-variant".into();
    variant.waves[0].entries[0].amount = CatalogueAmount { min: 2, max: 5 };
    raid.variants.push(variant);
    raid.validate()?;
    let selected = raid.select([3; 32], [5; 16])?;
    assert_eq!(selected, raid.select([3; 32], [5; 16])?);
    assert_eq!(selected.definition.waves.len(), 1);
    assert!(selected.variant_index < 2);
    Ok(())
}

#[test]
fn registered_variants_keep_source_order_and_only_selected_record_spawns()
-> Result<(), Box<dyn std::error::Error>> {
    // Crystal raids.xml:68-70 registers these separately. The source
    // scheduler checks them in order and starts only one (raids.cpp:128-141).
    let catalogue = RaidCatalogue::embedded()?;
    let mut selected = Vec::new();
    for (offset, suffix) in [1, 2, 3].into_iter().enumerate() {
        let key = ProductionKey::new(&format!("raid:farmine.fleabringer{suffix}"))?;
        let raid = catalogue.get(&key).ok_or("Fleabringer variant")?;
        assert_eq!(raid.kind, CatalogueKind::MultiVariant);
        assert_eq!(
            raid.variant_group.as_deref(),
            Some("raid-group:farmine.fleabringer")
        );
        assert_eq!(raid.variants.len(), 1);
        let CatalogueSchedule::LegacyXml { source_order, .. } = raid.schedule else {
            return Err("source schedule identity".into());
        };
        assert_eq!(usize::from(source_order), 54 + offset);
        let realization = raid.select([3; 32], [5; 16])?;
        assert_eq!(realization.definition.waves.len(), 3);
        assert_eq!(realization.areas.len(), 3);
        selected.push(realization);
    }
    for sibling in &selected[1..] {
        assert!(
            sibling
                .areas
                .keys()
                .all(|anchor| !selected[0].areas.contains_key(anchor))
        );
    }
    Ok(())
}

#[test]
fn source_maxima_and_admitted_trolls_keep_post_spawn_announcement_order()
-> Result<(), Box<dyn std::error::Error>> {
    let catalogue = RaidCatalogue::embedded()?;
    let walkers = catalogue
        .get(&ProductionKey::new("raid:oramond.walkers")?)
        .ok_or("walkers")?;
    assert_eq!(walkers.select([1; 32], [1; 16])?.definition.waves.len(), 50);
    let vampires = catalogue
        .get(&ProductionKey::new("raid:yalahar.vampires")?)
        .ok_or("vampires")?;
    let vampires = vampires.select([1; 32], [1; 16])?;
    assert_eq!(
        vampires
            .definition
            .waves
            .iter()
            .flat_map(|wave| &wave.entries)
            .map(|entry| entry.count)
            .sum::<u16>(),
        500
    );
    let trolls = catalogue
        .get(&ProductionKey::new("raid:carlin.trolls")?)
        .ok_or("trolls")?;
    let definition = trolls.select([1; 32], [1; 16])?.definition;
    let mut cursor = RaidRunCursor::default();
    let mut last_announcement = None;
    let mut complete = None;
    while let Some(step) = cursor.next_due(&definition, 0, 1_000_000)? {
        match step.action {
            RaidRunAction::Announce { .. } => last_announcement = Some(step.due_at_ms),
            RaidRunAction::Complete => complete = Some(step.due_at_ms),
            RaidRunAction::SpawnWave { .. } => {}
        }
        cursor = cursor.commit(&step)?;
    }
    assert_eq!(last_announcement, Some(183_000));
    assert_eq!(complete, last_announcement);
    Ok(())
}
