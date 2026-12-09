use super::fixture::{Harness, debug, id};
use super::kill_reward_e2e_fixtures::scenario_thread::run_async;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::{
    DefinitionFamily, DefinitionRevisionRef, ProductionKey, ReferenceDefinitionKind,
    TypedDefinitionRef,
};
use crate::foundation::{GameSessionId, WorldId, owner_timer::SemanticTimeMicros};
use crate::gameplay_transport::connection::UseCommand;
use crate::interaction_chest_use::{entry_chest, with_entry_chest};
use oteryn_protocol_oteryn::refusal_detail::RefusalDetail;
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};

#[test]
fn chest_in_another_world_is_rejected_without_minting() -> TestResult {
    refusal(
        "chest_in_another_world_is_rejected_without_minting",
        Case::WrongWorld,
        UseDisposition::Rejected,
        None,
    )
}

#[test]
fn dead_actor_cannot_claim_chest_reward() -> TestResult {
    refusal(
        "dead_actor_cannot_claim_chest_reward",
        Case::Dead,
        UseDisposition::Rejected,
        None,
    )
}

#[test]
fn active_player_trade_blocks_chest_claim() -> TestResult {
    refusal(
        "active_player_trade_blocks_chest_claim",
        Case::Trade,
        UseDisposition::Rejected,
        None,
    )
}

#[test]
fn distant_chest_returns_too_far_without_floor_detail() -> TestResult {
    refusal(
        "distant_chest_returns_too_far_without_floor_detail",
        Case::Distant,
        UseDisposition::TooFar,
        None,
    )
}

#[test]
fn chest_on_another_floor_returns_direction_to_reach_it() -> TestResult {
    for (offset, detail) in [
        (-1, RefusalDetail::FirstGoUpstairs),
        (1, RefusalDetail::FirstGoDownstairs),
    ] {
        refusal(
            "chest_on_another_floor_returns_direction_to_reach_it",
            Case::Floor(offset),
            UseDisposition::TooFar,
            Some(detail),
        )?;
    }
    Ok(())
}

#[test]
fn removed_chest_placement_returns_nothing_to_use() -> TestResult {
    refusal(
        "removed_chest_placement_returns_nothing_to_use",
        Case::Removed,
        UseDisposition::NothingToUse,
        None,
    )
}

enum Case {
    WrongWorld,
    Dead,
    Trade,
    Distant,
    Floor(i32),
    Removed,
}

fn refusal(
    name: &'static str,
    case: Case,
    disposition: UseDisposition,
    detail: Option<RefusalDetail>,
) -> TestResult {
    run_async(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, "w15b_refusal", false, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        let mut content = with_entry_chest(deps.room.door()).map_err(debug)?;
        for definition in &mut content.definitions {
            if let ReferenceDefinitionKind::RewardClaim(claim) = &mut definition.kind {
                for placement in &mut claim.placements {
                    placement.quest_transition =
                        Some(super::quest_runtime_fixture::TRANSITION.into());
                }
            }
        }
        let placement = content
            .placements
            .first_mut()
            .ok_or("fixture chest placement")?;
        match case {
            Case::WrongWorld => {
                placement.address.world_id = WorldId::decode(&id(99)).map_err(debug)?
            }
            Case::Distant => placement.address.cell.x += 3,
            Case::Floor(offset) => placement.address.cell.z += offset,
            Case::Removed => content.placements.clear(),
            Case::Dead | Case::Trade => {}
        }
        if matches!(case, Case::Trade) {
            // Make the chest mintable if the trade guard lets the command through.
            // The standard seeded backpack uses the canonical ID, so attach the
            // entry fixture's container facts to that ID for this scenario.
            super::item_look_fixtures::seed_main_backpack(&h, &[]).await?;
            let backpack = content
                .definitions
                .iter_mut()
                .find(|definition| {
                    definition.definition.key().as_str() == entry_chest::BACKPACK_ITEM
                })
                .ok_or("fixture backpack definition")?;
            backpack.definition = TypedDefinitionRef::new(
                DefinitionFamily::Item,
                ProductionKey::new("oteryn:item.tibia.i2854")?,
                DefinitionRevisionRef::new("definition-r1")?,
            );
        }
        let mut owner = deps.owner(&h, &authority);
        owner.chest = &content;
        owner.quest_catalogue = Some(super::quest_runtime_fixture::catalogue()?);
        let mut admitted = deps.admitted;
        owner.admit_progression_session(&mut admitted).await;
        owner.admit_quest_session(&admitted).await;
        let session = admitted.game_session_id;
        let fence = owner
            .current_quest_fence(session)
            .await
            .map_err(debug)?
            .ok_or("current quest fence")?;
        deps.initialize(&owner).await;
        {
            let mut runtime = owner.runtime.lock().await;
            runtime
                .initialize_first_entry_position(deps.actor)
                .map_err(debug)?;
            if matches!(case, Case::Dead) {
                let hit = owner
                    .states
                    .spell_states
                    .lock()
                    .await
                    .apply_creature_damage_native(
                        &runtime,
                        deps.actor,
                        session,
                        100_000,
                        SemanticTimeMicros::from_micros(owner.owner_now().get()),
                    )
                    .ok_or("lethal fixture hit")?;
                assert_eq!(hit.damage.health_after, 0);
            }
            if matches!(case, Case::Trade) {
                owner
                    .states
                    .player_trades
                    .seed_offered_for_test(
                        runtime.binding(),
                        session,
                        GameSessionId::decode(&id(84)).map_err(debug)?,
                        id(72),
                    )
                    .ok_or("active trade")?;
            }
        }
        let outcome = owner
            .use_world_object(
                deps.actor,
                UseCommand {
                    game_session_id: session,
                    command_id: 1,
                    item_fence: Some(fence.item_fence()),
                },
                WorldObjectTarget {
                    placement: entry_chest::PLACEMENT.as_bytes().to_vec(),
                    expected_revision: 0,
                },
            )
            .await;
        assert_eq!(
            (outcome.disposition, outcome.refusal_detail),
            (disposition, detail)
        );
        assert_eq!(outcome.reward_granted, None);
        let counts: (i64, i64, i64, i64, i64) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM game_reward_claims),
                    (SELECT count(*) FROM game_reward_claim_mint_receipts),
                    (SELECT count(*) FROM game_reward_claim_mint_reservations),
                    (SELECT count(*) FROM game_character_quest_receipts),
                    (SELECT count(*) FROM game_character_quest_obligations)",
        )
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(counts, (0, 0, 0, 0, 0));
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        eprintln!("POSTGRES_CASE_COMPLETED {name}");
        Ok(())
    })
}
