//! Fandom Rotten Blood Quest/Spoiler (1107075), paid route.
//! Prepare Premium, level, coins and nearby speakers. Native deaths exercise
//! settlement separately from charge counters and room levers.
use super::classic_quest_native_fixtures::expect_step;
use super::fixture::{Harness, debug};
use super::kill_reward_e2e_fixtures::scenario_thread::run_async_with_stack;
use super::l6_paradox_native_fixtures::at;
use super::quest_world_callbacks_fixtures::local;
use super::soul_war_fixtures::current;
use super::w11_chain::prerequisite;
use super::w11_journey_session as session_fixture;
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::content::{NativeEntryStart, channel_content_pin::ChannelContentPin};
use crate::domain::currency::{COIN_STACK_MAXIMUM, Coin};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use oteryn_gameplay_encounters::bosses::endgame_entry::EntryRefusal;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::rotten_blood::{ACCESS_DOOR_TRACK, ACCESS_TRACK};
use oteryn_gameplay_quests::quest::rotten_blood::{ACCESS_PRICE, REQUIRED_LEVEL, RottenBloodBoss};
use oteryn_gameplay_quests::quest::world_callbacks::{self, Position};
use oteryn_protocol_oteryn::world_spatial::{
    CAPABILITY_DIAGONAL_MOVEMENT_V1, CAPABILITY_PACED_MOVEMENT_V1,
    StepDirection::{East, West},
    StepDisposition::Moved,
};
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
        let world_id = super::fixture::fence(1)?.runtime_scope.world_id();
        let (controller, activated) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                world_id,
                "content-1",
            )?;
        let active = controller.active().ok_or("active generation")?;
        let native = active.native_gameplay().ok_or("native generation")?;
        let callbacks = world_callbacks::load()?;
        let route = |suffix: &str| -> TestResult<(Position, Position)> {
            let row = callbacks
                .iter()
                .find(|row| {
                    row.quest == oteryn_gameplay_quests::quest::rotten_blood::QUEST
                        && row.key.ends_with(suffix)
                })
                .ok_or("Rotten Blood STEP")?;
            Ok((
                row.selector.position.ok_or("source")?,
                row.teleport.ok_or("destination")?,
            ))
        };
        let (pool, vestibule) = route("/rotten-blood-entrance")?;
        let (portal, outside) = route("/rotten-blood-outside")?;
        let approach = Position {
            x: pool.x + 1,
            ..pool
        };
        let world = super::qc_pinned_world::world_near(
            native,
            &[pool, vestibule, portal, outside].map(|pos| (pos.x, pos.y)),
        )?;
        let cells = world
            .movement_cells(activated.qualified_room().movement_cells())
            .map_err(debug)?;
        let frame = activated.frame_binding().digest();
        let start = local(approach);
        let identity = active.identity();
        let revision = world.map_revision_digest();
        let pin = ChannelContentPin::from_activation(
            world_id,
            1,
            identity.server_artifact_digest(),
            identity.client_artifact_digest(),
            frame,
            revision,
            (start.x, start.y, start.floor),
        );
        let room = activated
            .qualified_room()
            .bundle_view(
                cells,
                frame,
                revision,
                NativeEntryStart {
                    x: start.x,
                    y: start.y,
                    floor: start.floor,
                },
            )
            .ok_or("Rotten Blood bundle room")?;
        let mut deps = Dependencies::with_content_and_capacity(
            pin.clone(),
            room.clone(),
            crate::spell::cast::v1_spell_book().map_err(debug)?,
            16,
        )?;
        deps.combat_room = Some(room);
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
        super::item_look_fixtures::seed_main_backpack(&h, &stacks).await?;
        sqlx::query(
            "INSERT INTO game_type2_audit_activation VALUES(1,now()) ON CONFLICT (id) DO NOTHING",
        )
        .execute(&h.pool)
        .await?;
        let fresh = prepare_current_session(&h).await?;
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
        let fence = current(&owner, session).await?;
        let character = fence.character_id;
        admitted.item_fence = Some(fence.item_fence());
        h.root
            .initialize_admission_equipment(
                &authority,
                &h.node,
                &fence.item_fence(),
                identity.server_artifact_digest(),
                fresh.operation(),
            )
            .await
            .map_err(debug)?;
        admitted.continuity.selected_capabilities =
            crate::gameplay_transport::capabilities::SelectedCapabilities::select(
                owner.offered_capabilities(),
                &[
                    4,
                    6,
                    11,
                    CAPABILITY_PACED_MOVEMENT_V1,
                    15,
                    18,
                    CAPABILITY_DIAGONAL_MOVEMENT_V1,
                ],
            )
            .ok_or("Rotten Blood movement and use capabilities")?;
        assert_eq!(at(&owner, &admitted).await?, approach);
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
        let npcs = super::classic_quests_fixtures::install_positions(
            &owner,
            &admitted,
            [
                speaker("torkada")?,
                speaker("bloodshade_sacrifice")?,
                speaker("bloodshade_rotten")?,
            ],
            [
                Position {
                    x: approach.x + 1,
                    y: approach.y - 1,
                    ..approach
                },
                Position {
                    x: approach.x + 1,
                    ..approach
                },
                Position {
                    x: vestibule.x - 1,
                    ..vestibule
                },
            ],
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
        admitted.item_fence = Some(current(&owner, session).await?.item_fence());
        expect_step(&mut owner, &mut admitted, West, Moved).await?;
        assert_eq!(at(&owner, &admitted).await?, vestibule);
        session_fixture::converse(&mut owner, admitted, npcs[2], 50, &["hi", "quest"]).await?;
        let access = h
            .root
            .read_rotten_blood_state(&authority, &h.node, current(&owner, session).await?)
            .await
            .map_err(debug)?;
        assert_eq!(access.access_stage(), 5);
        // Approach the internal teleporter on the committed source map.
        super::explorer_society_journey_fixtures::relocate(
            &owner,
            &admitted,
            Position {
                x: portal.x - 1,
                ..portal
            },
        )
        .await?;
        admitted.item_fence = Some(current(&owner, session).await?.item_fence());
        expect_step(&mut owner, &mut admitted, East, Moved).await?;
        assert_eq!(at(&owner, &admitted).await?, outside);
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
