//! Radiant Expedition dialogue prerequisites and durable briefing.
use super::antidup;
use super::classic_quests_fixtures::{install, talk, talk_expecting};
use super::fixture::{Harness, debug};
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult, prepare_current_session,
};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::foundation::{ChannelContentPin, WorldId};
use crate::gameplay_transport::connection::{
    ControllerBinding, FirstEntryOutcome, FreshAdmissionAuthority, UseCommand,
};
use oteryn_protocol_oteryn::npc_service::{NpcIntentDisposition, NpcTalkIntent};
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;
use std::sync::Arc;

#[path = "client_e2e/w16.rs"]
mod client_e2e;

const ARDEN: &str = "oteryn:npc.arden_cole";
const MIRA: &str = "oteryn:npc.mira_sedge";

#[test]
fn radiant_expedition_refuses_return_before_briefing_and_registers_only_once() -> TestResult {
    run_expedition(false)
}

fn run_expedition(client: bool) -> TestResult {
    scenario_thread::run_async(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, "w16_expedition_order", false, false)
            .await?;
        let result = Box::pin(exercise(&h, client)).await;
        h.cleanup().await?;
        result?;
        println!(
            "POSTGRES_CASE_COMPLETED radiant_expedition_refuses_return_before_briefing_and_registers_only_once"
        );
        Ok(())
    })
}

async fn exercise(h: &Harness, client: bool) -> TestResult {
    use super::fixture::id;

    sqlx::query("INSERT INTO game_character_progression_state VALUES (encode($1,'hex')::uuid,1,300,999,'profile-1','ruleset-1','content-1','simulation-1','evidence-1','declaration-1','policy-1','reward-1')")
        .bind(id(41).as_slice()).execute(&h.pool).await?;
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, activation) =
        crate::content::native_gameplay::test_support::activated_with_loot_tables(world, None);
    let active = controller.active().ok_or("expedition content activation")?;
    let room = activation.qualified_room();
    let start = activation.entry_start();
    let frame = activation.frame_binding().digest();
    let pin = ChannelContentPin::from_activation(
        world,
        activation.activation_sequence(),
        active.identity().server_artifact_digest(),
        active.identity().client_artifact_digest(),
        frame,
        room.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    let deps = Dependencies::with_content_and_capacity(
        pin,
        room.clone(),
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        4,
    )?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(active.identity().server_artifact_digest().as_slice())
        .bind(active.identity().client_artifact_digest().as_slice())
        .bind(frame.as_slice()).execute(&h.pool).await?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(active);
    let admitted = deps.admitted;
    deps.runtime
        .lock()
        .await
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    let quest = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
        .map_err(debug)?;
    owner.quest_catalogue = Some(Arc::new(quest.catalogue().clone()));
    let [arden, mira] = install(&owner, &admitted, [ARDEN, MIRA]).await?;
    owner.admit_quest_session(&admitted).await;

    if client {
        return client_e2e::exercise(h, &owner, admitted, arden, mira).await;
    }
    let before = durable_state(h).await?;
    assert_eq!((before.1, before.2), (None, 0));
    let stale_mira = EntityRef {
        generation: mira.generation + 1,
        ..mira
    };
    assert!(
        talk_expecting(
            &mut owner,
            &admitted,
            stale_mira,
            1,
            "hi",
            NpcIntentDisposition::Stale,
        )
        .await?
        .is_empty()
    );
    assert_eq!(durable_state(h).await?, before);
    talk(&mut owner, &admitted, mira, 2, "hi").await?;
    let denied = talk_expecting(
        &mut owner,
        &admitted,
        mira,
        3,
        "return",
        NpcIntentDisposition::Rejected,
    )
    .await?;
    assert_eq!(
        denied,
        ["Have Arden enter your name in the register before travelling."]
    );
    assert_eq!(durable_state(h).await?, before);

    talk(&mut owner, &admitted, mira, 4, "bye").await?;
    talk(&mut owner, &admitted, arden, 5, "hi").await?;
    // Consume the intent but discard its reply to model a lost acknowledgement.
    drop(talk(&mut owner, &admitted, arden, 6, "briefing").await?);
    let registered = durable_state(h).await?;
    assert_eq!(registered, (before.0 + 1, Some(1), 1, before.3));
    // A new intent arriving after an ambiguous result must not register twice.
    let already_registered = talk_expecting(
        &mut owner,
        &admitted,
        arden,
        7,
        "briefing",
        NpcIntentDisposition::Rejected,
    )
    .await?;
    assert_eq!(
        already_registered,
        [
            "You need level 300 to register or sail from here. If you are already registered and meet that level, ask for the {radiant expedition}. To return, greet Mira Sedge one tile south of the landing. Say 'return', then 'mainland quay', then 'yes'."
        ]
    );
    assert_eq!(durable_state(h).await?, registered);

    let retired_item_fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "original quest fence")?
        .ok_or("original session")?
        .item_fence();
    let successor = relog(h, &owner, admitted).await?;
    let retired = owner
        .npc_talk(
            deps.actor,
            UseCommand {
                game_session_id: admitted.game_session_id,
                command_id: 8,
                item_fence: Some(retired_item_fence),
            },
            NpcTalkIntent {
                npc_actor: mira,
                text: "hi".into(),
            },
        )
        .await;
    assert_eq!(retired.disposition, NpcIntentDisposition::Rejected);
    assert!(retired.conversation.is_none());
    assert!(!retired.unknown);
    assert_eq!(durable_state(h).await?, registered);
    talk(&mut owner, &successor, mira, 1, "hi").await?;
    assert_eq!(
        talk(&mut owner, &successor, mira, 2, "return").await?,
        ["Your name is in the register. Ask for the {mainland quay} for the crossing back."]
    );
    Ok(())
}

async fn relog(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult<AdmittedSession> {
    let old_fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "original quest fence")?
        .ok_or("original session")?;
    let session = antidup::relogin(h, admitted).await?;
    assert!(
        owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(|()| "retired quest fence")?
            .is_none()
    );
    let current = FreshAdmissionStore::from_root(h.root.clone())
        .current_session(session)
        .await
        .map_err(debug)?;
    let lease = current.current_character_lease();
    assert!(lease.generation() > old_fence.character_lease_generation);
    let actor = {
        let mut runtime = owner.runtime.lock().await;
        runtime
            .remove_terminal_session(
                admitted.game_session_id,
                admitted.runtime_actor.ok_or("original actor")?,
            )
            .map_err(debug)?;
        let reservation = runtime.reserve_fresh_session(session).map_err(debug)?;
        let actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
        runtime
            .bind_attacker_lease(actor, session, lease)
            .map_err(debug)?;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        actor
    };
    let mut continuity = admitted.continuity;
    continuity.connection_generation = current.current_connection_generation().get();
    let successor = AdmittedSession {
        game_session_id: session,
        continuity,
        controller: Some(ControllerBinding {
            transport: current.current_transport().ok_or("successor transport")?,
            account_id: super::fixture::id(40),
        }),
        first_entry: FirstEntryOutcome::Positioned,
        runtime_actor: Some(actor),
        item_fence: crate::gameplay_transport::item_fence_of(current),
        ..admitted
    };
    owner
        .states
        .chat
        .admit(session, "Quest witness", owner.owner_now());
    owner.states.chat.set_npc_service(session);
    owner.admit_quest_session(&successor).await;
    Ok(successor)
}

async fn durable_state(h: &Harness) -> TestResult<(i64, Option<i64>, i64, i64)> {
    Ok(sqlx::query_as(
        "SELECT character_revision::bigint,
            (SELECT value FROM game_character_quest_tracks
             WHERE character_id = r.character_id
             AND track_key = 'oteryn:quest-progress/radiant-expedition/briefing'),
            (SELECT count(*) FROM game_character_quest_receipts WHERE character_id = r.character_id),
            (SELECT count(*) FROM game_item_mint_receipts)
         FROM game_character_roots r WHERE character_id = encode($1,'hex')::uuid",
    )
    .bind(super::fixture::id(41).as_slice())
    .fetch_one(&h.pool)
    .await?)
}
