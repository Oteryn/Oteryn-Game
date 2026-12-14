//! The owner-facing producer and connection reads. All live reads use their runtime guard.
use super::*;
use crate::combat::CapturedRewardPrincipal;
use crate::content::{ReferenceItemField::Known, native_gameplay::NativeGameplayState};
use crate::durability::{
    DurabilityError,
    admission_journal::party_target_binding::{
        CurrentVisibleActorObservation, observe_current_visible_actor_for_source_read,
    },
    spell_item_transaction as item_tx,
    spell_owner_commit::SpellLanePermit,
    world_party::read_world_party_views_for_observations_in_transaction,
};
use crate::gameplay_transport::{
    ComposedFreshAdmission, connection::AdmittedSession, raid_notices::ServerMessageHub,
};
use oteryn_gameplay_entities::PartySnapshot;
use oteryn_protocol_oteryn::zones_nologout::{MAX_SERVER_MOTD_BYTES, ServerMessage};

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(in crate::gameplay_transport) async fn analyser_snapshot(
        &self,
        admitted: AdmittedSession,
    ) -> Option<bool> {
        let actor = admitted.runtime_actor?;
        let runtime = self.runtime.lock().await;
        if runtime
            .player_control_facts(actor, admitted.game_session_id)
            .is_err()
            && runtime
                .house_player_control_facts(actor, admitted.game_session_id)
                .is_err()
        {
            return None;
        }
        let mut spells = self.states.spell_states.lock().await;
        spells.analyser = Arc::clone(&self.states.analyser);
        self.states.analyser.snapshot_attributed(
            actor,
            admitted.game_session_id,
            admitted.continuity.connection_generation,
            self.active_generation
                .and_then(|g| g.native_gameplay())
                .and_then(|n| n.item_index())
                .cloned(),
            admitted
                .continuity
                .selected_capabilities
                .contains(oteryn_protocol_oteryn::analyser::CAPABILITY_ANALYSER_HIT_ATTRIBUTION_V1),
            admitted
                .continuity
                .selected_capabilities
                .contains(oteryn_protocol_oteryn::analyser::CAPABILITY_ANALYSER_CHARM_SOURCE_V1),
        )
    }

    pub(in crate::gameplay_transport) async fn analyser_next(
        &self,
        admitted: AdmittedSession,
    ) -> Option<Vec<u8>> {
        let actor = admitted.runtime_actor?;
        let runtime = self.runtime.lock().await;
        if runtime
            .player_control_facts(actor, admitted.game_session_id)
            .is_err()
            && runtime
                .house_player_control_facts(actor, admitted.game_session_id)
                .is_err()
        {
            return None;
        }
        self.states.analyser.next(
            actor,
            admitted.game_session_id,
            admitted.continuity.connection_generation,
        )
    }

    pub(in crate::gameplay_transport) async fn analyser_receipts(
        &self,
        target: ExactActorRef,
    ) -> Arc<Mutex<DeathReceipts>> {
        let runtime = self.runtime.lock().await;
        self.states
            .attack
            .lock()
            .await
            .kills()
            .analyser_receipts(&runtime, target)
    }

    pub(in crate::gameplay_transport) async fn analyser_loot(
        &self,
        permit: &SpellLanePermit,
        entry: &crate::gameplay_transport::kill_reward::PendingKillSettlement,
        committed: &[(
            crate::durability::item_mint::CommittedItemMint,
            crate::combat::LootDefinitionRef,
            u32,
        )],
    ) {
        if committed.is_empty() {
            return;
        }
        let receipts = self.analyser_receipts(entry.target).await;
        let principal = &entry.facts.principal;
        let party = self.read_kill_loot_party(permit, principal).await;
        let runtime = self.runtime.lock().await;
        let Some(index) = crate::gameplay_transport::item_ref_admission::pinned_index(
            &runtime,
            self.active_generation,
        ) else {
            return;
        };
        self.states.analyser.publish_kill_loot(
            &runtime,
            &receipts,
            index,
            (principal, &entry.creature),
            party
                .as_ref()
                .filter(|(observed, party)| party.party_id.is_some() && observed.matches(&runtime))
                .map(|(_, party)| {
                    (
                        &*self.states.server_messages,
                        party,
                        self.active_generation.and_then(|g| g.native_gameplay()),
                    )
                }),
            committed,
        );
    }

    async fn read_kill_loot_party(
        &self,
        permit: &SpellLanePermit,
        principal: &CapturedRewardPrincipal,
    ) -> Option<(Arc<CurrentVisibleActorObservation>, PartySnapshot)> {
        let (binding, observed) = {
            let runtime = self.runtime.lock().await;
            let observed = observe_current_visible_actor_for_source_read(
                &runtime,
                principal.actor,
                principal.session,
            )?;
            (runtime.binding(), Arc::new(observed))
        };
        // Resolve current World membership, since another member can change the roster.
        let mut context = (self, permit, [Arc::clone(&observed)]);
        let mut parties = (match self.root.checkout_semantic_pass().checkout_outcome() {
            crate::durability::CheckoutOutcome::Acquired(pass) => Some(pass),
            crate::durability::CheckoutOutcome::Busy(busy) => {
                crate::gameplay_transport::flag_busy(busy);
                None
            }
            crate::durability::CheckoutOutcome::Failed(error) => {
                crate::gameplay_transport::report_checkout_failure(&error);
                None
            }
        })?
        .run_with_context(&mut context, move |holder, deadline, context| {
            Box::pin(async move {
                let (owner, permit, observations) = context;
                let mut tx = item_tx::begin_spell_owner_transaction(holder, deadline).await?;
                let scope = item_tx::assert_spell_item_scope_in_transaction(
                    &mut tx,
                    permit,
                    owner.root,
                    owner.character,
                    owner.holder,
                    binding.runtime_scope(),
                    binding.scope_generation().get(),
                )
                .await
                .map_err(|_| DurabilityError::Unavailable)?;
                let parties = read_world_party_views_for_observations_in_transaction(
                    &mut tx,
                    owner.root,
                    &scope,
                    observations,
                )
                .await
                .map_err(|_| DurabilityError::Unavailable)?;
                tx.rollback().await?;
                Ok(parties)
            })
        })
        .await
        .ok()?;
        Some((observed, parties.pop()?))
    }
}

impl AnalyserStreams {
    pub(in crate::gameplay_transport) fn publish_kill_loot(
        &self,
        runtime: &ChannelRuntimeV1,
        receipts: &Mutex<DeathReceipts>,
        index: &crate::content::item_ref::ItemDefinitionIndex,
        kill: (&CapturedRewardPrincipal, &str),
        party: Option<(
            &ServerMessageHub,
            &PartySnapshot,
            Option<&NativeGameplayState>,
        )>,
        committed: &[(
            crate::durability::item_mint::CommittedItemMint,
            crate::combat::LootDefinitionRef,
            u32,
        )],
    ) {
        let (principal, creature) = kill;
        if !runtime
            .bound_attacker_lease(principal.actor, principal.session)
            .is_ok_and(|lease| {
                lease.character_id() == principal.character
                    && lease.generation() == principal.lease_generation
            })
        {
            return;
        }
        let Ok(mut receipts) = receipts.lock() else {
            return;
        };
        let mut items = Vec::new();
        let mut descriptions = Vec::new();
        let mut gold = 0u64;
        for (mint, definition, quantity) in committed {
            if receipts.loot.contains(&mint.item_instance_id) {
                continue;
            }
            let Some(item_type) = index.definition_ref(
                &definition.family,
                &definition.production_key,
                &definition.revision_ref,
            ) else {
                continue;
            };
            let Some(count) = u16::try_from(*quantity).ok().and_then(NonZeroU16::new) else {
                continue;
            };
            if let Some(coin) =
                crate::domain::currency::Coin::from_production_key(&definition.production_key)
            {
                gold = gold.saturating_add(coin.worth() * u64::from(*quantity));
            }
            if let Some((_, _, native)) = party {
                let name = native
                    .and_then(|native| {
                        native.item_policy(&definition.production_key, &definition.revision_ref)
                    })
                    .and_then(|policy| match &policy.record().semantics.presentation {
                        Known(presentation) => match &presentation.name {
                            Known(name) => Some(name.as_str()),
                            _ => None,
                        },
                        _ => None,
                    })
                    .unwrap_or(&definition.production_key);
                descriptions.push(format!("{quantity} {name}"));
            }
            items.push(AnalyserItemCount { item_type, count });
            receipts.loot.insert(mint.item_instance_id);
        }
        if items.is_empty() {
            return;
        }
        if let Some((hub, party, _)) = party {
            let policy = runtime.companion_policy(creature).ok();
            let name = policy
                .as_ref()
                .map_or(creature, |policy| policy.display_name.as_str());
            let mut text = format!("Loot of {name}: {}.", descriptions.join(", "));
            if text.len() > MAX_SERVER_MOTD_BYTES {
                text.truncate(text.floor_char_boundary(MAX_SERVER_MOTD_BYTES - 3));
                text.push_str("...");
            }
            let message = ServerMessage::StatusText(text);
            for session in party_loot_recipients(runtime, principal, party) {
                hub.send_current(session, message.clone());
            }
        }
        for (ordinal, chunk) in items
            .chunks(oteryn_protocol_oteryn::analyser::MAX_ANALYSER_LOOT_ITEMS)
            .enumerate()
        {
            let fact = AnalyserFact::KillLoot {
                race: race(creature),
                corpse_items: chunk.to_vec(),
                gold: if ordinal == 0 { gold } else { 0 },
            };
            self.push(principal.actor, principal.session, fact);
        }
    }
}

fn party_loot_recipients(
    runtime: &ChannelRuntimeV1,
    principal: &CapturedRewardPrincipal,
    party: &PartySnapshot,
) -> Vec<GameSessionId> {
    if party.party_id.is_none()
        || party.character != *principal.character.as_bytes()
        || !party.is_well_formed()
    {
        return Vec::new();
    };
    runtime
        .positioned_actor_census()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(actor, _, session)| {
            let session = session?;
            let lease = runtime.bound_attacker_lease(actor, session).ok()?;
            party
                .members
                .iter()
                .any(|member| &member.character == lease.character_id().as_bytes())
                .then_some(session)
        })
        .collect()
}

impl crate::gameplay_transport::actor_spell::ChannelSpellStates {
    pub(in crate::gameplay_transport) fn analyser_spell_charms(
        &self,
        runtime: &ChannelRuntimeV1,
        batch: &crate::spell::combat_batch::OwnerCombatBatch,
        receipt: &crate::spell::combat_batch::CombatBatchReceipt,
        damage: &[crate::spell::delayed_execution::SpellCharmDamage],
    ) {
        for child in damage {
            if let Some(result) = receipt
                .effects
                .iter()
                .find(|effect| {
                    effect.target == child.target && effect.sub_ordinal == child.sub_ordinal
                })
                .and_then(|effect| effect.health)
            {
                self.analyser.charm_impact(
                    runtime,
                    batch.caster,
                    batch.command.game_session_id(),
                    super::CharmImpact {
                        target: child.target,
                        result,
                        element: child.element,
                        key: &child.key,
                    },
                );
            }
        }
    }

    pub(in crate::gameplay_transport) fn analyser_batch(
        &self,
        runtime: &ChannelRuntimeV1,
        batch: &crate::spell::combat_batch::OwnerCombatBatch,
        receipt: &crate::spell::combat_batch::CombatBatchReceipt,
        element: DamageElement,
        splits: &[crate::gameplay_transport::actor_spell::DamageSplit],
    ) {
        use crate::spell::combat_batch::OwnerCombatChange as C;
        for effect in &batch.effects {
            let Some(health) = receipt
                .effects
                .iter()
                .find(|r| r.target == effect.target && r.sub_ordinal == effect.sub_ordinal)
                .and_then(|r| r.health)
            else {
                continue;
            };
            if !health.applied {
                continue;
            }
            let value = match effect.change {
                C::Heal { .. } => {
                    self.analyser.impact_amount(
                        batch.caster,
                        batch.command.game_session_id(),
                        u64::try_from(health.health_after.saturating_sub(health.health_before))
                            .unwrap_or(0),
                        None,
                    );
                    continue;
                }
                C::Damage { .. } => {
                    u64::try_from(health.health_before.saturating_sub(health.health_after))
                        .unwrap_or(0)
                }
                C::DamageWithHealing { healing, .. } => {
                    let maximum = runtime
                        .companion_snapshot_including_dead(effect.target)
                        .ok()
                        .map_or(health.health_before, |view| view.maximum_health);
                    let healing = healing
                        .min(maximum.saturating_sub(health.health_before))
                        .max(0);
                    u64::try_from(
                        health
                            .health_before
                            .saturating_add(healing)
                            .saturating_sub(health.health_after),
                    )
                    .unwrap_or(0)
                }
                _ => continue,
            };
            let parts = if let Some((_, primary, first, second)) = splits
                .iter()
                .copied()
                .find(|split| split.0 == effect.sub_ordinal)
            {
                let healing = match effect.change {
                    C::DamageWithHealing { healing, .. } => healing,
                    _ => 0,
                };
                let primary =
                    super::super::item_spell_augments::leech_projection::owner_damage_amount(
                        runtime,
                        effect.target,
                        primary,
                        health.health_before,
                        healing,
                    )
                    .unwrap_or(primary);
                let primary = u64::try_from(primary).unwrap_or(0).min(value);
                [(primary, first), (value - primary, second)]
            } else {
                [(value, element), (0, element)]
            };
            for (value, element) in parts {
                self.analyser.impact_amount(
                    batch.caster,
                    batch.command.game_session_id(),
                    value,
                    Some(element),
                );
                if let Some((_, session, _)) = self.actors.iter().find(|(actor, session, _)| {
                    *actor == effect.target
                        && runtime.bound_attacker_lease(*actor, *session).is_ok()
                }) {
                    self.analyser.input_amount(
                        effect.target,
                        *session,
                        value,
                        element,
                        super::HitSource {
                            source: oteryn_protocol_oteryn::analyser::AnalyserDamageSource::Player,
                            attacker: Some(batch.caster),
                        },
                    );
                }
            }
        }
    }
}
