//! Yalaharian Outfits begins on In Service of Yalahar's questline. The sewer
//! drain counts once, and one repair of four keeps mission one open before
//! either base outfit or crest exchange.
use super::classic_quests_fixtures::{install_positions, progress, talk};
use super::fixture::{Harness, debug, id};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::{ChannelContentPin, WorldId};
use crate::gameplay_transport::{
    connection::FreshAdmissionAuthority,
    spell_premium_coordinator::{SpellPremiumCoordinator, purchase_fixture},
};
use crate::map::overlay::TilePos;
use oteryn_gameplay_quests::quest::{
    npc_rules::{NpcRuleCatalog, NpcRuleEffect},
    reward_callbacks,
    world_callbacks::Position,
};
use oteryn_protocol_oteryn::world_object::UseDisposition;
use std::time::Instant;

const NAME: &str = "yalaharian_outfits_sewer_slice";

#[test]
fn yalaharian_outfits_sewer_slice() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_async_with_stack(
        256 << 20,
        async |admin| {
            let h = Harness::create_with_admission_seed(admin, NAME, true, false).await?;
            eprintln!("POSTGRES_CASE_STARTED {NAME}");
            let result = scenario(&h).await;
            h.cleanup().await?;
            result
        },
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED {NAME} duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

fn tile(pos: Position) -> TilePos {
    TilePos {
        x: pos.x,
        y: pos.y,
        floor: pos.floor,
    }
}

async fn scenario(h: &Harness) -> TestResult {
    let repair = super::quest_world_callbacks_fixtures::callback("l6/yalahar-sewer-drain")?;
    let tool = repair.item_on_target.as_ref().ok_or("crowbar")?;
    let lowered = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
        .map_err(debug)?;
    let rewards = reward_callbacks::offered_rows(lowered.catalogue())?;
    let base = rewards
        .iter()
        .find(|r| r.key == "oteryn:quest-reward/l1-yalaharian-base-palimuth")
        .ok_or("base outfit")?;
    assert_eq!(base.quest, repair.quest);
    let npc = base.npc.as_str();
    let line = &base
        .storage
        .iter()
        .find(|s| s.track.ends_with("/questline"))
        .ok_or("outfit progress")?
        .track;
    let mission = &repair
        .storage
        .iter()
        .find(|s| s.increment)
        .ok_or("mission counter")?
        .track;
    let pipe = &repair
        .storage
        .iter()
        .find(|s| !s.increment)
        .ok_or("pipe flag")?
        .track;
    let rules = NpcRuleCatalog::runtime()
        .map_err(debug)?
        .program(&base.quest)
        .ok_or("Yalahar dialogue")?;
    let mark = rules
        .document
        .rules
        .iter()
        .filter(|r| r.npc == npc)
        .flat_map(|r| &r.effects)
        .find_map(|e| match e {
            NpcRuleEffect::MapMark { position, text, .. } if text == "Sewer Problem 3" => {
                Some(position)
            }
            _ => None,
        })
        .ok_or("Palimuth's drain mark")?;
    let drain = Position {
        x: mark.x.try_into()?,
        y: mark.y.try_into()?,
        floor: mark.floor.try_into()?,
    };
    let placement = super::npc_placement_fixtures::published(npc)?.ok_or("Palimuth placement")?;
    let cell = &placement["cell"];
    let contact = Position {
        x: u16::try_from(cell["x"].as_u64().ok_or("x")?)?,
        y: u16::try_from(cell["y"].as_u64().ok_or("y")?)?,
        floor: -i8::try_from(cell["floor"].as_u64().ok_or("floor")?)?,
    };
    let start = Position {
        y: contact.y + 2,
        ..contact
    };
    // Prepare Premium, level 80 and one bought crowbar. Only relocate between
    // the published contact and his sewer marker. All progress comes from play.
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, activated) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("generation")?;
    let map = super::source_world_crop::compile_regions(
        TilePos {
            x: contact.x - 1,
            y: contact.y - 1,
            floor: drain.floor,
        },
        TilePos {
            x: drain.x + 1,
            y: drain.y + 1,
            floor: contact.floor,
        },
        tile(start),
        generation.native_gameplay().ok_or("native")?,
        |d| {
            [contact, start, drain]
                .iter()
                .any(|p| (p.x, p.y, p.floor) == (d.x, d.y, d.floor))
        },
    )?;
    let cells = map
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = map.frame_binding_digest(world_id);
    let entry = (
        i32::from(start.x),
        i32::from(start.y),
        -i16::from(start.floor),
    );
    let room = activated
        .qualified_room()
        .bundle_view(
            cells.clone(),
            frame,
            map.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: entry.0,
                y: entry.1,
                floor: entry.2,
            },
        )
        .ok_or("bundle room")?;
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame,
        map.map_revision_digest(),
        entry,
    );
    let deps = Dependencies::with_content_and_capacity(
        pin,
        crate::content::qualify_native_entry_room(world_id).map_err(debug)?,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        8,
    )?;
    let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
    h.root
        .latch_premium_activation(
            &activation.activation_id,
            activation.switch_over_us,
            activation.switch_over_us + 60_000_000,
        )
        .await?;
    let premium = SpellPremiumCoordinator::new(
        consumer,
        Some(clock),
        Some(activation),
        Some(h.root.clone()),
    );
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.rooms = crate::gameplay_transport::SeamRooms::new(Some(&room), Some(&room));
    owner.quest_catalogue = Some(std::sync::Arc::new(lowered.catalogue().clone()));
    let mut admitted = deps.admitted;
    owner.premium_coordinator = Some(&premium);
    owner.admit_premium(id(40), admitted.game_session_id);
    assert!(
        owner
            .session_premium_gate(admitted.game_session_id)
            .await
            .premium_current()
    );
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(generation.identity().server_artifact_digest().as_slice())
        .bind(generation.identity().client_artifact_digest().as_slice())
        .bind(frame.as_slice()).execute(&h.pool).await?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("fence")?;
    let fresh = super::fresh_fixture::fresh::Source::new(0)?.request()?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence.item_fence(),
            generation.identity().server_artifact_digest(),
            fresh.operation(),
        )
        .await
        .map_err(debug)?;
    let items = &[(tool.item.as_str(), i64::from(tool.count))];
    super::item_look_fixtures::seed_main_backpack(h, items).await?;
    super::qengine_outfit_stories_fixtures::seed_production_progression_context(
        h,
        &owner,
        admitted.game_session_id,
    )
    .await?;
    super::w11_journey_session::prepare(&deps, &owner, &mut admitted).await?;
    // Wire capabilities from support/classic_quest_native_fixtures.rs:903-918.
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[
                4,
                6,
                11,
                oteryn_protocol_oteryn::world_spatial::CAPABILITY_PACED_MOVEMENT_V1,
                15,
                18,
                oteryn_protocol_oteryn::world_spatial::CAPABILITY_DIAGONAL_MOVEMENT_V1,
            ],
        )
        .ok_or("quest capabilities")?;
    super::qengine_outfit_stories_fixtures::earn_level(&owner, &admitted, &authority, 80).await?;
    let [palimuth] = install_positions(&owner, &admitted, [npc], [contact]).await?;
    assert_eq!(progress(&owner, &admitted, &authority, line).await?, 0);
    talk(&mut owner, &admitted, palimuth, 100, "hi").await?;
    for (id, word, stage) in [(101, "mission", 3), (102, "yes", 4), (103, "mission", 5)] {
        let reply = talk(&mut owner, &admitted, palimuth, id, word).await?;
        assert!(!reply.is_empty());
        assert_eq!(progress(&owner, &admitted, &authority, line).await?, stage);
    }
    assert_eq!(progress(&owner, &admitted, &authority, mission).await?, 1);
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let approach = Position {
        y: drain.y - 1,
        ..drain
    };
    super::l6_native_signs_fixtures::relocate(&owner, actor, admitted.game_session_id, approach)
        .await?;
    let object = map
        .base()
        .tile(drain.x, drain.y, drain.floor)
        .ok_or("drain tile")?;
    assert_eq!(object.depths(), &[0, 0]);
    // Crystal startup/tables/item.lua:4266-4269 binds marker three to UID 3072.
    let native = repair.selector.native.as_ref().ok_or("drain binding")?;
    assert_eq!(repair.selector.unique, Some(3072));
    assert!(pipe.ends_with("/sewer_pipe02"));
    assert_eq!(native.position, drain);
    assert_eq!(object.appearance(native.ordinal), Some(native.appearance));
    let crowbar = tool
        .item
        .strip_prefix("oteryn:item.tibia.i")
        .ok_or("tool key")?
        .parse()?;
    // Crystal register_actions.lua:901-920 counts the drain once.
    for expected in [UseDisposition::Committed, UseDisposition::Rejected] {
        assert_eq!(
            super::classic_quest_native_fixtures::use_tool(
                &mut owner,
                &mut admitted,
                crowbar,
                drain,
                native.ordinal,
                0
            )
            .await?,
            expected
        );
        assert_eq!(progress(&owner, &admitted, &authority, pipe).await?, 1);
        assert_eq!(progress(&owner, &admitted, &authority, mission).await?, 2);
    }
    // One of four repairs does not satisfy Palimuth.
    super::l6_native_signs_fixtures::relocate(&owner, actor, admitted.game_session_id, start)
        .await?;
    for (id, word) in (104..).zip(["hi", "mission", "yes", "addon", "yes"]) {
        talk(&mut owner, &admitted, palimuth, id, word).await?;
        assert_eq!(progress(&owner, &admitted, &authority, line).await?, 5);
    }
    let grants: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_account_appearance_unlock_receipts
         WHERE granting_character_id=encode($1,'hex')::uuid",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(grants, 0);
    let achievements: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_account_achievements
         WHERE achievement_key IN ('oteryn:achievement/yalahari_of_wisdom','oteryn:achievement/yalahari_of_power')",
    ).fetch_one(&h.pool).await?;
    assert_eq!(achievements, 0);
    Ok(())
}
