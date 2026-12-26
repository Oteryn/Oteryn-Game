//! The first Prey bonus can commit at the grade-one SQL boundary.
use super::house_transfer_fixtures::hold_holder;
use super::prey_fixtures::exchange;
use super::*;
use crate::durability::character_build::{BuildOccurrence, DurableBuildState};
use crate::gameplay_transport::{
    capabilities::{PRODUCTION_OFFERED_CAPABILITIES, SelectedCapabilities},
    character_gameplay_fence, npc_trade_command, prey, vocation_choice,
};
use oteryn_protocol_oteryn::{CommandStatus, prey as wire};
use sha2::{Digest, Sha256};

#[test]
fn prey_first_grade_one_bonus_commits_through_sql_checks() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| scenario().map_err(|e| e.to_string()))?
        .join()
        .map_err(|_| "prey first grade scenario panicked")??;
    eprintln!("PREY_FIRST_GRADE POSTGRES_CASE_COMPLETED");
    Ok(())
}

/// MP01: a database that stays busy defers Prey, it does not refuse the login. Until the slots
/// are loaded a Prey command answers busy and never shows an empty Prey.
async fn busy_entry_defers_prey(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    use crate::gameplay_transport::guild_intent::GuildReply;
    use oteryn_protocol_oteryn::refusal_detail::RefusalDetail;
    let hold = Duration::from_millis(1_500);
    let session = admitted.game_session_id;
    let deferred = async || {
        let states = owner.states.spell_states.lock().await;
        states.prey_is_deferred(session)
    };

    let held = hold_holder(&h.root, hold)?;
    assert!(owner.admit_prey_or_defer(admitted).await.is_ok());
    held.await?.map_err(debug)?;
    assert!(deferred().await, "the entry left the load to a later pass");

    let query = wire::encode_request(&wire::Request::Query).map_err(debug)?;
    let held = hold_holder(&h.root, hold)?;
    let reply = owner.prey_wire_detailed(admitted, 900, &query).await;
    held.await?.map_err(debug)?;
    assert!(matches!(reply, Err(RefusalDetail::Busy)));

    let reply = owner.prey_wire_detailed(admitted, 901, &query).await;
    let Ok(GuildReply::Payload(payload)) = reply else {
        return Err("the Prey command did not finish the load".into());
    };
    let state = wire::decode_reply(&payload).map_err(debug)?;
    assert_eq!(state.slots.len(), 3);
    assert_eq!(state.slots[0].creatures.len(), 9);
    assert!(!deferred().await);

    // The periodic pass finishes it as well, without a command of the player.
    owner.states.spell_states.lock().await.defer_prey(admitted);
    owner.run_deferred_prey_load().await;
    assert!(!deferred().await);
    Ok(())
}

/// The committed selection counts in combat while the write connection stays busy.
async fn busy_entry_keeps_the_stored_bonus(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    const XP: u8 = 3;
    let session = admitted.game_session_id;
    let actor = admitted.runtime_actor.ok_or("entered actor")?;
    let creature: String = sqlx::query_scalar(
        "SELECT creature_key FROM game_character_prey_slots \
         WHERE character_id=encode($1,'hex')::uuid AND slot=1",
    )
    .bind(id(41).as_slice())
    .fetch_one(&h.pool)
    .await?;
    let live = async || {
        let runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        let now = owner.owner_now().get();
        (
            states.prey_is_deferred(session),
            states.prey_percent(&runtime, actor, session, &creature, XP, now),
            states
                .prey_kill_checkpoint(&runtime, actor, session, &creature, now)
                .is_some(),
        )
    };
    owner.states.spell_states.lock().await.clear_prey(session);
    assert_eq!(live().await, (false, 0, false));

    let held = hold_holder(&h.root, Duration::from_millis(1_500))?;
    assert!(owner.admit_prey_or_defer(admitted).await.is_ok());
    assert_eq!(live().await, (true, 13, true));
    held.await?.map_err(debug)?;

    owner.run_deferred_prey_load().await;
    assert_eq!(live().await, (false, 13, true));

    // The read at the entry failed too. The next pass gives combat the stored slots while the
    // write connection is still busy, and only the load itself waits for it.
    {
        let mut states = owner.states.spell_states.lock().await;
        states.clear_prey(session);
        states.defer_prey(admitted);
        assert!(states.prey_is_late(session));
    }
    assert_eq!(live().await, (true, 0, false));
    let held = hold_holder(&h.root, Duration::from_millis(1_500))?;
    owner.run_deferred_prey_load().await;
    assert_eq!(live().await, (true, 13, true));
    held.await?.map_err(debug)?;

    owner.run_deferred_prey_load().await;
    assert_eq!(live().await, (false, 13, true));
    Ok(())
}

fn scenario() -> TestResult {
    run(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "prey_first_grade", true, false).await?;
        prepare_current_session(&h).await?;
        super::daily_reward_fixtures::epoch(&h, 1).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (generation, pin) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                world,
                "content-1",
            )?;
        let room = pin.qualified_room().clone();
        let (channel_pin, _, _, _) = pin.into_channel_parts();
        let deps = Dependencies::with_content(
            channel_pin,
            room,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        let reads = h.root.clone().with_test_read_connections(1);
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = generation.active();
        deps.initialize(&owner).await;
        owner
            .runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        let mut admitted = deps.admitted;
        let current = character_gameplay_fence::current(&owner, admitted.game_session_id, false)
            .await
            .ok_or("prey fence")?;
        let formula = generation
            .active()
            .and_then(|active| active.native_gameplay())
            .and_then(|native| native.training_formula())
            .ok_or("training formula")?;
        let choice = vocation_choice::vocation_choice_request(
            BuildOccurrence::from_bytes(id(94)).map_err(debug)?,
            DurableBuildState::default(),
            "monk",
            formula,
            None,
        )
        .map_err(debug)?;
        owner
            .revision_sequencer
            .acquire(current.character_id)
            .await
            .commit_build(
                owner.root,
                owner.character,
                owner.holder,
                current,
                choice,
                formula,
                None,
            )
            .await
            .map_err(debug)?;
        admitted.item_fence = Some(current.item_fence());
        admitted.first_entry = FirstEntryOutcome::Positioned;
        let offered = prey::offered(PRODUCTION_OFFERED_CAPABILITIES, true);
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(&offered, &[1, 6, 140]).ok_or("prey capability")?;
        busy_entry_defers_prey(&h, &owner, admitted).await?;

        let command_id = admitted.continuity.next_command_id;
        let occurrence =
            npc_trade_command::derived(b"prey:command:v1", admitted.game_session_id, command_id);
        // Pick XP and the bottom of the grade range from the first two draw words.
        let secret = (0..4096_u32)
            .map(|n| Sha256::digest(n.to_be_bytes()))
            .find(|secret| {
                let word = |ordinal: u64| {
                    let hash = Sha256::new()
                        .chain_update(secret)
                        .chain_update(occurrence)
                        .chain_update(b"oteryn.prey.bonus.v1")
                        .chain_update(ordinal.to_be_bytes())
                        .finalize();
                    let mut bytes = [0; 8];
                    bytes.copy_from_slice(&hash[..8]);
                    u64::from_be_bytes(bytes)
                };
                let kind = word(0);
                let grade = word(1);
                kind < u64::MAX - u64::MAX % 4
                    && kind % 4 == 2
                    && grade < u64::MAX - u64::MAX % 10
                    && grade.is_multiple_of(10)
            })
            .ok_or("grade-one XP seed")?;
        sqlx::query("UPDATE game_prey_decision_root SET secret=$1 WHERE singleton")
            .bind(secret.as_slice())
            .execute(&h.pool)
            .await?;

        let select =
            wire::encode_request(&wire::Request::Select { slot: 1, index: 1 }).map_err(debug)?;
        let replies = exchange(&owner, &mut admitted, &[(command_id, &select)]).await?;
        let (status, _) = replies.first().ok_or("missing Prey select reply")?;
        assert_eq!(*status, CommandStatus::Accepted);
        let committed: (String, i16, i16) = sqlx::query_as(
            "SELECT bonus_type, grade, bonus_percent FROM game_character_prey_slots \
             WHERE character_id=encode($1,'hex')::uuid AND slot=1 AND state='ACTIVE'",
        )
        .bind(current.character_id.as_bytes().as_slice())
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(committed, ("XP".into(), 1, 13));
        owner.root = &reads;
        busy_entry_keeps_the_stored_bonus(&h, &owner, admitted).await?;
        drop(owner);
        drop(reads);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}
