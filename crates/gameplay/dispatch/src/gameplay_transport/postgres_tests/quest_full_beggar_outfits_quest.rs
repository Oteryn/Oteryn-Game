//! Hugo and Simon share one fresh character with the Hero Cave chest.
//! Compact contact tiles replace travel. Only the timers are aged, after early refusal.
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult,
    classic_quests_fixtures::install,
    fixture::{Harness, debug, id, run},
    prepare_current_session,
    qengine_outfit_stories_fixtures::{
        commit_fixture, quantity, select_outfit_capabilities, supply,
    },
    qengine_rewards_fixtures::{counts, wire_conversation, wire_reward},
    quest_catalogue_chests_fixtures::{CatalogueChest, cases, catalogue_source_worlds},
    quest_world_callbacks_fixtures::local,
};
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1};
use crate::gameplay_transport::{
    connection::{FirstEntryOutcome, FreshAdmissionAuthority, UseCommand},
    spell_premium_coordinator::{SpellPremiumCoordinator, purchase_fixture},
};
use oteryn_gameplay_quests::quest::{
    QuestComparison, QuestEffect, QuestEffectKind, QuestTransition, loader,
    reward_callbacks::{self, ItemAmount, RewardCallback, StateCondition},
    world_callbacks::Position,
};
use oteryn_protocol_oteryn::{
    npc_service::NpcIntentDisposition,
    world_object::{UseDisposition, WorldObjectTarget},
};
use std::time::Instant;

#[test]
fn beggar_outfits_journey() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "beggar-outfits",
        256 << 20,
        scenario,
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED beggar-outfits duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

fn scenario() -> TestResult {
    let callbacks = reward_callbacks::load()?;
    let staff = step(&callbacks, "staff")?;
    let chest = cases()?
        .into_iter()
        .find(|case| case.claim.ends_with(".simon_the_beggars_favorite_staff"))
        .ok_or("staff chest")?;
    assert_eq!(chest.root, staff.take[0].item);
    assert_eq!(chest.quantity, 1);
    let (x, y, floor) = chest.position;
    let trigger = Position { x: x - 1, y, floor };
    let world = catalogue_source_worlds(
        std::slice::from_ref(&chest),
        &[],
        &[
            Position {
                x: x - 1,
                y: y + 1,
                floor,
            },
            Position { x, y: y + 1, floor },
        ],
        false,
    )?;
    let mut catalogue = loader::load_embedded_quest_state("content-1")
        .map_err(debug)?
        .catalogue()
        .clone();
    for suffix in ["base", "beard"] {
        let reward = step(&callbacks, suffix)?;
        let op = &reward.state_ops[0];
        let StateCondition::ElapsedAtLeast { seconds } = op.from else {
            return Err("missing wait".into());
        };
        catalogue = catalogue
            .with_fixture_transition(QuestTransition {
                key: format!("oteryn:quest-transition/beggar-age-{suffix}"),
                quest: reward.quest.clone(),
                world_change: None,
                completes: false,
                experience: None,
                effects: vec![QuestEffect {
                    track: op.track.clone(),
                    from: QuestComparison::Gt(i64::from(seconds)),
                    effect: QuestEffectKind::Add(-i64::from(seconds)),
                }],
            })
            .map_err(debug)?;
    }
    for female in [true, false] {
        run(async |admin| {
            let h = Harness::create_quest_reward(admin, "beggar_outfits", female).await?;
            {
                prepare_current_session(&h).await?;
                let seal = h.recovery.seal_current().map_err(debug)?;
                let authority = h
                    .root
                    .open_character_authority(&seal)
                    .await
                    .map_err(debug)?;
                let mut deps = Dependencies::new()?;
                let (controller, activated) =
                    super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                        deps.admitted.world_id,
                        "content-1",
                    )?;
                let generation = controller.active().ok_or("generation")?;
                let cells = world
                    .movement_cells(activated.qualified_room().movement_cells())
                    .map_err(debug)?;
                let pin = ChannelContentPin::from_activation(
                    deps.admitted.world_id,
                    1,
                    generation.identity().server_artifact_digest(),
                    generation.identity().client_artifact_digest(),
                    activated.frame_binding().digest(),
                    world.map_revision_digest(),
                    (
                        i32::from(trigger.x),
                        i32::from(trigger.y),
                        -i16::from(trigger.floor),
                    ),
                );
                let room = activated
                    .qualified_room()
                    .bundle_view(
                        cells.clone(),
                        activated.frame_binding().digest(),
                        world.map_revision_digest(),
                        crate::content::NativeEntryStart {
                            x: i32::from(trigger.x),
                            y: i32::from(trigger.y),
                            floor: -i16::from(trigger.floor),
                        },
                    )
                    .ok_or("beggar bundle room")?;
                let mut runtime = ChannelRuntimeV1::from_committed_assignment(
                    deps.admitted.world_id,
                    deps.admitted.channel_id,
                    crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
                    1,
                    1,
                    1,
                    "runtime-scope-assignment:1",
                    8,
                    pin,
                )
                .map_err(debug)?;
                let reservation = runtime
                    .reserve_fresh_session(deps.admitted.game_session_id)
                    .map_err(debug)?;
                deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
                let origin = local(trigger);
                runtime
                    .initialize_pinned_test_position(deps.actor, origin)
                    .map_err(debug)?;
                deps.runtime = tokio::sync::Mutex::new(runtime);
                let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
                h.root
                    .latch_premium_activation(
                        &activation.activation_id,
                        activation.switch_over_us,
                        activation.switch_over_us + 60_000_000,
                    )
                    .await
                    .map_err(debug)?;
                let premium = SpellPremiumCoordinator::new(
                    consumer,
                    Some(clock),
                    Some(activation),
                    Some(h.root.clone()),
                );
                let mut owner = deps.owner(&h, &authority);
                owner.active_generation = Some(generation);
                owner.movement_cells = (&cells).into();
                owner.rooms = crate::gameplay_transport::SeamRooms::new(None, Some(&room));
                let mut admitted = deps.admitted;
                admitted.first_entry = FirstEntryOutcome::Positioned;
                owner.premium_coordinator = Some(&premium);
                owner.admit_premium(id(40), admitted.game_session_id);
                owner.quest_catalogue = Some(std::sync::Arc::new(catalogue.clone()));
                let fence = owner
                    .current_quest_fence(admitted.game_session_id)
                    .await
                    .map_err(|()| "fence")?
                    .ok_or("fence")?;
                admitted.item_fence = Some(fence.item_fence());
                sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
                    .bind(id(42).as_slice()).bind(id(43).as_slice())
                    .execute(&h.pool).await?;
                sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
                    .bind(id(42).as_slice()).bind(id(43).as_slice())
                    .bind(generation.identity().server_artifact_digest().as_slice())
                    .bind(generation.identity().client_artifact_digest().as_slice()).bind(activated.frame_binding().digest().as_slice()).execute(&h.pool).await?;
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
                let native = generation.native_gameplay().ok_or("native")?;
                let template = crate::durability::starter_grant::StarterTemplate {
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
                        &fence.item_fence(),
                        &crate::gameplay_transport::item_ref_admission::NativeItemWeights(native),
                        &template,
                    )
                    .await
                    .map_err(debug)?;
                owner.admit_progression_session(&mut admitted).await;
                deps.initialize(&owner).await;
                owner.admit_quest_session(&admitted).await;
                select_outfit_capabilities(&owner, &mut admitted)?;
                Box::pin(play(
                    &mut owner,
                    &mut admitted,
                    &h,
                    &callbacks,
                    &chest,
                    female,
                ))
                .await?;
            }
            h.cleanup().await
        })?;
    }
    Ok(())
}

fn step<'a>(callbacks: &'a [RewardCallback], suffix: &str) -> TestResult<&'a RewardCallback> {
    let key = format!("oteryn:quest-reward/l6-beggar-{suffix}");
    callbacks
        .iter()
        .find(|c| c.key == key)
        .ok_or_else(|| key.into())
}

async fn claim_staff(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
    chest: &CatalogueChest,
) -> TestResult {
    let (x, y, floor) = chest.position;
    let key =
        oteryn_world_bundle::bundle::placement_key(floor, x, y, 1).ok_or("staff placement")?;
    let mut placement = owner
        .bundle_map()
        .ok_or("staff map")?
        .overlay
        .base()
        .digest()
        .to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    assert_eq!(quantity(h, &chest.root).await?, 0);
    let target = WorldObjectTarget {
        placement,
        expected_revision: 0,
    };
    for (command_id, expected) in [
        (8100, UseDisposition::Committed),
        (8101, UseDisposition::NothingToUse),
    ] {
        let fence = owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(|_| "staff fence")?
            .ok_or("staff fence")?;
        // World uses share a one-second action clock.
        owner.clock_origin -= std::time::Duration::from_secs(2);
        let claim = owner
            .use_world_object(
                admitted.runtime_actor.ok_or("actor")?,
                UseCommand {
                    game_session_id: admitted.game_session_id,
                    command_id,
                    item_fence: Some(fence.item_fence()),
                },
                target.clone(),
            )
            .await;
        assert_eq!(claim.disposition, expected);
        assert_eq!(quantity(h, &chest.root).await?, i64::from(chest.quantity));
    }
    Ok(())
}

async fn play(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    callbacks: &[RewardCallback],
    chest: &CatalogueChest,
    female: bool,
) -> TestResult {
    let start = step(callbacks, "start")?;
    let staff = step(callbacks, "staff")?;
    let [hugo, simon] = install(owner, admitted, [&start.npc, &staff.npc]).await?;
    let mut bags = Vec::new();
    let mut ordinal = 500;
    let mut stages = vec![
        "start",
        "cloth",
        "leather",
        "wings",
        "blossoms",
        "base",
        "first-start",
        "first-materials",
    ];
    if female {
        stages.push("dress");
    } else {
        stages.extend(["beard-start", "beard"]);
    }
    stages.extend(["staff-start", "staff"]);
    let mut mask = 0;
    assert_eq!(counts(h).await?, (0, 0, 0, 0));
    for suffix in stages {
        let reward = step(callbacks, suffix)?;
        let npc = if reward.npc == start.npc {
            hugo
        } else {
            assert_eq!(reward.npc, staff.npc);
            simon
        };
        if suffix == "staff" {
            let before = counts(h).await?;
            assert_eq!(
                wire_reward(owner, admitted, npc, reward, false).await?.0,
                NpcIntentDisposition::Rejected
            );
            assert_eq!(counts(h).await?, before, "no reward without the staff");
            claim_staff(owner, admitted, h, chest).await?;
        } else {
            for item in &reward.take {
                supply(owner, admitted, h, item, &mut bags, &mut ordinal).await?;
            }
        }
        if let Some(fee) = &reward.fee {
            let coins = ItemAmount {
                item: "oteryn:item.tibia.i3043".into(),
                count: u16::try_from(fee.gold / 10000)?,
                fluid_subtype: None,
            };
            supply(owner, admitted, h, &coins, &mut bags, &mut ordinal).await?;
        }
        for item in &reward.take {
            // supply includes a spare unit for multi-item recipes.
            assert_eq!(
                quantity(h, &item.item).await?,
                i64::from(item.count) + i64::from(item.count > 1)
            );
        }
        if matches!(suffix, "base" | "beard") {
            let before = counts(h).await?;
            assert_eq!(
                wire_reward(owner, admitted, npc, reward, false).await?.0,
                NpcIntentDisposition::Rejected,
                "early {suffix}"
            );
            assert_eq!(counts(h).await?, before);
            commit_fixture(
                owner,
                admitted,
                &format!("oteryn:quest-transition/beggar-age-{suffix}"),
                if suffix == "base" { 8200 } else { 8201 },
            )
            .await?;
            owner
                .refresh_quest_session(admitted.game_session_id, false)
                .await;
        }
        let before = counts(h).await?;
        let (result, catalogues, _) = match suffix {
            "first-start" if female => {
                wire_conversation(
                    owner,
                    admitted,
                    npc,
                    reward,
                    false,
                    vec!["hi", "outfit", "yes", "yes"],
                )
                .await?
            }
            "first-materials" => {
                wire_conversation(
                    owner,
                    admitted,
                    npc,
                    reward,
                    false,
                    vec!["hi", "100 ape fur", "yes"],
                )
                .await?
            }
            _ => wire_reward(owner, admitted, npc, reward, reward.outfit.is_some()).await?,
        };
        assert_eq!(result, NpcIntentDisposition::Ok, "{suffix}");
        assert_eq!(counts(h).await?.0, before.0 + 1, "{suffix}");
        for storage in &reward.storage {
            let value: i64 = sqlx::query_scalar(
                "SELECT value FROM game_character_quest_tracks WHERE track_key=$1",
            )
            .bind(&storage.track)
            .fetch_optional(&h.pool)
            .await?
            .unwrap_or(
                owner
                    .quest_catalogue
                    .as_ref()
                    .and_then(|c| c.track(&storage.track))
                    .ok_or("stage track")?
                    .initial,
            );
            assert_eq!(value, storage.set, "{suffix} {}", storage.track);
        }
        for item in &reward.take {
            assert_eq!(
                quantity(h, &item.item).await?,
                i64::from(item.count > 1),
                "{suffix}"
            );
        }
        if let Some(fee) = &reward.fee {
            let paid:Vec<(i64,i64)>=sqlx::query_as(
                "SELECT fee_gold_units::bigint,bank_debit_gold_units::bigint FROM game_item_fee_burns WHERE cause_kind=18"
            ).fetch_all(&h.pool).await?;
            assert_eq!(paid, [(i64::try_from(fee.gold)?, 0)]);
        }
        if let Some(grant) = &reward.outfit {
            mask |= grant.addons;
            assert!(
                catalogues
                    .iter()
                    .flat_map(|c| &c.outfits)
                    .any(|o| o.key == grant.outfit && o.permitted_addons == mask),
                "{suffix}"
            );
        }
    }
    assert_eq!(mask, 3);
    let after = counts(h).await?;
    for (id, word) in [(8300, "hi"), (8301, "staff"), (8302, "yes")] {
        super::qengine_rewards_fixtures::talk(owner, admitted, simon, id, word).await?;
    }
    assert_eq!(
        counts(h).await?,
        after,
        "a new request cannot repeat the final grant"
    );
    let achievements: Vec<String> =
        sqlx::query_scalar("SELECT achievement_key FROM game_account_achievements")
            .fetch_all(&h.pool)
            .await?;
    assert_eq!(
        achievements,
        [staff.achievement.as_deref().ok_or("staff achievement")?]
    );
    assert!(
        step(callbacks, "blossoms")?.reply.join(" ").contains("day"),
        "Hugo must tell the player when to return"
    );
    Ok(())
}
