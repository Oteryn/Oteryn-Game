//! Server-owned eligible-time sampling. The spell lane serializes equipment moves,
//! checkpoints and release; no client command or capability advances these clocks.
use super::ComposedFreshAdmission;
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::imbuement::{EquippedImbuement, ImbuementCheckpoint, ImbuementElapsed};
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::foundation::{ChannelRuntimeV1, ExactActorRef, GameSessionId};
use sha2::{Digest, Sha256};

pub(super) struct ImbuementClock {
    pub(super) revision: u64,
    at_ms: u64,
    observed: Vec<EquippedImbuement>,
    pub(super) pending: Option<ImbuementCheckpoint>,
    serial: u64,
}

fn uuid(bytes: &[u8; 16]) -> String {
    let h: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &h[..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..]
    )
}

pub(super) fn retain_available_imbuements(
    worn: &mut Vec<EquippedImbuement>,
    pending: &ImbuementCheckpoint,
) {
    // Occurrences identify individual applications, including reused slots.
    worn.retain(|imbuement| {
        let occurrence = uuid(&imbuement.occurrence);
        !pending
            .changes
            .iter()
            .any(|change| change.occurrence == occurrence)
    });
}

#[cfg(test)]
#[test]
fn failed_checkpoint_suspends_only_pending_imbuement_occurrences() {
    let featherweight = EquippedImbuement {
        item: [1; 16],
        slot: 0,
        category: 8,
        tier: 1,
        remaining_ms: 5_000,
        occurrence: [2; 16],
    };
    let slash = EquippedImbuement {
        item: [3; 16],
        category: 19,
        occurrence: [4; 16],
        ..featherweight.clone()
    };
    let pending = ImbuementCheckpoint {
        transaction_id: [5; 16],
        changes: vec![ImbuementElapsed {
            item: uuid(&featherweight.item),
            occurrence: uuid(&featherweight.occurrence),
            before_ms: 5_000,
            after_ms: 3_000,
        }],
    };
    let mut worn = vec![featherweight.clone(), slash.clone()];
    retain_available_imbuements(&mut worn, &pending);
    assert_eq!(worn, [slash]);

    let replacement = EquippedImbuement {
        occurrence: [6; 16],
        ..featherweight
    };
    let mut worn = vec![replacement.clone()];
    retain_available_imbuements(&mut worn, &pending);
    assert_eq!(worn, [replacement]);
}

impl ComposedFreshAdmission<'_, '_, '_> {
    /// Prove the staged read still belongs to the same actor, scope, lease and transport.
    pub(super) async fn imbuement_fence_scope(
        &self,
        runtime: &ChannelRuntimeV1,
        actor: ExactActorRef,
        fence: CurrentCharacterItemFence,
    ) -> Option<bool> {
        runtime.owner_fence().ok()?;
        let session = fence.game_session_id;
        let (scope, generation, lease, house) =
            if let Ok(state) = runtime.house_actor_state(actor, session) {
                (state.scope, state.generation, state.lease, true)
            } else {
                // Checkpointing also serves the physically retained reconnect-grace actor.
                let (held_session, lease) = runtime.present_player_lease(actor).ok()?;
                if held_session != session {
                    return None;
                }
                let binding = runtime.binding();
                (
                    binding.runtime_scope(),
                    binding.scope_generation(),
                    lease,
                    false,
                )
            };
        if scope != fence.runtime_scope
            || generation != fence.scope_ownership_generation
            || lease.character_id().as_bytes() != fence.character_id.as_bytes()
            || lease.generation() != fence.character_lease_generation
        {
            return None;
        }
        self.states
            .spell_states
            .lock()
            .await
            .current_cooldown_transport(actor, session, fence.connection_generation.get())
            .then_some(house)
    }

    #[cfg(test)]
    pub(super) async fn checkpoint_imbuement_equipment(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        fence: CurrentCharacterGameplayFence,
    ) -> bool {
        self.checkpoint_imbuement_equipment_with_snapshot(actor, session, fence)
            .await
            .is_ok()
    }

    /// Called under the spell lane. The timed equipment owner can project the fenced sample
    /// if the write fails.
    /// Other failures provide no worn imbuements for the fallback projection.
    pub(super) async fn checkpoint_imbuement_equipment_with_snapshot(
        &self,
        actor: ExactActorRef,
        session: GameSessionId,
        fence: CurrentCharacterGameplayFence,
    ) -> Result<(), Vec<EquippedImbuement>> {
        loop {
            let now = u64::try_from(self.clock_origin.elapsed().as_millis()).unwrap_or(u64::MAX);
            let Some(combat) = self.observe_actor_combat_state(actor, session).await else {
                return Err(Vec::new());
            };
            if fence.game_session_id != session {
                return Err(Vec::new());
            }
            let item_fence = fence.item_fence();
            let timed = &self.states.timed_items;
            let (house, revision) = {
                let runtime = self.runtime.lock().await;
                let Some(house) = self
                    .imbuement_fence_scope(&runtime, actor, item_fence)
                    .await
                else {
                    return Err(Vec::new());
                };
                let revision = timed
                    .imbuement_clocks()
                    .get(&session)
                    .map(|clock| clock.revision);
                (house, revision)
            };
            let house_origin = house.then(|| *self.channel_id.as_bytes());
            let observed = match house_origin {
                Some(origin) => {
                    self.root
                        .read_house_worn_imbuements(self.character, self.holder, fence, origin)
                        .await
                }
                None => {
                    self.root
                        .read_worn_imbuements(self.character, self.holder, fence)
                        .await
                }
            };
            let Ok(observed) = observed else {
                return Err(Vec::new());
            };
            let (pending, revision, has_equipment_effects) = {
                let runtime = self.runtime.lock().await;
                if self
                    .imbuement_fence_scope(&runtime, actor, item_fence)
                    .await
                    != Some(house)
                {
                    return Err(Vec::new());
                }
                let mut clocks = timed.imbuement_clocks();
                if clocks.get(&session).map(|clock| clock.revision) != revision {
                    continue;
                }
                let revision = timed.next_imbuement_revision();
                let has_equipment_effects = observed
                    .iter()
                    .chain(clocks.get(&session).into_iter().flat_map(|c| &c.observed))
                    .any(|b| matches!(b.category, 0 | 2..=7 | 9..=25));
                let clock = clocks.entry(session).or_insert_with(|| ImbuementClock {
                    at_ms: now,
                    observed: observed.clone(),
                    pending: None,
                    serial: 0,
                    revision,
                });
                if clock.pending.is_none() {
                    let elapsed = now.saturating_sub(clock.at_ms).min(72_000_000);
                    let changes = observed
                        .iter()
                        .filter_map(|b| {
                            let previous = clock
                                .observed
                                .iter()
                                .find(|old| old.item == b.item && old.occurrence == b.occurrence)?;
                            // New or replaced lifetimes start now. A committed external checkpoint
                            // is authoritative; never overwrite it with an older in-memory budget.
                            if previous.remaining_ms != b.remaining_ms
                                || (b.remaining_ms > 0
                                    && (elapsed == 0
                                        || !oteryn_gameplay_items::imbuement::consumes_elapsed(
                                            b.category,
                                            combat.in_fight,
                                        )))
                            {
                                return None;
                            }
                            Some(ImbuementElapsed {
                                item: uuid(&b.item),
                                occurrence: uuid(&b.occurrence),
                                before_ms: b.remaining_ms,
                                after_ms: b
                                    .remaining_ms
                                    .saturating_sub(u32::try_from(elapsed).ok()?),
                            })
                        })
                        .collect::<Vec<_>>();
                    if !changes.is_empty() {
                        let Some(serial) = clock.serial.checked_add(1) else {
                            return Err(Vec::new());
                        };
                        clock.serial = serial;
                        let digest: [u8; 32] = Sha256::new()
                            .chain_update(b"oteryn:imbuement-checkpoint:v2")
                            .chain_update(session.as_bytes())
                            .chain_update(self.holder.fact().registration_revision().to_be_bytes())
                            .chain_update(fence.connection_generation.get().to_be_bytes())
                            .chain_update(now.to_be_bytes())
                            .chain_update(serial.to_be_bytes())
                            .finalize()
                            .into();
                        let mut transaction_id = [0; 16];
                        transaction_id.copy_from_slice(&digest[..16]);
                        transaction_id[6] = (transaction_id[6] & 15) | 0x70;
                        transaction_id[8] = (transaction_id[8] & 63) | 0x80;
                        clock.pending = Some(ImbuementCheckpoint {
                            transaction_id,
                            changes,
                        });
                    }
                }
                clock.revision = revision;
                if clock.pending.is_none() {
                    clock.at_ms = now;
                    clock.observed = observed.clone();
                }
                (clock.pending.clone(), revision, has_equipment_effects)
            };
            if let Some(request) = pending {
                let write = self
                    .root
                    .checkpoint_imbuements_in_scope(
                        self.character,
                        self.holder,
                        fence,
                        request.clone(),
                        house_origin,
                    )
                    .await;
                let runtime = self.runtime.lock().await;
                if self
                    .imbuement_fence_scope(&runtime, actor, item_fence)
                    .await
                    != Some(house)
                {
                    return Err(Vec::new());
                }
                let mut clocks = timed.imbuement_clocks();
                let Some(clock) = clocks
                    .get_mut(&session)
                    .filter(|clock| clock.revision == revision)
                else {
                    continue;
                };
                if write.is_err() {
                    return Err(observed);
                }
                // Replay is resolved before accepting a new baseline. Failure time is paused;
                // a successful but unacknowledged write cannot consume a second interval.
                clock.observed = observed;
                for b in &mut clock.observed {
                    if let Some(change) = request
                        .changes
                        .iter()
                        .find(|d| d.occurrence == uuid(&b.occurrence))
                    {
                        b.remaining_ms = change.after_ms;
                    }
                }
                clock.pending = None;
                clock.at_ms = now;
                clock.revision = timed.next_imbuement_revision();
            }
            if !has_equipment_effects {
                return Ok(());
            }
            return self
                .refresh_clock_equipment_effects(
                    actor,
                    session,
                    fence.item_fence(),
                    house_origin.is_some(),
                )
                .await
                .is_ok_and(|installed| installed || house_origin.is_some())
                .then_some(())
                .ok_or_else(Vec::new);
        }
    }
}

#[cfg(test)]
impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) fn seed_pending_imbuement_for_test(
        &self,
        session: GameSessionId,
        pending: ImbuementCheckpoint,
    ) {
        let timed = &self.states.timed_items;
        let mut clocks = timed.imbuement_clocks();
        clocks.insert(
            session,
            ImbuementClock {
                revision: timed.next_imbuement_revision(),
                at_ms: 0,
                observed: Vec::new(),
                pending: Some(pending),
                serial: 1,
            },
        );
    }
}
