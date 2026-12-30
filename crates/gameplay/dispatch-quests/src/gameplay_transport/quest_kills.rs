//! Source personal kill counters ride the existing native death queue and revision slot.

use crate::durability::DurabilityError;
use crate::durability::character_progression::{
    CharacterProgressionError, ExperienceRewardOccurrence,
};
use crate::durability::quest_state::{QuestCause, QuestTransitionOutcome};
use crate::gameplay_transport::host::{QuestHost, QuestOwner};
use oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::PendingKillSettlement;
use oteryn_gameplay_dispatch_core::gameplay_transport::owner_copy::Part;
use oteryn_gameplay_dispatch_core::gameplay_transport::quest_kills::Recipient;
use std::sync::Arc;

pub async fn settle(
    owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
    entry: &PendingKillSettlement,
) -> Result<(), DurabilityError> {
    if oteryn_gameplay_quests::quest::source_deaths::overlord(&entry.creature).is_some() {
        return Ok(()); // The frozen group joins the native XP/death transaction instead.
    }
    // Encounter-only counters are absent from ordinary creature discovery.
    // Their admitted phase owner already froze exact recipients on this death;
    // the durable writer still revalidates each counter and its full source fence.
    if !owner.quest_catalogue.as_deref().map_or_else(
        || oteryn_gameplay_quests::quest::native_kills::tracks_creature(&entry.creature),
        |catalogue| {
            oteryn_gameplay_quests::quest::native_kills::tracks_creature_for(
                catalogue,
                &entry.creature,
            )
        },
    ) && !oteryn_gameplay_quests::quest::source_deaths::tracks_creature(&entry.creature)
        && entry
            .grizzly
            .as_ref()
            .is_none_or(|frozen| frozen.native.is_empty())
    {
        return Ok(());
    }
    let Some(frozen) = &entry.grizzly else {
        return Err(DurabilityError::CommitRejected);
    };
    if frozen.native.is_empty() {
        return Ok(());
    }
    let Some(catalogue) = &owner.quest_catalogue else {
        return Err(DurabilityError::CommitRejected);
    };
    let Ok(occurrence) = ExperienceRewardOccurrence::from_bytes(entry.facts.occurrence) else {
        return Err(DurabilityError::CommitRejected);
    };
    let principal = entry.facts.principal;
    let needs_peer_admission = |recipient: &Recipient| {
        &recipient.character != principal.character.as_bytes()
            && oteryn_gameplay_quests::quest::source_deaths::rule(&recipient.death.transition)
                .is_some_and(|rule| rule.top_damage_party)
    };
    if frozen.native.iter().any(needs_peer_admission) {
        resolve_source_party(owner, entry, frozen).await?;
    }
    for (index, recipient) in frozen.native.iter().enumerate() {
        if needs_peer_admission(recipient)
            && !frozen
                .source_party
                .get()
                .is_some_and(|roster| roster.contains(&recipient.character))
        {
            continue;
        }
        let Some(fence) = owner.current_quest_fence_durable(recipient.session).await? else {
            continue;
        };
        if fence.character_id.as_bytes() != &recipient.character
            || fence.character_lease_generation != recipient.lease_generation
        {
            continue;
        }
        {
            let runtime = owner.runtime.lock().await;
            if runtime.owner_fence().is_err()
                || !runtime
                    .bound_attacker_lease(recipient.actor, recipient.session)
                    .is_ok_and(|lease| {
                        lease.character_id().as_bytes() == &recipient.character
                            && lease.generation() == recipient.lease_generation
                    })
            {
                continue;
            }
        }
        let mut death = recipient.death.clone();
        if oteryn_gameplay_quests::quest::source_deaths::rule(&death.transition)
            .is_some_and(|rule| rule.highest_experience_only)
        {
            use crate::durability::quest_state::native_kills::NativeDeathSource;
            let NativeDeathSource::Source(source) = &mut death.source else {
                continue;
            };
            if frozen.highest_experience.get() != Some(&Some(recipient.character)) {
                continue;
            }
            source.top_damage_character = Some(recipient.character);
        }
        if !death.qualify_outfit(
            catalogue,
            owner
                .active_generation
                .and_then(|active| active.native_gameplay()),
        ) {
            continue;
        }
        let consumes_worn =
            oteryn_gameplay_quests::quest::native_kills::counter_for(catalogue, &death.transition)
                .and_then(|counter| counter.outfit_reward)
                .is_some_and(|reward| !reward.consume_equipped.is_empty());
        // The reward takes worn items. The kill is settled again later if it must wait.
        let writing = if consumes_worn {
            let writing = owner.states.server_item_write(
                recipient.session,
                Part::Worn,
                oteryn_gameplay_dispatch_core::gameplay_transport::channel_journal::Unsaved::RefuseAny,
            );
            Some(writing.ok_or(DurabilityError::Unavailable)?)
        } else {
            None
        };
        let mut slot = owner.revision_sequencer.acquire(fence.character_id).await;
        let outcome = slot
            .commit_native_quest_kill_with_admission(
                owner.root,
                owner.character,
                owner.holder,
                fence,
                QuestCause::CreatureDeath(occurrence),
                &death,
                Arc::clone(catalogue),
                &owner.premium_coordinator,
                owner
                    .active_generation
                    .and_then(|generation| generation.native_gameplay()),
            )
            .await;
        drop(writing);
        drop(slot);
        if let Ok(QuestTransitionOutcome::Committed(receipt)) = &outcome
            && let Some((species, npc)) =
                oteryn_gameplay_quests::quest::native_kills::spike_task(&receipt.transition_key)
            && let Some(counter) =
                oteryn_gameplay_quests::quest::native_kills::counter(&receipt.transition_key)
            && let Some(change) = receipt
                .changes
                .iter()
                .find(|change| change.track == counter.track)
        {
            owner.states.chat.push_quest_feedback(
                recipient.session,
                &format!("You have slayed {} out of 7 {species}.", change.after),
            );
            if change.after == counter.maximum {
                owner.states.chat.push_quest_feedback(
                    recipient.session,
                    &KILL_FEEDBACK.completed.replace("{npc}", npc),
                );
            }
        }
        if let Ok(
            QuestTransitionOutcome::Committed(receipt)
            | QuestTransitionOutcome::AlreadyCommitted(receipt),
        ) = &outcome
            && let Some(hunt) =
                oteryn_gameplay_quests::quest::kill_objectives::party_hunt(&receipt.transition_key)
            && let Some((track, maximum)) = hunt.counter
            && let Some(change) = receipt.changes.iter().find(|change| change.track == track)
        {
            // A later recipient or ordinary reward can retry this same queued death.
            let feedback = frozen.spike_feedback.get_or_init(|| {
                frozen
                    .native
                    .iter()
                    .map(|_| std::sync::OnceLock::new())
                    .collect()
            });
            feedback[index].get_or_init(|| {
                let (species, npc) = match hunt.creature {
                    key if key == KILL_FEEDBACK.demon_skeleton.0 => (
                        KILL_FEEDBACK.demon_skeleton.1,
                        KILL_FEEDBACK.demon_skeleton.2,
                    ),
                    key if key == KILL_FEEDBACK.crystalcrusher.0 => (
                        KILL_FEEDBACK.crystalcrusher.1,
                        KILL_FEEDBACK.crystalcrusher.2,
                    ),
                    key if key == KILL_FEEDBACK.drillworm.0 => {
                        (KILL_FEEDBACK.drillworm.1, KILL_FEEDBACK.drillworm.2)
                    }
                    _ => unreachable!("known Spike hunt"),
                };
                owner.states.chat.push_quest_feedback(
                    recipient.session,
                    &KILL_FEEDBACK
                        .progress
                        .replace("{}", &change.after.to_string())
                        .replace("{maximum}", &maximum.to_string())
                        .replace("{species}", species),
                );
                if change.after == maximum {
                    owner.states.chat.push_quest_feedback(
                        recipient.session,
                        &KILL_FEEDBACK.completed.replace("{npc}", npc),
                    );
                }
            });
        }
        match outcome {
            Ok(
                QuestTransitionOutcome::Committed(receipt)
                | QuestTransitionOutcome::AlreadyCommitted(receipt),
            ) => {
                if receipt.completes {
                    let mut runtime = owner.runtime.lock().await;
                    if owner
                        .states
                        .quest_callbacks
                        .complete_native_quest(
                            &mut runtime,
                            &receipt,
                            recipient.session,
                            recipient.death.observed_revision,
                        )
                        .is_err()
                    {
                        runtime.retire_owner_cycle();
                        return Err(DurabilityError::CommitRejected);
                    }
                }
                if consumes_worn {
                    owner
                        .states
                        .timed_items
                        .sessions
                        .lock()
                        .await
                        .entry(recipient.session)
                        .or_default()
                        .refresh_equipment = true;
                    owner
                        .states
                        .attack
                        .lock()
                        .await
                        .forget_weapon(recipient.actor, recipient.session);
                    owner
                        .states
                        .item_deadline_epoch
                        .fetch_add(1, std::sync::atomic::Ordering::Release);
                }
                owner.refresh_quest_session(recipient.session, false).await;
                if let Some(rule) =
                    oteryn_gameplay_quests::quest::source_deaths::rule(&recipient.death.transition)
                    && let Some(destination) = rule.reward_destination
                    && !publish_reward_arrival(owner, recipient, destination, |from| {
                        rule.recipient([from.x, from.y, -i32::from(from.floor)], false)
                    })
                    .await
                {
                    return Err(DurabilityError::CommitRejected);
                }
                // Crystal's Pythius kill script moves the live top damager to the reward room.
                if receipt.transition_key == KILL_FEEDBACK.pythius_transition
                    && recipient.character == *entry.facts.top_damage_character.as_bytes()
                    && !publish_reward_arrival(
                        owner,
                        recipient,
                        oteryn_gameplay_quests::quest::world_callbacks::Position {
                            x: KILL_FEEDBACK.reward.0,
                            y: KILL_FEEDBACK.reward.1,
                            floor: KILL_FEEDBACK.reward.2,
                        },
                        |from| {
                            from.floor == -i16::from(KILL_FEEDBACK.reward.2)
                                && (KILL_FEEDBACK.room_x.0..=KILL_FEEDBACK.room_x.1)
                                    .contains(&from.x)
                                && (KILL_FEEDBACK.room_y.0..=KILL_FEEDBACK.room_y.1)
                                    .contains(&from.y)
                        },
                    )
                    .await
                {
                    // The kill receipt is durable; a failed room transport does not
                    // reject the settlement of the remaining recipients.
                    oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(
                        "quest_kill_reward_transport_failed key=pythius",
                    );
                }
            }
            Ok(QuestTransitionOutcome::Refused(_) | QuestTransitionOutcome::ObligationClosed) => {}
            Err(
                error @ (CharacterProgressionError::Unavailable(_)
                | CharacterProgressionError::CharacterRevisionMismatch),
            ) => {
                owner.schedule_quest_refresh(recipient.session);
                return Err(oteryn_gameplay_dispatch_core::gameplay_transport::kill_reward::progression_failure(error));
            }
            Err(error) => oteryn_gameplay_dispatch_core::gameplay_transport::operator_event(
                &format!("quest_kill_refused reason={error:?}"),
            ),
        }
    }
    Ok(())
}

pub async fn resolve_source_party(
    owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
    entry: &PendingKillSettlement,
    frozen: &oteryn_gameplay_dispatch_core::gameplay_transport::grizzly_kills::FrozenGrizzlyDeath,
) -> Result<(), DurabilityError> {
    let principal = entry.facts.principal;
    if frozen.source_party.get().is_none()
        && let Some(party_at_death) = frozen.source_party_at_death
    {
        let party = match owner.current_quest_fence_durable(principal.session).await? {
            Some(fence)
                if fence.character_id.as_bytes() == principal.character.as_bytes()
                    && fence.character_lease_generation == principal.lease_generation
                    && fence.runtime_scope == entry.facts.death.runtime_scope()
                    && fence.scope_ownership_generation
                        == entry.facts.death.scope_ownership_generation() =>
            {
                owner
                    .root
                    .read_source_death_party(
                        owner.character,
                        owner.holder,
                        fence.item_fence(),
                        entry.facts.died_at_unix_ms,
                        party_at_death,
                    )
                    .await?
            }
            _ => Vec::new(),
        };
        let _ = frozen.source_party.set(party);
    }
    Ok(())
}

pub async fn publish_reward_arrival(
    owner: &QuestOwner<'_, '_, '_, '_, impl QuestHost>,
    recipient: &Recipient,
    destination: oteryn_gameplay_quests::quest::world_callbacks::Position,
    in_reward_source: impl FnOnce(crate::foundation::MovementLocalPosition) -> bool,
) -> bool {
    let Some(map) = owner.bundle_map() else {
        return false;
    };
    let mut runtime = owner.runtime.lock().await;
    let mut states = owner.states.spell_states.lock().await;
    let actor = recipient.actor;
    let session = recipient.session;
    if states.is_dead(actor)
        || !runtime
            .bound_attacker_lease(actor, session)
            .is_ok_and(|lease| {
                lease.character_id().as_bytes() == &recipient.character
                    && lease.generation() == recipient.lease_generation
            })
    {
        return true;
    }
    let Ok(expected) = runtime.read_actor_position(actor) else {
        return false;
    };
    let from = expected.position();
    if !in_reward_source(from) {
        return true;
    }
    let to = crate::foundation::MovementLocalPosition {
        x: i32::from(destination.x),
        y: i32::from(destination.y),
        floor: -i16::from(destination.floor),
    };
    let doors = crate::map::floor::BundleDoors(&map.facts);
    let Ok(proof) = crate::map::floor::prepare_quest_encounter_ejection(
        &runtime,
        owner.movement_cells(),
        actor,
        session,
        expected,
        to,
        &doors,
    ) else {
        return false;
    };
    let Ok(arrival) = runtime.commit_source_step(proof) else {
        return false;
    };
    states.stage_special_movement_step(
        &runtime,
        map,
        actor,
        session,
        owner.owner_now().get(),
        Some(from),
        arrival.position(),
        None,
    );
    true
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KillFeedback<'a> {
    pub demon_skeleton: (&'a str, &'a str, &'a str),
    pub crystalcrusher: (&'a str, &'a str, &'a str),
    pub drillworm: (&'a str, &'a str, &'a str),
    pub defeated: &'a str,
    pub pythius_transition: &'a str,
    pub room_x: (i32, i32),
    pub room_y: (i32, i32),
    pub reward: (u16, u16, i8),
    pub progress: &'a str,
    pub completed: &'a str,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
pub static KILL_FEEDBACK: std::sync::LazyLock<KillFeedback<'static>> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!(
            "../../../../../content/quests/kill-feedback.json"
        ))
        .expect("invalid kill-feedback content")
    });

#[test]
pub fn loads_kill_feedback() {
    assert!(KILL_FEEDBACK.room_x.0 <= KILL_FEEDBACK.room_x.1);
}
