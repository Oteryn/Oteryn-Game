//! The Blind Prophet's native passage must recheck its landing before acknowledging TALK.
use super::classic_quests_fixtures::{install_positions, talk};
use super::fixture::{Harness, debug, id};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::MovementLocalPosition;
use crate::gameplay_transport::connection::{
    FirstEntryOutcome, FreshAdmissionAuthority, UseCommand,
};
use crate::map::{door::DoorUse, overlay::TilePos};
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state,
    npc_rules::{NpcRuleCatalog, NpcRuleEffect, NpcRuleGuard},
    world_callbacks::Position,
};
use oteryn_protocol_oteryn::npc_service::{NpcIntentDisposition, NpcTalkIntent};
use std::{sync::Arc, time::Duration};

const NPC: &str = "oteryn:npc.the_blind_prophet";
const PASSAGE: &str = "oteryn:quest-npc/ape-city/the_blind_prophet/passage";

#[test]
fn train6_quest_landing_uses_native_owner() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    super::kill_reward_e2e_fixtures::scenario_thread::run("train6-quest-landing", move || {
        super::fixture::run(async |_| {
            let h =
                Harness::create_with_admission_seed(admin, "train6_quest_landing", false, false)
                    .await?;
            let result = exercise(&h).await;
            h.cleanup().await?;
            result
        })
    })
}

async fn exercise(h: &Harness) -> TestResult {
    let fresh = prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let catalogue = Arc::new(
        load_embedded_quest_state("content-1")
            .map_err(debug)?
            .catalogue()
            .clone(),
    );
    let source = NpcRuleCatalog::runtime()?
        .admitted_for_npc(NPC, &catalogue)?
        .ok_or("admitted Blind Prophet programme")?;
    let passage = source
        .programs()
        .iter()
        .flat_map(|p| &p.document.rules)
        .find(|rule| rule.key == PASSAGE)
        .ok_or("source passage")?;
    let [NpcRuleGuard::Storage { track, value, .. }] = passage.guards.as_slice() else {
        return Err("source passage progress guard".into());
    };
    let destination = passage
        .effects
        .iter()
        .find_map(|effect| match effect {
            NpcRuleEffect::Teleport { position } => Some(*position),
            _ => None,
        })
        .ok_or("source passage landing")?;
    let landing = TilePos {
        x: u16::try_from(destination.x)?,
        y: u16::try_from(destination.y)?,
        floor: i8::try_from(destination.floor)?,
    };
    let deps = Dependencies::new()?;
    let (controller, content_pin) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            deps.admitted.world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("native generation")?;
    let native = generation.native_gameplay().ok_or("native item provider")?;
    // Put the support fixture's native door on the authored destination.
    let contact = Position {
        x: landing.x + 1,
        y: landing.y,
        floor: landing.floor,
    };
    let world = super::quest_callbacks_fixtures::source_world_choices_with_door(
        (contact.x, contact.y, contact.floor),
        &[(contact.x, 0)],
        2472,
        Some(native),
    )?;
    let cells = world
        .movement_cells(content_pin.qualified_room().movement_cells())
        .map_err(debug)?;
    let origin = MovementLocalPosition {
        x: i32::from(contact.x) + 1,
        y: i32::from(contact.y),
        floor: -i16::from(contact.floor),
    };
    let frame = content_pin.frame_binding().digest();
    let pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame,
        world.map_revision_digest(),
        (origin.x, origin.y, origin.floor),
    );
    let deps = Dependencies::with_content(pin, deps.room, deps.spells)?;
    let actor = deps.actor;
    let mut admitted = deps.admitted;
    let session = admitted.game_session_id;
    let current =
        crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(session)
            .await?
            .0;
    {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .initialize_pinned_test_position(actor, origin)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(actor, session, current.current_character_lease())
            .map_err(debug)?;
    }
    admitted.runtime_actor = Some(actor);
    admitted.first_entry = FirstEntryOutcome::Positioned;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(generation.identity().server_artifact_digest().as_slice())
        .bind(generation.identity().client_artifact_digest().as_slice()).bind(frame.as_slice())
        .execute(&h.pool).await?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(catalogue);
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|()| "quest fence")?
        .ok_or("current quest fence")?;
    admitted.item_fence = Some(fence.item_fence());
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
    deps.initialize(&owner).await;
    owner.admit_progression_session(&mut admitted).await;
    super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
        h,
        &owner,
        &admitted,
        &[(track.clone(), *value)],
        92,
    )
    .await?;
    owner.admit_quest_session(&admitted).await;
    let before = h
        .root
        .read_character_quest_state(&authority, fence.character_id)
        .await
        .map_err(debug)?;
    let [npc] = install_positions(&owner, &admitted, [NPC], [contact]).await?;
    let doors = world.facts().doors();
    let key = oteryn_world_bundle::bundle::placement_key(landing.floor, landing.x, landing.y, 1)
        .ok_or("landing door key")?;
    assert!(doors.blocks(landing));
    assert_eq!(
        doors.toggle(key, 0, false, u32::MAX, true),
        Some(DoorUse::Toggled {
            revision: 1,
            open: true
        })
    );

    talk(&mut owner, &admitted, npc, 1, "hi").await?;
    talk(&mut owner, &admitted, npc, 2, "passage").await?;
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(Duration::from_secs(2))
        .ok_or("clock")?;
    let confirmation = owner.npc_talk(
        actor,
        UseCommand {
            game_session_id: session,
            command_id: 3,
            item_fence: admitted.item_fence,
        },
        NpcTalkIntent {
            npc_actor: npc,
            text: "yes".into(),
        },
    );

    // Pause the historical receipt lookup so TALK's start and fresh commit are
    // separated by a deterministic door transition.
    let mut blocker = h.pool.begin().await?;
    sqlx::query("LOCK TABLE game_quest_npc_teleport_receipts IN ACCESS EXCLUSIVE MODE")
        .execute(&mut *blocker)
        .await?;
    let close_landing = async {
        tokio::time::timeout(Duration::from_secs(5), async {
            while !owner.states.newhaven_travel.held(session) {
                tokio::task::yield_now().await;
            }
        })
        .await?;
        assert_eq!(
            doors.toggle(key, 1, false, u32::MAX, true),
            Some(DoorUse::Toggled {
                revision: 2,
                open: false
            })
        );
        assert!(doors.blocks(landing));
        blocker.rollback().await?;
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (result, closed) = tokio::join!(confirmation, close_landing);
    closed?;

    let (receipts, pending): (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_quest_npc_teleport_receipts),
                (SELECT count(*) FROM game_character_pending_arrivals)",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(
        receipts, 0,
        "a landing closed before commit must leave no acknowledgement"
    );
    assert_eq!(pending, 0, "refusal must leave no pending arrival");
    assert_eq!(result.disposition, NpcIntentDisposition::Rejected);
    assert!(!result.unknown);
    assert!(!owner.states.newhaven_travel.held(session));
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?
            .position(),
        origin
    );
    let after = h
        .root
        .read_character_quest_state(&authority, fence.character_id)
        .await
        .map_err(debug)?;
    assert_eq!(after.tracks(), before.tracks());
    assert_eq!(after.states(), before.states());

    assert_eq!(
        doors.toggle(key, 2, false, u32::MAX, true),
        Some(DoorUse::Toggled {
            revision: 3,
            open: true
        })
    );
    talk(&mut owner, &admitted, npc, 4, "passage").await?;
    assert_eq!(
        talk(&mut owner, &admitted, npc, 5, "yes").await?,
        passage.reply
    );
    let placed = owner
        .runtime
        .lock()
        .await
        .read_actor_position(actor)
        .map_err(debug)?;
    assert_eq!(
        placed.position(),
        MovementLocalPosition {
            x: i32::from(landing.x),
            y: i32::from(landing.y),
            floor: -i16::from(landing.floor),
        }
    );
    assert!(!owner.states.newhaven_travel.held(session));
    let receipt: (String, String, i32, i32, i16, bool) = sqlx::query_as(
        "SELECT command_id::text, transition_key, tile_x, tile_y, tile_floor, quest_changed
         FROM game_quest_npc_teleport_receipts
         WHERE character_id=encode($1,'hex')::uuid AND game_session_id=encode($2,'hex')::uuid",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .bind(session.as_bytes().as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(
        receipt,
        (
            "5".into(),
            PASSAGE.into(),
            placed.position().x,
            placed.position().y,
            placed.position().floor,
            false
        )
    );
    assert_eq!(
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_character_pending_arrivals")
            .fetch_one(&h.pool)
            .await?,
        0,
        "successful placement must consume its pending arrival"
    );
    eprintln!("POSTGRES_CASE_COMPLETED train6_quest_landing_uses_native_owner");
    Ok(())
}
