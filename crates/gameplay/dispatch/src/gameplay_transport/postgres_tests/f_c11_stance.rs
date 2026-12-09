use super::death_ml_loss_composed_fixtures::{current_fence, production_generation_with_pin};
use super::fixture::{Harness, debug, id, run};
use super::parameter_spell_fixtures::exchange;
use super::party_buffs_fixtures::initialize_build;
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::foundation::CharacterLease;
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use oteryn_gameplay_spell_rules::native_actor_states::StandardStance;
use oteryn_protocol_oteryn::{CommandStatus, actor_spell::*};
use std::{num::NonZeroU32, sync::Arc, time::Duration};
use tokio::sync::Notify;

#[test]
fn framed_harmony_stance_persists_and_duplicate_pays_once() -> TestResult {
    scenario(
        "framed_harmony_stance_persists_and_duplicate_pays_once",
        "monk",
        SpellTarget::None,
        (CommandStatus::Accepted, SpellCastDisposition::Cast),
        false,
    )
}

#[test]
fn framed_harmony_stance_rejects_attack_target_without_payment() -> TestResult {
    scenario(
        "framed_harmony_stance_rejects_attack_target_without_payment",
        "monk",
        SpellTarget::AttackTarget,
        (CommandStatus::Rejected, SpellCastDisposition::Rejected),
        false,
    )
}

#[test]
fn framed_harmony_stance_refuses_knight_without_payment() -> TestResult {
    scenario(
        "framed_harmony_stance_refuses_knight_without_payment",
        "knight",
        SpellTarget::None,
        (CommandStatus::Accepted, SpellCastDisposition::NotAvailable),
        false,
    )
}

#[test]
fn harmony_stance_interrupted_after_commit_recovers_and_pays_once() -> TestResult {
    scenario(
        "harmony_stance_interrupted_after_commit_recovers_and_pays_once",
        "monk",
        SpellTarget::None,
        (CommandStatus::Accepted, SpellCastDisposition::Cast),
        true,
    )
}

fn scenario(
    name: &'static str,
    vocation: &'static str,
    target: SpellTarget,
    expected: (CommandStatus, SpellCastDisposition),
    interrupt: bool,
) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            run(async move |admin| {
                Box::pin(exercise(admin, name, vocation, target, expected, interrupt)).await
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| format!("{name} worker panicked"))??;
    Ok(())
}

async fn exercise(
    admin: String,
    name: &str,
    vocation: &str,
    target: SpellTarget,
    expected: (CommandStatus, SpellCastDisposition),
    interrupt: bool,
) -> TestResult {
    reset();
    let h = Harness::create_with_admission_seed(admin, "f_c11_stance", true, false).await?;
    prepare_current_session(&h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let (generation, _) = production_generation_with_pin(deps.admitted.world_id, "content-1")?;
    let active = generation.active().ok_or("active generation")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;
    deps.spells = native.spell_book().clone();
    let mut owner = deps.owner(&h, &authority);
    owner.active_generation = Some(active);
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
    owner.premium_coordinator = Some(&premium);
    let mut admitted = deps.admitted;
    let session = admitted.game_session_id;
    let actor = deps.actor;
    owner.admit_progression_session(&mut admitted).await;
    let (facts, build) = initialize_build(&owner, session, vocation, 90).await?;
    let fence = current_fence(&owner, session).await?;
    admitted.item_fence = Some(fence.item_fence());
    {
        let mut runtime = deps.runtime.lock().await;
        runtime
            .initialize_first_entry_position(actor)
            .map_err(debug)?;
        runtime
            .bind_attacker_lease(
                actor,
                session,
                CharacterLease::new(
                    crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                        .map_err(debug)?,
                    fence.character_lease_generation,
                )
                .map_err(debug)?,
            )
            .map_err(debug)?;
        let mut states = owner.states.spell_states.lock().await;
        assert!(
            states
                .initialize(&runtime, actor, session, facts, (0, 0), owner.owner_now())
                .is_some()
        );
        assert!(states.load_owned_build(&runtime, actor, session, &build));
    }
    let spell = (1..=u32::try_from(deps.spells.source_len())?)
        .filter_map(NonZeroU32::new)
        .find(|index| {
            deps.spells
                .source_indexed(*index)
                .is_some_and(|(spell, active)| {
                    active && spell.key == "candidate:spell/virtue_of_harmony"
                })
        })
        .ok_or("active native Harmony slot")?;
    let (_, before) = owner
        .observe_vitals(actor, session)
        .await
        .ok_or("vitals before cast")?;
    let intent = SpellCastIntent {
        spell,
        target,
        aim_at_target: false,
    };
    if interrupt {
        owner.refresh_and_apply_spell_access(actor, session).await;
        let pause = Arc::new((Notify::new(), Notify::new()));
        let mut cast = Box::pin(owner.cast_stance_with_readback_pause(
            actor,
            session,
            admitted.continuity.next_command_id,
            intent,
            Arc::clone(&pause),
        ));
        tokio::time::timeout(Duration::from_secs(20), async {
            tokio::select! {
                () = pause.0.notified() => Ok(()),
                outcome = &mut cast => Err(format!("stance ended before its durable receipt: {outcome:?}")),
            }
        }).await??;
        drop(cast);
        let stored = h
            .root
            .read_character_stance(&authority, fence.character_id)
            .await
            .map_err(debug)?;
        assert_eq!(stored.key(), Some("virtue_of_harmony"));
        let runtime = deps.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        let retained = states
            .get(&runtime, actor, session)
            .ok_or("interrupted player")?;
        assert!(retained.pending_stance().is_some());
        assert_eq!(retained.vitals(), before);
    }
    let command = (
        COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
        encode_spell_cast_intent(&intent),
    );
    let (replies, _) = exchange(
        &owner,
        &mut admitted,
        &[command.clone(), command],
        true,
        false,
    )
    .await?;
    let [(status, payload), (replay_status, _)] = replies.as_slice() else {
        return Err("expected terminal cast and duplicate replies".into());
    };
    assert_eq!(
        (*status, decode_spell_cast_result(payload).map_err(debug)?),
        expected
    );
    assert_eq!(*replay_status, CommandStatus::DuplicateReplay);

    let committed = expected.1 == SpellCastDisposition::Cast;
    let (_, after) = owner
        .observe_vitals(actor, session)
        .await
        .ok_or("vitals after cast")?;
    // https://www.tibiawiki.com.br/wiki/Virtue_of_Harmony lists the 210 mana cost.
    assert_eq!(
        after,
        ActorVitals {
            mana: before.mana - if committed { 210 } else { 0 },
            ..before
        }
    );
    let stored = h
        .root
        .read_character_stance(&authority, fence.character_id)
        .await
        .map_err(debug)?;
    assert_eq!(stored.key(), committed.then_some("virtue_of_harmony"));
    let mut reloaded =
        crate::spell::cast::PlayerSpellState::new(facts, 0, 0).ok_or("reloaded state")?;
    reloaded
        .load_owned_stance(&stored, &deps.spells)
        .map_err(debug)?;
    assert_eq!(
        reloaded.standard_stance(),
        committed.then_some(StandardStance::Harmony)
    );
    assert_eq!(
        h.root
            .read_character_build_state(&authority, fence.character_id)
            .await
            .map_err(debug)?,
        build
    );
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_stance_receipts WHERE character_id=encode($1,'hex')::uuid")
        .bind(fence.character_id.as_bytes().as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(count, i64::from(committed));
    drop(owner);
    drop(authority);
    drop(seal);
    h.cleanup().await?;
    eprintln!("POSTGRES_CASE_COMPLETED {name}");
    Ok(())
}
