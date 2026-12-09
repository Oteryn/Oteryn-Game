use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::{NpcDataCatalogue, npc_catalogue_preproduction_limits};
use crate::foundation::{
    MovementFacing, MovementLocalPosition, NpcPlacement, NpcPlacementTable, NpcPlacements,
};
use crate::gameplay_transport::npc_talk::NpcTalkBook;
use oteryn_gameplay_entities::rashid_schedule::{RASHID_NPC_KEY, trade_available};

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
    const FIRST_MONDAY_MS: i64 = 4 * DAY_MS;
    for (day, (x, y, floor)) in WEEK.into_iter().enumerate() {
        let now = FIRST_MONDAY_MS + i64::try_from(day)? * DAY_MS;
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
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| travelling_trader().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "S10 Travelling Trader thread panicked")??;
    eprintln!(
        "POSTGRES_CASE_COMPLETED rashid_recognises_the_scripted_quest_once_and_serves_after_reloading"
    );
    Ok(())
}

fn travelling_trader() -> TestResult {
    use crate::content::NativeEntryStart;
    use crate::foundation::{ChannelContentPin, WorldId};
    use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
    use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
    use crate::gameplay_transport::spell_premium_coordinator::purchase_fixture;
    use oteryn_gameplay_quests::quest::loader::load_embedded_quest_state;
    use std::sync::Arc;

    run(async |admin| {
        super::reset();
        let h = Harness::create_with_admission_seed(admin, "f_s10_travelling_trader", false, false)
            .await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                world,
                "content-1",
            )?;
        let generation = controller.active().ok_or("active Trader content")?;
        let native = generation
            .native_gameplay()
            .ok_or("native Trader content")?;
        let map = super::questpc8_trader::world()?;
        let (x, y, floor) = (32306, 32834, 7);
        let room = pin
            .qualified_room()
            .bundle_view(
                map.movement_cells(pin.qualified_room().movement_cells())
                    .map_err(debug)?,
                pin.frame_binding().digest(),
                map.map_revision_digest(),
                NativeEntryStart { x, y, floor },
            )
            .ok_or("Travelling Trader bundle room")?;
        let deps = Dependencies::with_content_and_capacity(
            ChannelContentPin::from_activation(
                world,
                pin.activation_sequence(),
                pin.identity().server_artifact_digest(),
                pin.identity().client_artifact_digest(),
                pin.frame_binding().digest(),
                map.map_revision_digest(),
                (x, y, floor),
            ),
            pin.qualified_room().clone(),
            crate::spell::cast::v1_spell_book().map_err(debug)?,
            7,
        )?;
        let (premium, _) = purchase_fixture::expiring_travel(id(40), &h.root).await?;
        let mut owner = deps.owner(&h, &authority);
        owner.premium_coordinator = Some(&premium);
        owner.active_generation = Some(generation);
        owner.movement_cells = room.movement_cells().into();
        owner.rooms = crate::gameplay_transport::SeamRooms::new(None, Some(&room));
        let quests = load_embedded_quest_state("content-1").map_err(debug)?;
        owner.quest_catalogue = Some(Arc::new(quests.catalogue().clone()));
        {
            let mut runtime = deps.runtime.lock().await;
            runtime.use_classic_creature_deaths().map_err(debug)?;
            runtime
                .initialize_first_entry_position(deps.actor)
                .map_err(debug)?;
        }
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        let fence = owner
            .current_quest_fence_durable(admitted.game_session_id)
            .await
            .map_err(debug)?
            .ok_or("Travelling Trader lease")?
            .item_fence();
        admitted.item_fence = Some(fence);
        super::tutorial_vitals_fixture::publish_native_activation(&h, &pin).await?;
        let fresh = super::fresh_fixture::fresh::Source::new(0)?.request()?;
        h.root
            .initialize_admission_equipment(
                &authority,
                &h.node,
                &fence,
                generation.identity().server_artifact_digest(),
                fresh.operation(),
            )
            .await
            .map_err(debug)?;
        let backpack = crate::durability::starter_grant::StarterTemplate {
            definition: crate::durability::item_mint::TypedDefinitionRef {
                family: "Item".into(),
                production_key: "oteryn:item.tibia.i2854".into(),
                revision_ref: "definition-r1".into(),
            },
            ..crate::durability::starter_grant::StarterTemplate::main()
        };
        h.root
            .grant_starter_items(
                &authority,
                &h.node,
                &fence,
                &NativeItemWeights(native),
                &backpack,
            )
            .await
            .map_err(debug)?;
        owner.admit_progression_session(&mut admitted).await;
        deps.initialize(&owner).await;
        owner.admit_quest_session(&admitted).await;
        Box::pin(super::questpc8_trader::exercise(
            &mut owner,
            &mut admitted,
            &h,
        ))
        .await?;
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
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

// The qualification clock is process-wide. Each child gets its own monotonic clock anchor.
#[cfg(feature = "qualification-clock")]
#[test]
fn rashid_services_the_authored_bandana_offer_at_every_weekday_location() -> TestResult {
    use std::io::Write;

    const NAME: &str = "rashid_services_the_authored_bandana_offer_at_every_weekday_location";
    const CHILD_DAY: &str = "OTERYN_F_S10_RASHID_CHILD_DAY";
    const DAY_MS: i64 = 86_400_000;
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    if let Ok(day) = std::env::var(CHILD_DAY) {
        let day: usize = day.parse()?;
        let now = i64::try_from(crate::world_clock::now_utc_ms().ok_or("world clock")?)?;
        let placement = oteryn_gameplay_entities::rashid_schedule::destination_at(now).placement;
        // Crystal 201189f8 data-global/scripts/globalevents/spawn/rashid.lua:2-8.
        let (x, y, floor) = WEEK[day];
        assert_eq!((placement.x, placement.y, placement.floor), (x, y, -floor));
        return std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(|| {
                super::npc_shop_fixtures::run_shop_scenario(true).map_err(|error| error.to_string())
            })?
            .join()
            .map_err(|_| "Rashid weekday shop thread panicked")?
            .map_err(Into::into);
    }

    let wall = crate::gameplay_transport::npc_trade_command::unix_ms_now();
    let weekday = (wall.div_euclid(DAY_MS) + 3).rem_euclid(7);
    let monday_noon_offset = (7 - weekday) * DAY_MS + DAY_MS / 2 - wall.rem_euclid(DAY_MS);
    let (_, module) = module_path!().split_once("::").ok_or("test module")?;
    let test = format!("{module}::{NAME}");
    let clock = std::env::temp_dir().join(format!("f-s10-rashid-{}-{wall}", std::process::id()));
    let mut offset = std::fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&clock)?;
    let result = (|| -> TestResult {
        for (day, _) in WEEK.iter().enumerate() {
            offset.set_len(0)?;
            use std::io::Seek;
            offset.rewind()?;
            write!(
                offset,
                "{}",
                monday_noon_offset + i64::try_from(day)? * DAY_MS
            )?;
            let status = std::process::Command::new(std::env::current_exe()?)
                .args(["--exact", &test, "--nocapture"])
                .env(CHILD_DAY, day.to_string())
                .env("OTERYN_QUALIFICATION_CLOCK_FILE", &clock)
                .status()?;
            assert!(
                status.success(),
                "Rashid shop failed on weekday {day}: {status}"
            );
        }
        Ok(())
    })();
    drop(offset);
    let cleanup = std::fs::remove_file(clock).map_err(Into::into);
    result.and(cleanup)?;
    eprintln!("POSTGRES_CASE_COMPLETED {NAME}");
    Ok(())
}
