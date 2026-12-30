//! Fandom Rotten Blood Quest/Spoiler (1107075), paid route.
//! Prepare Premium, level, coins and nearby speakers. Native deaths exercise
//! settlement separately from travel, charge counters and room levers.
use super::fixture::{Harness, debug};
use super::kill_reward_e2e_fixtures::scenario_thread::run_async_with_stack;
use super::soul_war_fixtures::current;
use super::w11_chain::prerequisite;
use super::w11_journey_session as session_fixture;
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::domain::currency::{COIN_STACK_MAXIMUM, Coin};
use oteryn_gameplay_encounters::bosses::endgame_entry::EntryRefusal;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::rotten_blood::{ACCESS_DOOR_TRACK, ACCESS_TRACK};
use oteryn_gameplay_quests::quest::rotten_blood::{ACCESS_PRICE, REQUIRED_LEVEL, RottenBloodBoss};
use std::time::Instant;

#[test]
fn rotten_blood_paid_route_slice() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = run_async_with_stack(256 << 20, async |admin| {
        reset();
        let h = Harness::create_quest_reward(admin, "rotten_paid_slice", true).await?;
        eprintln!("POSTGRES_CASE_STARTED rotten_blood_paid_route_slice db ready");
        let world = super::fixture::fence(1)?.runtime_scope.world_id();
        let (controller, pin) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                world,
                "content-1",
            )?;
        let room = pin.qualified_room().clone();
        let pin = pin.into_channel_pin();
        let deps = Dependencies::with_content_and_capacity(
            pin.clone(),
            room,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
            16,
        )?;
        // Give the player spending money as starting inventory. The access
        // track, the fee burn and every boss credit must come from their owners.
        assert_eq!((REQUIRED_LEVEL, ACCESS_PRICE), (250, 5_000_000));
        let crystal = Coin::Crystal;
        let mut coins = ACCESS_PRICE.div_ceil(crystal.worth());
        let mut stacks = Vec::new();
        while coins > 0 {
            let quantity = coins.min(u64::from(COIN_STACK_MAXIMUM));
            stacks.push((crystal.production_key(), i64::try_from(quantity)?));
            coins -= quantity;
        }
        stacks.extend([
            ("oteryn:item.tibia.i43855", 5),
            ("oteryn:item.tibia.i43854", 5),
        ]);
        super::item_forge_fusion_fixtures::fixture::seed_bank(&h).await?;
        super::item_look_fixtures::seed_main_backpack(&h, &stacks).await?;
        sqlx::query(
            "INSERT INTO game_type2_audit_activation VALUES(1,now()) ON CONFLICT (id) DO NOTHING",
        )
        .execute(&h.pool)
        .await?;
        prepare_current_session(&h).await?;
        super::boss_activity_fixtures::issue_content_and_reset(&h, &pin).await?;
        let premium = super::qengine_endgame_stories_fixtures::current_premium(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut owner = deps.owner(&h, &authority);
        owner.premium_coordinator = Some(&premium);
        let active = controller.active().ok_or("active generation")?;
        owner.active_generation = Some(active);
        {
            let mut runtime = deps.runtime.lock().await;
            runtime.use_classic_creature_deaths().map_err(debug)?;
            active
                .native_gameplay()
                .ok_or("native")?
                .install_companion_policies(&mut runtime)
                .map_err(debug)?;
        }
        let catalogue =
            oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
                .map_err(debug)?;
        owner.quest_catalogue = Some(std::sync::Arc::new(catalogue.catalogue().clone()));
        let mut admitted = deps.admitted;
        owner.admit_premium(super::fixture::id(40), admitted.game_session_id);
        session_fixture::prepare(&deps, &owner, &mut admitted).await?;
        super::qengine_outfit_stories_fixtures::earn_level(
            &owner,
            &admitted,
            &authority,
            REQUIRED_LEVEL,
        )
        .await?;

        let session = admitted.game_session_id;
        let character = current(&owner, session).await?.character_id;
        let first_child = RottenBloodBoss::CHILDREN[0].creature_key();
        assert_eq!(
            prerequisite(&owner, admitted, first_child).await?,
            Err(EntryRefusal::QuestAccess)
        );
        // TibiaWiki Rotten Blood Quest/Spoiler (oldid 1107075), Method.
        let speakers: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../../content/npcs/endgame-speakers.json"
        ))?;
        let speaker = |name: &str| speakers[name].as_str().ok_or("endgame speaker");
        let npcs = super::classic_quests_fixtures::install_npcs(
            &owner,
            &admitted,
            &[
                speaker("torkada")?,
                speaker("bloodshade_sacrifice")?,
                speaker("bloodshade_rotten")?,
                "oteryn:npc.altar",
            ],
            None,
            // The player stands at the west edge, so the speakers stand to the east.
            |i| if i == 3 { (1, 2) } else { (i, 1) },
        )
        .await?;
        session_fixture::converse(
            &mut owner,
            admitted,
            npcs[0],
            30,
            &["hi", "expedition", "mission", "yes", "bye"],
        )
        .await?;
        let blessing = h
            .root
            .read_character_quest_state(&authority, character)
            .await
            .map_err(debug)?;
        assert_eq!(blessing.tracks().get(ACCESS_TRACK), Some(&1));
        assert_eq!(blessing.tracks().get(ACCESS_DOOR_TRACK), Some(&1));
        let npc = npcs[1];
        session_fixture::converse(
            &mut owner,
            admitted,
            npc,
            40,
            &["hi", "quest", "detour", "yes"],
        )
        .await?;
        assert_eq!(
            prerequisite(&owner, admitted, first_child).await?,
            Err(EntryRefusal::QuestAccess)
        );
        let fees = || {
            sqlx::query_scalar::<_, i64>(
                "SELECT burn.fee_gold_units FROM game_rotten_blood_access_fees access
                 JOIN game_item_fee_burns burn ON burn.cause_occurrence_id=access.fee_occurrence
                 WHERE access.character_id=encode($1,'hex')::uuid LIMIT 2",
            )
            .bind(character.as_bytes().as_slice())
            .fetch_all(&h.pool)
        };
        assert!(fees().await?.is_empty());
        session_fixture::converse(&mut owner, admitted, npc, 44, &["yes"]).await?;
        assert_eq!(fees().await?, [i64::try_from(ACCESS_PRICE)?]);

        let paid = h
            .root
            .read_rotten_blood_state(&authority, &h.node, current(&owner, session).await?)
            .await
            .map_err(debug)?;
        assert_eq!(paid.access_stage(), 4);
        session_fixture::converse(&mut owner, admitted, npc, 45, &["bye"]).await?;
        session_fixture::converse(&mut owner, admitted, npcs[2], 50, &["hi", "quest"]).await?;
        let access = h
            .root
            .read_rotten_blood_state(&authority, &h.node, current(&owner, session).await?)
            .await
            .map_err(debug)?;
        assert_eq!(access.access_stage(), 5);
        let outfit = "oteryn:appearance-grant/quest/rotten-blood/decaying-defender-base";
        let outfit_rows = || async {
            sqlx::query_as::<_, (i64, i64)>(
                "SELECT (SELECT count(*) FROM game_account_appearance_unlocks u
                  JOIN game_character_roots c USING(account_id)
                  WHERE c.character_id=encode($1,'hex')::uuid AND u.unlock_key=$2),
                  (SELECT count(*) FROM game_account_appearance_unlock_receipts
                  WHERE granting_character_id=encode($1,'hex')::uuid AND unlock_key=$2)",
            )
            .bind(character.as_bytes().as_slice())
            .bind(outfit)
            .fetch_one(&h.pool)
            .await
        };
        assert_eq!(outfit_rows().await?, (0, 0));
        let offering = || async {
            sqlx::query_as::<_, (i64, i64, i64, i64)>(
                "SELECT coalesce(sum(quantity) FILTER (WHERE definition_production_key='oteryn:item.tibia.i43855'),0)::bigint,
                        coalesce(sum(quantity) FILTER (WHERE definition_production_key='oteryn:item.tibia.i43854'),0)::bigint,
                        coalesce(sum(quantity) FILTER (WHERE definition_production_key='oteryn:item.tibia.i43895'),0)::bigint,
                        (SELECT coalesce(sum(fee_gold_units),0)::bigint FROM game_quest_reward_fees
                         WHERE transition_key='oteryn:quest-reward/rotten-blood/crimson-offering')
                 FROM game_item_instances WHERE lifecycle=1",
            ).fetch_one(&h.pool).await
        };
        let altar = npcs[3];
        let words = ["hi", "kneel", "offer", "yes", "bye"];
        session_fixture::converse(&mut owner, admitted, npcs[2], 52, &["bye"]).await?;
        refused_exchange(&mut owner, admitted, altar, 55).await?;
        assert_eq!(offering().await?, (5, 5, 0, 0));
        let final_key = RottenBloodBoss::Bakragore.creature_key();
        // The suggested order is optional. Each distinct child must count once.
        use RottenBloodBoss::{Chagorz, Ichgahal, Murcion, Vemiath};
        let order = [Murcion, Vemiath, Chagorz, Ichgahal];
        for (index, boss) in order.into_iter().enumerate() {
            assert_eq!(
                prerequisite(&owner, admitted, final_key).await?,
                Err(EntryRefusal::BossChain)
            );
            assert_eq!(
                prerequisite(&owner, admitted, boss.creature_key()).await?,
                Ok(())
            );
            super::creature_death_fixtures::death(
                &owner,
                &admitted,
                boss.creature_key(),
                120 + u64::try_from(index)?,
            )
            .await?;
            assert_eq!(outfit_rows().await?, (0, 0));
            let state = h
                .root
                .read_rotten_blood_state(&authority, &h.node, current(&owner, session).await?)
                .await
                .map_err(debug)?;
            for child in order {
                assert_eq!(state.holds_child(child), order[..=index].contains(&child));
            }
            assert!(!state.completed() && !state.final_taint());
            assert_eq!(state.regular_taints(), u8::try_from(index + 1)?);
        }

        assert_eq!(prerequisite(&owner, admitted, final_key).await?, Ok(()));
        super::creature_death_fixtures::death(&owner, &admitted, final_key, 125).await?;
        let state = h
            .root
            .read_rotten_blood_state(&authority, &h.node, current(&owner, session).await?)
            .await
            .map_err(debug)?;
        assert!(state.final_taint() && state.completed());
        assert_eq!((state.regular_taints(), state.child_flags()), (0, 0));
        assert_eq!(outfit_rows().await?, (1, 1));
        // A second settlement without a new chain must explicitly refuse
        // credit, even if another death reaches the reward consumer.
        assert_eq!(
            prerequisite(&owner, admitted, final_key).await?,
            Err(EntryRefusal::BossChain)
        );
        super::creature_death_fixtures::death(&owner, &admitted, final_key, 126).await?;
        let refused = sqlx::query_scalar::<_, String>(
            "SELECT result->>'refusal' FROM game_character_rotten_blood_receipts
             WHERE character_id=encode($1,'hex')::uuid AND kind=2
             AND result->>'refusal' IS NOT NULL LIMIT 2",
        )
        .bind(character.as_bytes().as_slice())
        .fetch_all(&h.pool)
        .await?;
        assert_eq!(refused, ["ChainIncomplete"]);
        let (tainted, darklight, bags, gold) = offering().await?;
        assert_eq!(gold, 0);
        session_fixture::converse(&mut owner, admitted, altar, 130, &words).await?;
        let exchanged = (tainted - 5, darklight - 5, bags + 1, 50_000_000);
        assert_eq!(offering().await?, exchanged);
        refused_exchange(&mut owner, admitted, altar, 140).await?;
        assert_eq!(offering().await?, exchanged);
        let fresh = session_fixture::relog(&h, &owner, admitted).await?;
        assert_eq!(
            h.root
                .read_rotten_blood_state(&authority, &h.node, fresh)
                .await
                .map_err(debug)?,
            state
        );
        assert_eq!(outfit_rows().await?, (1, 1));
        assert_eq!(fees().await?, [5_000_000]);
        assert_eq!(offering().await?, exchanged);
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    });
    eprintln!(
        "POSTGRES_CASE_COMPLETED rotten_blood_paid_route_slice duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn refused_exchange(
    owner: &mut super::ComposedFreshAdmission<'_, '_, '_>,
    admitted: crate::gameplay_transport::connection::AdmittedSession,
    altar: oteryn_protocol_oteryn::world_spatial_entities::EntityRef,
    first: u64,
) -> TestResult {
    use crate::gameplay_transport::connection::{FreshAdmissionAuthority, UseCommand};
    use oteryn_protocol_oteryn::npc_service::{NpcIntentDisposition, NpcTalkIntent};
    session_fixture::converse(owner, admitted, altar, first, &["hi", "kneel", "offer"]).await?;
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(2))
        .ok_or("Altar clock")?;
    let fence = current(owner, admitted.game_session_id).await?;
    let result = owner
        .npc_talk(
            admitted.runtime_actor.ok_or("Altar actor")?,
            UseCommand {
                game_session_id: admitted.game_session_id,
                command_id: first + 3,
                item_fence: Some(fence.item_fence()),
            },
            NpcTalkIntent {
                npc_actor: altar,
                text: "yes".into(),
            },
        )
        .await;
    assert!(!result.unknown);
    assert_eq!(result.disposition, NpcIntentDisposition::Rejected);
    session_fixture::converse(owner, admitted, altar, first + 4, &["bye"]).await
}
