//! Core part of `gameplay_transport::analyser::production`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use crate::combat::CapturedRewardPrincipal;
use crate::content::native_gameplay::NativeGameplayState;
use crate::gameplay_transport::AdmissionOwners;
use crate::gameplay_transport::kill_reward::loot_notice;
use crate::gameplay_transport::raid_notices::ServerMessageHub;
use oteryn_gameplay_entities::PartySnapshot;

impl AnalyserStreams {
    pub fn loot_generation(&self, principal: &CapturedRewardPrincipal) -> Option<u64> {
        let streams = self.streams.lock().ok()?;
        let stream = streams.get(&principal.session)?;
        (stream.actor == principal.actor).then_some(stream.generation)
    }

    pub fn publish_kill_loot(
        &self,
        runtime: &ChannelRuntimeV1,
        receipts: &Mutex<DeathReceipts>,
        index: &crate::content::item_ref::ItemDefinitionIndex,
        kill: (&CapturedRewardPrincipal, &str),
        notice: Option<(
            &ServerMessageHub,
            Option<&PartySnapshot>,
            Option<&NativeGameplayState>,
            &str,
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
        let fresh = committed
            .iter()
            .filter(|(mint, _, _)| !receipts.loot.contains(&mint.item_instance_id))
            .collect::<Vec<_>>();
        if let Some((hub, party, native, words)) = notice
            && !receipts.loot_reported
        {
            receipts.loot_reported = true;
            let policy = runtime.companion_policy(creature).ok();
            let name = native
                .and_then(|native| loot_notice::creature_name(native, creature))
                .or_else(|| policy.as_ref().map(|policy| policy.display_name.as_str()))
                .unwrap_or(creature);
            let lines = loot_notice::format_report(
                name,
                fresh.iter().map(|(_, definition, quantity)| {
                    loot_notice::item_description(native, definition, *quantity)
                }),
                words,
            );
            // The owner always sees its own corpse report; a party shares it.
            let mut recipients = party
                .map(|party| party_loot_recipients(runtime, principal, party))
                .unwrap_or_default();
            if recipients.is_empty() {
                recipients.push(principal.session);
            }
            for session in recipients {
                hub.send_loot_report(session, &lines);
            }
        }
        let mut items = Vec::new();
        let mut gold = 0u64;
        for (mint, definition, quantity) in fresh {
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
            let item = AnalyserItemCount { item_type, count };
            let label = loot_notice::item_description(
                notice.and_then(|(_, _, native, _)| native),
                definition,
                *quantity,
            );
            receipts.pending_party_loot.push((item, label));
            items.push(item);
            receipts.loot.insert(mint.item_instance_id);
        }
        if items.is_empty() {
            return;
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
        .positioned_player_census()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(actor, _, session)| {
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

impl AdmissionOwners<'_, '_, '_> {
    pub async fn analyser_receipts(&self, target: ExactActorRef) -> Arc<Mutex<DeathReceipts>> {
        let kills = self.states.attack.lock().await.kills().clone();
        let runtime = self.runtime.lock().await;
        kills.analyser_receipts(&runtime, target)
    }
}
