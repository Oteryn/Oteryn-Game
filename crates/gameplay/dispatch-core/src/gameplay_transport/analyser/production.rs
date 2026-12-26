//! Core part of `gameplay_transport::analyser::production`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::*;
use crate::combat::CapturedRewardPrincipal;
use crate::content::native_gameplay::NativeGameplayState;
use crate::durability::admission_journal::party_target_binding::observe_current_visible_actor_for_source_read;
use crate::gameplay_transport::AdmissionOwners;
use crate::gameplay_transport::connection::AdmittedSession;
use crate::gameplay_transport::kill_reward::loot_notice;
use crate::gameplay_transport::party_kill_settlement::SharedLootRecipients;
use crate::gameplay_transport::raid_notices::ServerMessageHub;
use oteryn_gameplay_entities::PartySnapshot;
use oteryn_protocol_oteryn::analyser::MAX_ANALYSER_LOOT_ITEMS;
use oteryn_protocol_oteryn::zones_nologout::MAX_PARTY_LOOT_TEXT_BYTES;
use oteryn_protocol_oteryn::zones_nologout::MAX_SERVER_MOTD_BYTES;
use oteryn_protocol_oteryn::zones_nologout::PartyLootNotice;
use oteryn_protocol_oteryn::zones_nologout::PartyLootTracker;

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

impl AdmissionOwners<'_, '_, '_> {
    pub async fn analyser_snapshot(&self, admitted: AdmittedSession) -> Option<bool> {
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

    pub async fn analyser_next(&self, admitted: AdmittedSession) -> Option<Vec<u8>> {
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

    pub async fn analyser_loot(
        &self,
        entry: &crate::gameplay_transport::kill_reward::PendingKillSettlement,
        party_xp_pending: bool,
        corpse_looted: bool,
        committed: &[(
            crate::durability::item_mint::CommittedItemMint,
            crate::combat::LootDefinitionRef,
            u32,
        )],
    ) -> Vec<(AnalyserItemCount, String)> {
        let principal = &entry.facts.principal;
        let generation = self.states.analyser.loot_generation(principal);
        let messages = &self.states.server_messages;
        let notice_generation = messages.loot_generation(principal.session);
        let kills = self.states.attack.lock().await.kills().clone();
        let runtime = self.runtime.lock().await;
        if !owns_kill_loot(&runtime, principal)
            || !runtime.retains_corpse_projection(entry.target)
            || self.states.analyser.loot_generation(principal) != generation
            || messages.loot_generation(principal.session) != notice_generation
        {
            return Vec::new();
        }
        let Some(index) = crate::gameplay_transport::item_ref_admission::pinned_index(
            &runtime,
            self.active_generation,
        ) else {
            return Vec::new();
        };
        let receipts = kills.analyser_receipts(&runtime, entry.target);
        let native = self
            .active_generation
            .filter(|pin| {
                pin.identity().server_artifact_digest()
                    == runtime.content_pin().server_artifact_digest()
            })
            .and_then(|pin| pin.native_gameplay());
        self.states.analyser.publish_kill_loot(
            &runtime,
            &receipts,
            index,
            (principal, &entry.creature),
            (corpse_looted || !committed.is_empty()).then_some((
                messages,
                None,
                native,
                entry.loot_words.text(),
            )),
            committed,
        );
        let Ok(mut receipts) = receipts.lock() else {
            return Vec::new();
        };
        if party_xp_pending {
            Vec::new()
        } else {
            std::mem::take(&mut receipts.pending_party_loot)
        }
    }
}

pub fn owns_kill_loot(runtime: &ChannelRuntimeV1, principal: &CapturedRewardPrincipal) -> bool {
    runtime
        .bound_attacker_lease(principal.actor, principal.session)
        .is_ok_and(|lease| {
            lease.character_id() == principal.character
                && lease.generation() == principal.lease_generation
        })
}

impl AdmissionOwners<'_, '_, '_> {
    pub async fn party_loot_notice(
        &self,
        entry: &crate::gameplay_transport::kill_reward::PendingKillSettlement,
        items: &[(AnalyserItemCount, String)],
        source_generation: Option<u64>,
        shared_loot: Option<&SharedLootRecipients>,
    ) {
        if items.is_empty() {
            return;
        }
        let principal = &entry.facts.principal;
        let (world, observed, generations) = {
            let runtime = self.runtime.lock().await;
            let Some(observed) = observe_current_visible_actor_for_source_read(
                &runtime,
                principal.actor,
                principal.session,
            ) else {
                return;
            };
            let Some(generations) = self.states.server_messages.loot_generations() else {
                return;
            };
            if generations.get(&principal.session).copied() != source_generation {
                return;
            }
            (runtime.binding().world_id(), observed, generations)
        };
        let read_roster = || self.root.read_party_loot_roster(world, principal.character);
        let mut party = read_roster().await;
        if matches!(
            party,
            Err(
                crate::durability::spell_item_transaction::SpellItemError::Durability(
                    crate::durability::DurabilityError::HolderBusy(_)
                        | crate::durability::DurabilityError::Unavailable
                )
            )
        ) {
            let now = tokio::time::Instant::now();
            self.root
                .wait_holder_retry(now, now + std::time::Duration::from_millis(25))
                .await;
            party = read_roster().await;
        }
        let Ok(party) = party else {
            return;
        };
        let runtime = self.runtime.lock().await;
        if !observed.matches(&runtime)
            || !owns_kill_loot(&runtime, principal)
            || !runtime.retains_corpse_projection(entry.target)
        {
            return;
        }
        // A newer projection can have landed while the advisory SQL read was in flight.
        let party = runtime
            .cached_world_party(principal.actor, principal.session)
            .ok()
            .flatten()
            .filter(|current| {
                if current.party_id == party.party_id {
                    party_snapshot_order(current) > party_snapshot_order(&party)
                } else {
                    current.observed_database_micros > party.observed_database_micros
                }
            })
            .unwrap_or(&party);
        let creature = runtime.companion_snapshot_including_dead(entry.target).ok();
        let name = creature.as_ref().map_or(entry.creature.as_str(), |view| {
            view.state.policy.display_name.as_str()
        });
        publish_party_loot(
            &self.states.server_messages,
            &runtime,
            principal,
            (party, &generations),
            (name, &entry.creature, entry.loot_words.text()),
            items,
            shared_loot,
        );
    }
}

pub(in crate::gameplay_transport) fn publish_party_loot(
    messages: &ServerMessageHub,
    runtime: &ChannelRuntimeV1,
    principal: &CapturedRewardPrincipal,
    roster: (&PartySnapshot, &HashMap<GameSessionId, u64>),
    creature: (&str, &str, &str),
    items: &[(AnalyserItemCount, String)],
    shared_loot: Option<&SharedLootRecipients>,
) {
    let (party, generations) = roster;
    if items.is_empty()
        || party.party_id.is_none()
        || party.character != *principal.character.as_bytes()
        || party.world != *runtime.binding().world_id().as_bytes()
        || !party.is_well_formed()
    {
        return;
    }
    let (name, creature, words) = creature;
    let Ok(census) = runtime.positioned_player_census() else {
        return;
    };
    // A peer can have published the party's new mode or roster while this read was in flight.
    let party = census
        .iter()
        .filter_map(|&(actor, _, session)| {
            let lease = runtime.bound_attacker_lease(actor, session).ok()?;
            let current = runtime.cached_world_party(actor, session).ok().flatten()?;
            (current.world == party.world
                && current.party_id == party.party_id
                && &current.character == lease.character_id().as_bytes()
                && party_snapshot_order(current) > party_snapshot_order(party)
                && current.is_well_formed())
            .then_some(current)
        })
        .max_by_key(|current| party_snapshot_order(current))
        .unwrap_or(party);
    if !party
        .members
        .iter()
        .any(|member| &member.character == principal.character.as_bytes())
    {
        return;
    }
    let shared_loot = shared_loot
        .filter(|shared| party.shared_xp_enabled && party.party_id == Some(shared.party_id));
    let peers: Vec<_> = census
        .into_iter()
        .filter_map(|(actor, _, session)| {
            if session == principal.session {
                return None;
            }
            let generation = *generations.get(&session)?;
            let lease = runtime.bound_attacker_lease(actor, session).ok()?;
            if runtime
                .cached_world_party(actor, session)
                .ok()
                .flatten()
                .is_some_and(|current| {
                    current.observed_database_micros > party.observed_database_micros
                        && current.party_id != party.party_id
                })
            {
                return None;
            }
            party
                .members
                .iter()
                .any(|member| &member.character == lease.character_id().as_bytes())
                .then(|| {
                    let shares_loot = shared_loot
                        .is_some_and(|shared| shared.members.contains(&(actor, session)));
                    (session, generation, shares_loot)
                })
        })
        .collect();
    if peers.is_empty() {
        return;
    }
    // The capability-92 route emits one status line for the entire kill.
    let policy = runtime.companion_policy(creature).ok();
    let legacy_name = policy
        .as_ref()
        .map_or(creature, |policy| policy.display_name.as_str());
    let legacy_descriptions: Vec<_> = items.iter().map(|(_, label)| label.to_owned()).collect();
    let mut legacy = format!(
        "Loot of {legacy_name}: {}{}",
        legacy_descriptions.join(", "),
        loot_notice::closing(words),
    );
    if legacy.len() > MAX_SERVER_MOTD_BYTES {
        legacy.truncate(legacy.floor_char_boundary(MAX_SERVER_MOTD_BYTES - 3));
        legacy.push_str("...");
    }

    let mut notices = Vec::new();
    let mut chunks = items.chunks(MAX_ANALYSER_LOOT_ITEMS).peekable();
    while let Some(chunk) = chunks.next() {
        let mut text = format!("Loot of {name}: ");
        for (ordinal, (_, label)) in chunk.iter().enumerate() {
            if ordinal != 0 {
                text.push_str(", ");
            }
            text.push_str(label);
        }
        if chunks.peek().is_none() && !words.is_empty() {
            text.push_str(&format!(" ({words})"));
        }
        if text.len() > MAX_PARTY_LOOT_TEXT_BYTES {
            text.truncate(text.floor_char_boundary(MAX_PARTY_LOOT_TEXT_BYTES - 3));
            text.push_str("...");
        }
        notices.push(PartyLootNotice {
            dropped_tracker_fragments: 0,
            text,
            tracker: shared_loot.map(|_| PartyLootTracker {
                race: race(creature),
                items: chunk.iter().map(|(item, _)| *item).collect(),
            }),
        });
    }
    let source = (
        principal.session,
        generations.get(&principal.session).copied(),
    );
    messages.send_party_loot(source, &peers, &legacy, &notices);
}

fn party_snapshot_order(party: &PartySnapshot) -> (Option<u64>, i64) {
    (party.revision, party.observed_database_micros)
}
