use super::*;
use oteryn_client_runtime::{
    boss_encounter::catalogue::{Entry, Page},
    raw_feature::{CommandStatus, GatedCommandResult},
};
#[test]
fn boss_gallery_refusal_bad_cursor_and_category_mismatch_preserve_confirmed_cards() {
    let mut p = BossEncounterPanel {
        selected: true,
        ..Default::default()
    };
    let first = Page {
        next: Some(64),
        points: 50,
        entries: vec![Entry {
            key: "oteryn:creature.boss".into(),
            name: "Boss".into(),
            category: 1,
            kills: 25,
            thresholds: [25, 100, 300],
            points: [5, 20, 50],
            look: 21,
            object: false,
        }],
    };
    assert!(request(&mut p, Intent::Catalogue).is_some());
    let result = |status, payload| GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status,
        payload,
    };
    assert!(apply_result(
        &mut p,
        &result(CommandStatus::Accepted, first.encode().unwrap_or_default())
    ));
    assert!(request(&mut p, Intent::CatalogueNext).is_some());
    assert!(!apply_result(
        &mut p,
        &result(CommandStatus::Rejected, vec![])
    ));
    assert_eq!(p.catalogue, Some(first.clone()));
    assert!(request(&mut p, Intent::CatalogueNext).is_some());
    assert!(!apply_result(
        &mut p,
        &result(CommandStatus::Accepted, first.encode().unwrap_or_default())
    ));
    assert_eq!(p.catalogue, Some(first.clone()));
    p.browser_category = BossCategory::Archfoe;
    assert!(request(&mut p, Intent::Catalogue).is_some());
    assert!(!apply_result(
        &mut p,
        &result(CommandStatus::Accepted, first.encode().unwrap_or_default())
    ));
    assert_eq!(p.catalogue, Some(first));
    assert_eq!(
        [
            BossCategory::Bane.server_filter(),
            BossCategory::Archfoe.server_filter(),
            BossCategory::Nemesis.server_filter()
        ],
        [1, 2, 3]
    );
}

#[test]
fn boss_refresh_reconciles_gallery_progress_and_stages() -> Result<(), &'static str> {
    let mut panel = BossEncounterPanel {
        selected: true,
        ..Default::default()
    };
    panel.catalogue = Some(Page {
        next: None,
        points: 0,
        entries: vec![Entry {
            key: "a:b".into(),
            name: "Boss".into(),
            category: 1,
            kills: 2,
            thresholds: [3, 10, 20],
            points: [5, 20, 50],
            look: 21,
            object: false,
        }],
    });
    request(&mut panel, Intent::Refresh).ok_or("refresh")?;
    assert!(apply_result(
        &mut panel,
        &GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: CommandStatus::Accepted,
            payload: vec![8, 100, 34, 7, 10, 3, b'a', b':', b'b', 16, 3, 40, 5],
        }
    ));
    let page = panel.catalogue.as_ref().ok_or("gallery")?;
    assert_eq!(page.points, 5);
    assert_eq!(page.entries[0].kills, 3);
    assert_eq!(page.entries[0].stage(), 1);
    Ok(())
}

#[test]
fn boss_gallery_next_restarts_when_current_filters_change() -> Result<(), &'static str> {
    use oteryn_client_runtime::boss_encounter::catalogue::Query;
    for category_change in [false, true] {
        let mut panel = BossEncounterPanel {
            selected: true,
            catalogue_query: Some(Query {
                after: 0,
                category: 0,
                search: "old".into(),
            }),
            catalogue: Some(Page {
                next: Some(64),
                points: 0,
                entries: vec![],
            }),
            browser_search: "new".into(),
            ..Default::default()
        };
        if category_change {
            panel.browser_search = "old".into();
            panel.browser_category = BossCategory::Archfoe;
        }
        let command = request(&mut panel, Intent::CatalogueNext).ok_or("next")?;
        let expected = Query {
            after: 0,
            category: panel.browser_category.server_filter(),
            search: panel.browser_search.clone(),
        };
        assert_eq!(Some(command.payload), expected.encode());
    }
    Ok(())
}

fn entry(name: &str, category: u8, kills: u64) -> Entry {
    Entry {
        key: format!("oteryn:creature.{}", name.to_lowercase()),
        name: name.into(),
        category,
        kills,
        thresholds: [3, 10, 20],
        points: [5, 20, 50],
        look: 21,
        object: false,
    }
}

/// One accepted page of the boss list.
fn answer(
    panel: &mut BossEncounterPanel,
    next: Option<u32>,
    entries: Vec<Entry>,
) -> Result<(), &'static str> {
    let payload = Page {
        next,
        points: 0,
        entries,
    }
    .encode()
    .ok_or("page")?;
    assert!(apply_result(
        panel,
        &GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: CommandStatus::Accepted,
            payload,
        }
    ));
    Ok(())
}

fn keys(panel: &BossEncounterPanel) -> Vec<(&str, u64)> {
    catalogue_cards(panel)
        .iter()
        .map(|entry| (entry.name.as_str(), entry.kills))
        .collect()
}

#[test]
fn the_pages_of_the_boss_list_add_up_and_a_new_read_updates_them() -> Result<(), &'static str> {
    use oteryn_client_runtime::boss_encounter::catalogue::Query;
    let mut panel = BossEncounterPanel {
        selected: true,
        ..Default::default()
    };
    request(&mut panel, Intent::Catalogue).ok_or("first page")?;
    answer(
        &mut panel,
        Some(16),
        vec![entry("Ahau", 2, 0), entry("A", 1, 1)],
    )?;
    let next = request(&mut panel, Intent::CatalogueNext).ok_or("second page")?;
    assert_eq!(Query::decode(&next.payload).ok_or("query")?.after, 16);
    // A boss chosen on an earlier page stays chosen.
    assert_eq!(panel.fields[0], "oteryn:creature.ahau");
    answer(&mut panel, None, vec![entry("A", 1, 2), entry("B", 3, 1)])?;
    assert_eq!(keys(&panel), [("Ahau", 0), ("A", 2), ("B", 1)]);
    assert_eq!(panel.fields[0], "oteryn:creature.ahau");
    assert!(request(&mut panel, Intent::CatalogueNext).is_none());

    // Reading the list again keeps the bosses on the screen and brings their new kills.
    let again = request(&mut panel, Intent::Catalogue).ok_or("read again")?;
    assert_eq!(Query::decode(&again.payload).ok_or("query")?.after, 0);
    answer(&mut panel, Some(16), vec![entry("Ahau", 2, 7)])?;
    assert_eq!(keys(&panel), [("Ahau", 7), ("A", 2), ("B", 1)]);
    Ok(())
}

#[test]
fn a_tracked_boss_is_selected_once_its_page_is_loaded() -> Result<(), &'static str> {
    let mut panel = BossEncounterPanel {
        selected: true,
        tracker_target: Some("oteryn:boss.b".into()),
        ..Default::default()
    };
    request(&mut panel, Intent::Catalogue).ok_or("first page")?;
    answer(&mut panel, Some(16), vec![entry("A", 1, 1)])?;
    assert_eq!(panel.fields[0], "");
    assert!(panel.focus.is_none());
    request(&mut panel, Intent::CatalogueNext).ok_or("second page")?;
    answer(&mut panel, None, vec![entry("B", 3, 1)])?;
    assert_eq!(panel.fields[0], "oteryn:creature.b");
    assert_eq!(panel.focus.as_deref(), Some("oteryn:creature.b"));
    assert!(panel.tracker_target.is_none());

    panel.tracker_target = Some("oteryn:boss.unknown".into());
    request(&mut panel, Intent::Catalogue).ok_or("read again")?;
    answer(&mut panel, None, vec![entry("A", 1, 1)])?;
    assert!(panel.tracker_target.is_none());
    assert_eq!(
        panel.feedback,
        Some("Tracked boss is absent from the catalogue")
    );
    Ok(())
}

#[test]
fn boss_cooldown_refresh_after_gallery_updates_snapshot_and_clock() -> Result<(), &'static str> {
    let mut panel = BossEncounterPanel {
        selected: true,
        ..Default::default()
    };
    request(&mut panel, Intent::Catalogue).ok_or("gallery request")?;
    assert!(apply_result(
        &mut panel,
        &GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: CommandStatus::Accepted,
            payload: Page {
                next: None,
                points: 0,
                entries: vec![]
            }
            .encode()
            .ok_or("page")?
        }
    ));
    let command = request(&mut panel, Intent::Refresh).ok_or("cooldown request")?;
    assert!(!command.payload.starts_with(b"BCT1"));
    assert!(panel.pending_catalogue.is_none());
    assert!(apply_result(
        &mut panel,
        &GatedCommandResult {
            command_id: 2,
            server_sequence: 2,
            status: CommandStatus::Accepted,
            payload: vec![8, 100]
        }
    ));
    assert!(panel.snapshot.is_some());
    assert!(panel.cooldown_received_at.is_some());
    Ok(())
}

#[test]
fn boss_gallery_cooldown_filter_keeps_room_key_for_admission() -> Result<(), &'static str> {
    assert_gallery_cooldown_room("oteryn:creature.arbaziloth", "oteryn:boss.arbaziloth")
}

#[test]
fn boss_gallery_maps_megalomania_variants_to_the_shared_room() -> Result<(), &'static str> {
    for creature in [
        "oteryn:creature.goshnar_s_megalomania_blue",
        "oteryn:creature.goshnar_s_megalomania_green",
        "oteryn:creature.goshnar_s_megalomania_purple",
    ] {
        assert_gallery_cooldown_room(creature, "oteryn:boss.goshnar_s_megalomania")?;
    }
    Ok(())
}

fn assert_gallery_cooldown_room(creature: &str, room: &str) -> Result<(), &'static str> {
    use oteryn_client_runtime::boss_encounter::{
        BossCooldownEntry, decode_boss_key, encode_bosstiary_list,
    };
    let mut panel = BossEncounterPanel {
        selected: true,
        browser_category: BossCategory::Cooldown,
        ..Default::default()
    };
    let result = |id, payload| GatedCommandResult {
        command_id: id,
        server_sequence: id,
        status: CommandStatus::Accepted,
        payload,
    };
    request(&mut panel, Intent::Catalogue).ok_or("gallery request")?;
    let page = Page {
        next: None,
        points: 0,
        entries: vec![Entry {
            key: creature.into(),
            name: "Arbaziloth".into(),
            category: 2,
            kills: 0,
            thresholds: [5, 20, 60],
            points: [10, 40, 100],
            look: 0,
            object: false,
        }],
    };
    assert!(apply_result(
        &mut panel,
        &result(1, page.encode().ok_or("page")?)
    ));
    request(&mut panel, Intent::Refresh).ok_or("cooldown request")?;
    let payload = encode_bosstiary_list(
        100,
        &[BossCooldownEntry {
            boss_key: room.into(),
            available_at_unix_ms: 200,
        }],
        false,
        &[],
        0,
        false,
    )
    .map_err(|_| "cooldown page")?;
    assert!(apply_result(&mut panel, &result(2, payload)));
    assert_eq!(boss_records(&panel), [creature]);
    assert!(select_boss(&mut panel, true));
    let enter = request(&mut panel, Intent::Enter).ok_or("enter request")?;
    assert_eq!(
        decode_boss_key(&enter.payload)
            .map_err(|_| "enter payload")?
            .boss_key,
        room
    );
    Ok(())
}
