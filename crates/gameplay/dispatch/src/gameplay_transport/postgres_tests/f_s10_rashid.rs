use super::fixture::debug;
use super::{Dependencies, TestResult};
use crate::content::{NpcDataCatalogue, npc_catalogue_preproduction_limits};
use crate::foundation::{
    MovementFacing, MovementLocalPosition, NpcPlacement, NpcPlacementTable, NpcPlacements,
};
use crate::gameplay_transport::npc_talk::NpcTalkBook;
use oteryn_gameplay_entities::rashid_schedule::{RASHID_NPC_KEY, trade_available};
use oteryn_gameplay_quests::quest::world_callbacks::Position;

// Crystal 201189f8 data-global/scripts/globalevents/spawn/rashid.lua:2-8.
const WEEK: [(u16, u16, i8); 7] = [
    (32207, 31155, 7), // Svargrond
    (32300, 32837, 7), // Liberty Bay
    (32577, 32753, 7), // Port Hope
    (33066, 32879, 6), // Ankrahmun
    (33235, 32483, 7), // Darashia
    (33166, 31810, 6), // Edron
    (32328, 31782, 6), // Carlin
];

#[test]
fn rashid_rolls_over_into_each_donor_trade_location_with_the_same_actor() -> TestResult {
    let deps = Dependencies::new()?;
    let mut runtime = deps.runtime.blocking_lock();
    let (x, y, floor) = WEEK[6];
    let rashid = runtime
        .place_npcs(
            &NpcPlacementTable {
                npcs: vec![NpcPlacements {
                    key: RASHID_NPC_KEY.into(),
                    placements: vec![NpcPlacement {
                        x,
                        y,
                        floor: -floor,
                        direction: MovementFacing::South,
                    }],
                }],
            },
            |_| true,
            true,
        )
        .map_err(debug)?
        .actors[0];
    const DAY_MS: i64 = 86_400_000;
    // The Tibia day starts at the 10:00 CET server save, 09:00 UTC in January 1970.
    const FIRST_MONDAY_SAVE_MS: i64 = 4 * DAY_MS + 9 * 3_600_000;
    for (day, (x, y, floor)) in WEEK.into_iter().enumerate() {
        let now = FIRST_MONDAY_SAVE_MS + i64::try_from(day)? * DAY_MS;
        let previous = runtime.visible_entities().npcs[0].position;
        assert!(!trade_available(RASHID_NPC_KEY, previous, now));
        assert!(runtime.rotate_rashid_at(now).map_err(debug)?);
        let current = runtime.visible_entities().npcs[0];
        assert_eq!(current.actor, rashid, "day {day}");
        assert_eq!(
            current.position,
            MovementLocalPosition {
                x: i32::from(x),
                y: i32::from(y),
                floor: i16::from(floor),
            },
            "day {day}"
        );
        assert!(trade_available(RASHID_NPC_KEY, current.position, now));
        assert!(!runtime.rotate_rashid_at(now + DAY_MS - 1).map_err(debug)?);
    }
    Ok(())
}

#[test]
fn rashid_recognises_the_scripted_quest_once_and_serves_after_reloading() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    // Crystal 201189f8 data-global/npc/rashid.lua:61-229.
    // The fixture drives the seven mission stages, the fenced recognition replay and sales.
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "s10-travelling-trader",
        256 << 20,
        || {
            super::quest_world_callbacks_fixtures::scenario(
                "authored-trader",
                Position {
                    x: 32307,
                    y: 32834,
                    floor: -7,
                },
                false,
            )
        },
    )?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED rashid_recognises_the_scripted_quest_once_and_serves_after_reloading"
    );
    Ok(())
}

#[test]
fn valindara_keeps_the_crystal_voice_assignment_at_live_npc_cadence() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    // Crystal 201189f8 data-global/npc/valindara.lua:31-36 assigns three spoken lines.
    let catalogue = NpcDataCatalogue::load(
        std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
        std::ffi::OsStr::new("world"),
        npc_catalogue_preproduction_limits(),
    )
    .map_err(debug)?;
    let model = catalogue.service_model_for_project().map_err(debug)?;
    let mut book = NpcTalkBook::from_model(&model);
    book.bind_source_voices(&catalogue, &model, |text| {
        crate::chat::ChatText::parse(text)
            .ok()
            .map(|text| text.as_str().to_owned())
    })
    .map_err(debug)?;
    let npc = "oteryn:npc.valindara";
    let lines = &book
        .source_voices()
        .get(npc)
        .ok_or("Valindara's live voice profile")?
        .lines;
    assert_eq!(
        lines
            .iter()
            .map(|line| line.text.as_str())
            .collect::<Vec<_>>(),
        [
            "I'm eager for a bath in the lake.",
            "I'm interested in shiny precious things, if you have some.",
            "No, you can't have this cloak.",
        ],
    );
    // Check the exact speaker actor and membership in the profile at real cadence.
    super::nx4_npc_presence_fixtures::source_voice_case(npc, "Valindara", "")?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED valindara_keeps_the_crystal_voice_assignment_at_live_npc_cadence"
    );
    Ok(())
}
