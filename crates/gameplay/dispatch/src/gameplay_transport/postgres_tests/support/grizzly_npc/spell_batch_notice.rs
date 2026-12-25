//! Two lethal effects in one spell advance the hunt counter without a quest notice.
use super::{
    AdmittedSession, ComposedFreshAdmission, FreshAdmissionAuthority, ReconciledCharacterAuthority,
    TestResult, debug, quest, value,
};
use crate::foundation::{CommandId, CommandRef, MovementLocalPosition};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;

pub(super) async fn spell_batch_notice(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    authority: &ReconciledCharacterAuthority<'_, '_>,
) -> TestResult {
    use crate::foundation::runtime_actor_spell_types::{
        OwnerCombatBatch, OwnerCombatChange, OwnerCombatEffect, SpellOccurrenceBinding,
    };

    assert!(owner.server_messages_joined(*admitted));
    let actor = admitted.runtime_actor.ok_or("hunter")?;
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    assert!(
        owner
            .refresh_source_party_presence(actor, admitted.game_session_id)
            .await
    );
    let native = owner
        .active_generation
        .and_then(|content| content.native_gameplay())
        .ok_or("native")?;
    let counter = quest::KILL_COUNTER_BASE + 1;
    assert_eq!(
        value(owner, authority, quest::QUEST_STORAGE_BASE + 1).await?,
        1
    );
    assert_eq!(value(owner, authority, counter).await?, 0);
    let now = owner.owner_now();
    {
        let mut runtime = owner.runtime.lock().await;
        native
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
        let creature = quest::task(1).ok_or("crocodile task")?.creatures[0]
            .key
            .as_str();
        let health = runtime
            .companion_policy(creature)
            .map_err(debug)?
            .maximum_health;
        let position = runtime
            .read_actor_position(actor)
            .map_err(debug)?
            .position();
        let lease = runtime
            .bound_attacker_lease(actor, admitted.game_session_id)
            .map_err(debug)?;
        let mut effects = Vec::new();
        for sub_ordinal in 0..2 {
            let target = runtime
                .admit_encounter_actor(
                    creature,
                    health,
                    MovementLocalPosition {
                        x: position.x + if sub_ordinal == 0 { 1 } else { -1 },
                        ..position
                    },
                )
                .map_err(|error| format!("admit crocodile {sub_ordinal}: {error:?}"))?;
            runtime
                .install_creature_policy(target, creature)
                .map_err(debug)?;
            effects.push(OwnerCombatEffect {
                target,
                sub_ordinal,
                change: OwnerCombatChange::Damage {
                    target_atom: runtime.creature_spell_target_atom(target).map_err(debug)?,
                    magnitude: health,
                },
            });
        }
        let batch = OwnerCombatBatch {
            caster: actor,
            attacker: lease.character_id(),
            current_lease_generation: lease.generation(),
            command: CommandRef::new(admitted.game_session_id, CommandId::new(91).map_err(debug)?),
            occurrence: SpellOccurrenceBinding {
                id: "grizzly:two-lethal-targets".into(),
                revisions: ["r1", "r1", "r1", "r1", "r1"].map(str::to_owned),
            },
            binding: b"grizzly-two-lethal-targets".to_vec(),
            anchor: None,
            now_us: Some(now),
            now_ms: now.get() / 1000,
            effects,
            deferred: None,
        };
        let staged = runtime.stage_spell_batch(&batch).map_err(debug)?;
        let receipt = runtime.commit_spell_batch(staged).map_err(debug)?;
        assert_eq!(
            receipt
                .effects
                .iter()
                .filter(|effect| effect.health.is_some_and(|health| health.health_after == 0))
                .count(),
            2
        );
        let states = owner.states.spell_states.lock().await;
        let attack = owner.states.attack.lock().await;
        owner.record_spell_kills_locked(
            &attack,
            &states,
            &mut runtime,
            [&receipt, &receipt].into_iter(),
        );
    }
    super::questpc8_campaign::drain_lethal(owner, admitted).await?;
    assert_eq!(value(owner, authority, counter).await?, 2);
    let messages: Vec<_> = std::iter::from_fn(|| owner.take_server_notice(*admitted))
        .map(|notice| notice.message)
        .collect();
    // Each corpse reports its own loot; no quest notice joins the two reports.
    assert_eq!(messages.len(), 2, "{messages:?}");
    assert!(
        messages.iter().all(|message| matches!(
            message,
            oteryn_protocol_oteryn::zones_nologout::ServerMessage::StatusText(text)
                if text.starts_with("Loot of a crocodile: ")
        )),
        "{messages:?}"
    );
    eprintln!("POSTGRES_CASE_COMPLETED grizzly_two_lethal_spell_targets_only_advance_the_tracker");
    Ok(())
}
