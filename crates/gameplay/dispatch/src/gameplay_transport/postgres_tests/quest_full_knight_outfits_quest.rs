//! Premium character with prior Ape City access, bought materials and travel between sites.
//! Earn the helmet on the pinned Banuta map. Age only Sam's clock after refusal.
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult,
    classic_quest_native_fixtures::{use_object, walkable},
    classic_quests_fixtures::install_positions,
    fixture::{Harness, debug, id, run},
    l6_native_signs_fixtures::relocate,
    l6_paradox_native_fixtures::at,
    prepare_current_session,
    qengine_outfit_stories_fixtures::{
        commit_fixture, quantity, select_outfit_capabilities, supply,
    },
    qengine_rewards_fixtures::{counts, wire_conversation, wire_reward},
    quest_catalogue_chests_fixtures::{CatalogueChest, cases},
    quest_world_callbacks_fixtures::local,
};
use crate::foundation::{ChannelContentPin, ChannelRuntimeV1};
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use oteryn_gameplay_quests::quest::{
    QuestComparison, QuestEffect, QuestEffectKind, QuestStateCatalogue, QuestTransition, loader,
    reward_callbacks::{self, RewardCallback, StateCondition},
    world_callbacks::Position,
};
use oteryn_protocol_oteryn::{npc_service::NpcIntentDisposition, world_object::UseDisposition};
use std::time::Instant;

#[test]
fn knight_outfits_journey() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "knight-outfits",
        256 << 20,
        scenario,
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED knight-outfits duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

fn scenario() -> TestResult {
    let callbacks = reward_callbacks::load()?;
    let chest = cases()?
        .into_iter()
        .find(|case| case.claim.ends_with(".ramsays_helmet_chest"))
        .ok_or("Ramsay chest")?;
    assert_eq!(chest.root, step(&callbacks, "helmet")?.take[0].item);
    assert_eq!(chest.quantity, 1);
    let contacts = ["sword", "fangs", "helmet-work"].map(|suffix| -> TestResult<Position> {
        let key = &step(&callbacks, suffix)?.npc;
        let row = super::npc_placement_fixtures::published(key)?.ok_or("NPC placement")?;
        let mut pos: Position = serde_json::from_value(row["cell"].clone())?;
        pos.floor = -pos.floor;
        Ok(pos)
    });
    let [morgan, gregor, sam] = contacts;
    let positions = [morgan?, gregor?, sam?];
    let mut sites = positions.map(|p| (p.x, p.y)).to_vec();
    sites.push((chest.position.0, chest.position.1));
    let trigger = Position {
        x: positions[0].x - 1,
        ..positions[0]
    };
    // Ape City is an earlier quest. Its protected questline is an input here,
    // never a transition of this story. Keep every Knight branch, even the
    // opposite addon order, so selection still has to distinguish them.
    let loaded = loader::load_embedded_quest_state("content-1").map_err(debug)?;
    let canonical = loaded.catalogue();
    let ape = &step(&callbacks, "helmet-start")?.requires[0];
    assert!(ape.track.ends_with("/the_ape_city/questline"));
    let mut prior = canonical.track(&ape.track).ok_or("Ape City")?.clone();
    prior.initial = ape.maximum;
    let mut tracks = std::collections::BTreeMap::from([(prior.key.clone(), prior)]);
    let mut transitions = Vec::new();
    for row in callbacks.iter().filter(|row| {
        row.storage
            .iter()
            .any(|s| s.track.contains("/knight_outfits/"))
    }) {
        let transition = canonical.transition(&row.key).ok_or("Knight transition")?;
        for effect in &transition.effects {
            let track = canonical.track(&effect.track).ok_or("Knight track")?;
            tracks.insert(track.key.clone(), track.clone());
        }
        transitions.push(transition.clone());
    }
    let reward = step(&callbacks, "helmet-reward-full-outfit")?;
    let op = &reward.state_ops[0];
    let StateCondition::ElapsedAtLeast { seconds } = op.from else {
        return Err("missing wait".into());
    };
    assert_eq!(seconds, 7201);
    transitions.push(QuestTransition {
        key: AGE.into(),
        quest: reward.quest.clone(),
        world_change: None,
        completes: false,
        experience: None,
        effects: vec![QuestEffect {
            track: op.track.clone(),
            from: QuestComparison::Gt(i64::from(seconds)),
            effect: QuestEffectKind::Add(-i64::from(seconds)),
        }],
    });
    let catalogue = QuestStateCatalogue::new(
        canonical.content_revision(),
        tracks.into_values().collect(),
        transitions,
    )
    .map_err(debug)?;

    run(async |admin| {
        let h = Harness::create_quest_reward(admin, "knight_outfits", true).await?;
        {
            prepare_current_session(&h).await?;
            super::fresh_session_fixtures::publish_open_world_policy(&h).await?;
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
            let world = super::qc_pinned_world::world_near(
                generation.native_gameplay().ok_or("native")?,
                &sites,
            )?;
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
                .ok_or("knight bundle room")?;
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
            let premium = super::qengine_endgame_stories_fixtures::current_premium(&h).await?;
            let mut owner = deps.owner(&h, &authority);
            owner.active_generation = Some(generation);
            owner.movement_cells = (&cells).into();
            owner.rooms = crate::gameplay_transport::SeamRooms::new(None, Some(&room));
            let mut admitted = deps.admitted;
            admitted.first_entry = FirstEntryOutcome::Positioned;
            owner.premium_coordinator = Some(&premium);
            owner.admit_premium(id(40), admitted.game_session_id);
            // Settle the admission latch before dialogue reads its synchronous view.
            assert!(
                owner
                    .session_premium_gate(admitted.game_session_id)
                    .await
                    .premium_current()
            );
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
            // The wire folds Locked into Rejected without WORLD_INTERACTION_V1.
            use oteryn_protocol_oteryn::world_object::CAPABILITY_WORLD_INTERACTION_V1;
            use oteryn_protocol_oteryn::world_spatial::{
                CAPABILITY_DIAGONAL_MOVEMENT_V1, CAPABILITY_PACED_MOVEMENT_V1,
            };
            admitted.continuity.selected_capabilities =
                crate::gameplay_transport::capabilities::SelectedCapabilities::select(
                    owner.offered_capabilities(),
                    &[
                        4,
                        6,
                        CAPABILITY_WORLD_INTERACTION_V1,
                        CAPABILITY_PACED_MOVEMENT_V1,
                        15,
                        18,
                        CAPABILITY_DIAGONAL_MOVEMENT_V1,
                    ],
                )
                .ok_or("quest world capabilities")?;
            select_outfit_capabilities(&owner, &mut admitted)?;
            assert!(
                admitted
                    .continuity
                    .selected_capabilities
                    .contains(CAPABILITY_WORLD_INTERACTION_V1)
            );
            Box::pin(play(
                &mut owner,
                &mut admitted,
                &h,
                &callbacks,
                &chest,
                positions,
            ))
            .await?;
        }
        h.cleanup().await
    })
}
const AGE: &str = "oteryn:quest-transition/fixture/knight-age-helmet";

fn step<'a>(callbacks: &'a [RewardCallback], suffix: &str) -> TestResult<&'a RewardCallback> {
    let prefix = if suffix == "sword" {
        "knight"
    } else {
        "l7-knight"
    };
    let key = format!("oteryn:quest-reward/{prefix}-{suffix}");
    callbacks
        .iter()
        .find(|c| c.key == key)
        .ok_or_else(|| key.into())
}

async fn play(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    callbacks: &[RewardCallback],
    chest: &CatalogueChest,
    positions: [Position; 3],
) -> TestResult {
    let (x, y, floor) = chest.position;
    let pos = Position { x, y, floor };
    let gate = Position { y: y + 1, ..pos };
    let outside = Position { y: y + 2, ..pos };
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let [morgan, gregor, sam] = install_positions(
        owner,
        admitted,
        [
            &step(callbacks, "sword")?.npc,
            &step(callbacks, "fangs")?.npc,
            &step(callbacks, "helmet-work")?.npc,
        ],
        positions,
    )
    .await?;
    assert_eq!(counts(h).await?, (0, 0, 0, 0));
    let mut bags = Vec::new();
    let mut ordinal = 500;
    let mut mask = 0;
    for (suffix, npc, words) in [
        (
            "sword-start",
            morgan,
            vec!["hi", "weapons", "knights sword"],
        ),
        ("sword", morgan, vec!["hi", "forge weapon", "knights sword"]),
        (
            "helmet-start",
            gregor,
            vec!["hi", "outfit", "task", "yes", "yes"],
        ),
        ("fangs", gregor, vec!["hi", "behemoth fangs", "yes"]),
        (
            "helmet",
            gregor,
            vec!["hi", "ramsay the reckless helmet", "yes"],
        ),
        ("sweat", gregor, vec!["hi", "warrior's sweat", "yes"]),
        ("steel", gregor, vec!["hi", "royal steel", "yes"]),
        ("helmet-work", sam, vec!["hi", "adorned helmet"]),
        (
            "helmet-reward-full-outfit",
            sam,
            vec!["hi", "adorned helmet"],
        ),
    ] {
        let reward = step(callbacks, suffix)?;
        eprintln!("Knight Outfits {suffix}");
        if suffix == "fangs" {
            relocate(owner, actor, admitted.game_session_id, outside).await?;
            assert_eq!(
                use_object(owner, admitted, gate, 1).await?,
                UseDisposition::Locked
            );
            assert_eq!(at(owner, admitted).await?, outside);
        }
        if suffix == "helmet" {
            owner.reload_quest_copy(admitted.game_session_id).await;
            relocate(owner, actor, admitted.game_session_id, outside).await?;
            assert_eq!(quantity(h, &chest.root).await?, 0);
            assert_eq!(
                use_object(owner, admitted, gate, 1).await?,
                UseDisposition::Committed
            );
            assert_eq!(at(owner, admitted).await?, gate);

            assert_eq!(
                use_object(owner, admitted, pos, 1).await?,
                UseDisposition::Committed
            );
            owner.reload_quest_copy(admitted.game_session_id).await;
            assert_eq!(
                use_object(owner, admitted, pos, 1).await?,
                UseDisposition::NothingToUse
            );
            let claims: Vec<String> =
                sqlx::query_scalar("SELECT claim_production_key FROM game_reward_claims")
                    .fetch_all(&h.pool)
                    .await?;
            assert_eq!(claims, [chest.claim.as_str()]);
        } else {
            for item in &reward.take {
                supply(owner, admitted, h, item, &mut bags, &mut ordinal).await?;
            }
        }
        let contact = positions[if npc == morgan {
            0
        } else if npc == gregor {
            1
        } else {
            2
        }];
        let near = [
            Position {
                x: contact.x - 1,
                ..contact
            },
            Position {
                x: contact.x + 1,
                ..contact
            },
            Position {
                y: contact.y - 1,
                ..contact
            },
            Position {
                y: contact.y + 1,
                ..contact
            },
        ]
        .into_iter()
        .find(|&p| walkable(owner, p))
        .ok_or("NPC approach")?;
        relocate(owner, actor, admitted.game_session_id, near).await?;
        for item in &reward.take {
            // supply includes a spare unit for multi-item recipes.
            assert_eq!(
                quantity(h, &item.item).await?,
                i64::from(item.count) + i64::from(item.count > 1)
            );
        }
        if suffix == "helmet-reward-full-outfit" {
            let before = counts(h).await?;
            assert_eq!(
                wire_reward(owner, admitted, npc, reward, false).await?.0,
                NpcIntentDisposition::Rejected,
                "early {suffix}"
            );
            assert_eq!(counts(h).await?, before);
            commit_fixture(owner, admitted, AGE, 8200).await?;
            owner
                .refresh_quest_session(admitted.game_session_id, false)
                .await;
        }
        let before = counts(h).await?;
        if suffix == "helmet-start" {
            use super::classic_quests_fixtures::talk;
            let premium = owner.premium_coordinator.take();
            talk(owner, admitted, gregor, 8100, "hi").await?;
            for command in [8101, 8102] {
                assert_eq!(
                    talk(owner, admitted, gregor, command, "task").await?,
                    ["Sorry, but our tasks are only for premium warriors."]
                );
                assert_eq!(counts(h).await?, before);
            }
            talk(owner, admitted, gregor, 8103, "bye").await?;
            owner.premium_coordinator = premium;
        }
        let (result, catalogues, _) =
            wire_conversation(owner, admitted, npc, reward, reward.outfit.is_some(), words).await?;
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
        if suffix == "helmet-work" {
            let timer = &reward.state_ops[0].track;
            let started: bool = sqlx::query_scalar(
                "SELECT value > 0 AND value <= extract(epoch FROM now()) FROM game_character_quest_tracks WHERE track_key=$1",
            ).bind(timer).fetch_one(&h.pool).await?;
            assert!(started, "Sam stamped the wait");
        }
        if let Some(grant) = &reward.outfit {
            assert_eq!(grant.outfit, "oteryn:outfit.knight");
            assert_eq!(grant.addons, if suffix == "sword" { 1 } else { 2 });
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
    let grants: Vec<String> = sqlx::query_scalar(
        "SELECT unlock_key FROM game_account_appearance_unlock_receipts ORDER BY unlock_key",
    )
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(
        grants,
        [
            "oteryn:outfit.knight/quest-grant/0",
            "oteryn:outfit.knight/quest-grant/1",
            "oteryn:outfit.knight/quest-grant/2",
        ]
    );

    owner.reload_quest_copy(admitted.game_session_id).await;
    super::qengine_voucher_stories_fixtures::mask(owner, admitted, "oteryn:outfit.knight", 3)
        .await?;
    let after = counts(h).await?;
    let reward = step(callbacks, "helmet-reward-full-outfit")?;
    let (replay, catalogues, _) = wire_conversation(
        owner,
        admitted,
        sam,
        reward,
        false,
        vec!["hi", "adorned helmet"],
    )
    .await?;
    assert_eq!(replay, NpcIntentDisposition::Rejected);
    assert!(catalogues.is_empty());
    assert_eq!(counts(h).await?, after, "no second addon");
    let achievements: Vec<String> =
        sqlx::query_scalar("SELECT achievement_key FROM game_account_achievements")
            .fetch_all(&h.pool)
            .await?;
    assert_eq!(achievements, ["oteryn:achievement/in_shining_armor"]);
    Ok(())
}
