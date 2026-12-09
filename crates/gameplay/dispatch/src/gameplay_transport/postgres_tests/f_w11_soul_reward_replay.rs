use super::boss_encounter_fixtures::exchange_kind;
use super::fixture::{Harness, debug};
use super::house_transfer_fixtures::{RecoverySource, prepare_owned_session, resume_same_session};
use super::soul_war_fixtures::{command, current, kill};
use super::{TestResult, reset};
use crate::durability::quest_state::soul_war::{SOUL_WAR_REWARD_CLAIM, SoulWarCommand};
use crate::foundation::MovementLocalPosition;
use crate::gameplay_transport::SeamRooms;
use crate::gameplay_transport::connection::{ControlLossResult, FreshAdmissionAuthority};
use crate::map::overlay::TilePos;
use crate::map::view::{EntrySource, MapFacts, compose_tile};
use oteryn_protocol_oteryn::CommandStatus;
use oteryn_protocol_oteryn::world_object::{
    UseDisposition, WorldObjectTarget, decode_use_result, encode_use_intent,
};
use std::time::Duration;

#[test]
fn f_w11_soul_war_chest_replays_after_reconnect_without_minting_again() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async |admin| {
        reset();
        // Crystal 201189f8 data-global/scripts/quests/soul_war/action-reward_soul_war.lua:4-28.
        let chest = TilePos {
            x: 33620,
            y: 31400,
            floor: -10,
        };
        let (scene, world, entry_pin) =
            super::srx3_soul_war_world_fixture_fixtures::source_world_with_bundle(
                MovementLocalPosition {
                    x: i32::from(chest.x) - 1,
                    y: i32::from(chest.y),
                    floor: -i16::from(chest.floor),
                },
            )?;
        let deps = scene.dependencies()?;
        let h =
            Harness::create_with_admission_seed(admin, "f_w11_soul_reward_replay", false, false)
                .await?;
        let evidence = RecoverySource::start(&h).await?;
        prepare_owned_session(&h).await?;
        super::item_look_fixtures::seed_main_backpack(&h, &[]).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut owner = deps.owner(&h, &authority);
        owner.evidence = &evidence.evidence;
        owner.active_generation = scene.controller.active();
        owner.rooms = SeamRooms::new(None, Some(&scene.room));
        let catalogue =
            oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
                .map_err(debug)?;
        owner.quest_catalogue = Some(std::sync::Arc::new(catalogue.catalogue().clone()));
        super::boss_activity_fixtures::issue_content_and_reset_with_runtime_pin(
            &h,
            &entry_pin,
            &scene.pin,
            world.map_revision(),
        )
        .await?;
        let supported = [4, 6, 7, 10, 11, 12, 15, 17, 18, 23, 30, 92, 117, 385];
        let mut admitted = deps.admitted;
        admitted.continuity.selected_capabilities =
            crate::gameplay_transport::connection::fresh_capability_selection(&owner, &supported)
                .await
                .ok_or("live chest capabilities")?;
        super::srx3_activity_source_fixture::prepare_player(&h, &owner, &mut admitted, 1999)
            .await?;
        owner.admit_quest_session(&admitted).await;
        let session = admitted.game_session_id;
        assert_eq!(
            command(&owner, session, 100, SoulWarCommand::Start)
                .await?
                .result,
            Ok(())
        );
        // Reuse the captured-death fixture to earn the prerequisite entitlement.
        // The live chest interaction and replacement connection are the paths under test.
        for (occurrence, boss) in (120..).zip([
            "oteryn:creature.goshnar_s_malice",
            "oteryn:creature.goshnar_s_greed",
            "oteryn:creature.goshnar_s_spite",
            "oteryn:creature.goshnar_s_cruelty",
            "oteryn:creature.goshnar_s_hatred",
            "oteryn:creature.goshnar_s_megalomania_green",
        ]) {
            kill(&owner, &h.pool, session, occurrence, boss, true).await?;
        }
        let fence = current(&owner, session).await?;
        let pending = h
            .root
            .pending_soul_war_reward(owner.character, fence.character_id)
            .await?
            .ok_or("earned chest entitlement")?;
        admitted.item_fence = Some(fence.item_fence());
        owner
            .activity_runtimes
            .remember(admitted)
            .map_err(|_| "current chest connection")?;
        let using = {
            let map = owner.bundle_map().ok_or("published reward map")?;
            let tile = compose_tile(&map.overlay, &map.facts, chest)
                .map_err(debug)?
                .ok_or("published Soul War chest tile")?;
            let placement_key = tile
                .entries
                .iter()
                .find_map(|entry| match entry.source {
                    EntrySource::Base {
                        ordinal: 1,
                        placement_key,
                        ..
                    } if entry.facts.appearance_id == 15487 => Some(placement_key),
                    _ => None,
                })
                .ok_or("the actual chest object")?;
            let mut placement = map.overlay.base().digest().to_vec();
            placement.extend_from_slice(&placement_key.to_be_bytes());
            encode_use_intent(&WorldObjectTarget {
                placement,
                expected_revision: map.facts.object_revision(placement_key),
            })
            .map_err(debug)?
        };
        let id = admitted.continuity.next_command_id;
        let (status, first) = exchange_kind(&owner, &mut admitted, id, 2, &using).await?;
        assert_eq!(status, CommandStatus::Accepted);
        assert_eq!(decode_use_result(&first), Ok(UseDisposition::Committed));
        assert_eq!(
            owner.lose_control(admitted, Duration::ZERO, None).await,
            ControlLossResult::Recorded
        );

        let token = RecoverySource::token(207)?;
        let mut resumed = resume_same_session(&owner, session, &token, 207, &supported).await?;
        assert_eq!(resumed.game_session_id, session);
        assert_eq!(
            resumed.continuity.connection_generation,
            admitted.continuity.connection_generation + 1
        );
        let retry = exchange_kind(&owner, &mut resumed, id, 2, &using).await?;
        assert_eq!(retry, (CommandStatus::DuplicateReplay, first));
        let next = resumed.continuity.next_command_id;
        let (_, extra) = exchange_kind(&owner, &mut resumed, next, 2, &using).await?;
        assert_eq!(decode_use_result(&extra), Ok(UseDisposition::Rejected));

        let item = format!("oteryn:item.tibia.i{}", pending.item_source_id);
        let rows: (i64, i64, i64) = sqlx::query_as(
            "SELECT
               (SELECT count(*) FROM game_reward_claim_mint_receipts
                WHERE character_id=encode($1,'hex')::uuid AND claim_production_key=$2),
               (SELECT count(*) FROM game_item_container_entries e JOIN game_item_instances i USING(item_instance_id)
                WHERE e.character_id=encode($1,'hex')::uuid AND i.definition_production_key=$3),
               (SELECT count(*) FROM game_character_soul_war_reward_entitlements
                WHERE character_id=encode($1,'hex')::uuid AND state='DELIVERED')",
        ).bind(fence.character_id.as_bytes().as_slice()).bind(SOUL_WAR_REWARD_CLAIM).bind(item)
            .fetch_one(&h.pool).await?;
        assert_eq!(rows, (1, 1, 1));
        eprintln!(
            "POSTGRES_CASE_COMPLETED f_w11_soul_war_chest_replays_after_reconnect_without_minting_again"
        );
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}
