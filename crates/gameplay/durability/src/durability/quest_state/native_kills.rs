//! Native death context is frozen at capture, then independently fenced in SQL.
use super::*;
use crate::durability::activity_handoff::boss_room::ROOM_RULES;
use crate::durability::character_equipment::{EquipmentSnapshot, EquippedItem};
use crate::durability::raid_runner::RaidCreatureIdentity;
use oteryn_gameplay_quests::quest::{
    authored_bindings::kills::{DeathArea, KillOutfitReward},
    native_kills::counter_for,
};
mod outfit;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QualifiedDeath {
    party: Arc<crate::foundation::PartySnapshot>,
    occurrence: crate::foundation::CreatureDeathOccurrenceKey,
    position: [i32; 3],
    equipment: Option<(u64, Vec<EquippedItem>)>,
    outfit: Option<oteryn_gameplay_quests::quest::reward_callbacks::OutfitReward>,
}

impl QualifiedDeath {
    pub fn capture(
        party: Arc<crate::foundation::PartySnapshot>,
        occurrence: crate::foundation::CreatureDeathOccurrenceKey,
        position: [i32; 3],
        reward: Option<&KillOutfitReward>,
        equipment: Option<&EquipmentSnapshot>,
    ) -> Option<Self> {
        let mut captured = None;
        if let Some(reward) = reward
            && !reward.consume_equipped.is_empty()
        {
            let equipment = equipment?;
            let items = reward
                .consume_equipped
                .iter()
                .map(|input| {
                    equipment
                        .items
                        .iter()
                        .find(|item| {
                            item.slot == input.slot
                                && item.definition.family == "Item"
                                && item.definition.production_key == input.item
                                && item.quantity == 1
                        })
                        .cloned()
                })
                .collect::<Option<Vec<_>>>()?;
            captured = Some((equipment.revision, items));
        }
        Some(Self {
            party,
            occurrence,
            position,
            equipment: captured,
            outfit: None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NativeDeathSource {
    Party(Arc<crate::foundation::PartySnapshot>),
    OrganismsPeer {
        party: Arc<crate::foundation::PartySnapshot>,
        /// Only needed when the killer was not running the mission at death.
        uncredited_killer_value: Option<i64>,
    },
    QualifiedParty(QualifiedDeath),
    /// The carrier supplies this unforgeable key only after a committed lethal.
    InstanceBoss {
        party: Arc<crate::foundation::PartySnapshot>,
        death: crate::foundation::CreatureDeathOccurrenceKey,
        died_at_unix_ms: u64,
    },
    PositionedParty {
        source: Arc<crate::foundation::PartySnapshot>,
        position: (u16, u16, i8),
        hunt_at: Option<i64>,
        reset_spawn: Option<(u64, (i32, i32, i16))>,
        spawn_cohort: Option<&'static str>,
    },
    RaidParty {
        party: Arc<crate::foundation::PartySnapshot>,
        firing: [u8; 16],
        creature: RaidCreatureIdentity,
    },
    Encounter(super::encounter_deaths::EncounterDeathContext),
    Source(super::source_deaths::SourceDeathContext),
    PrepareReward(
        Arc<oteryn_gameplay_entities::carrier::native_source_death::SourceCreatureDeathSeal>,
    ),
    EncounterRoom {
        source: super::source_deaths::SourceDeathContext,
        callback: String,
        death: crate::foundation::CreatureDeathOccurrenceKey,
    },
    HeraldInstance {
        source: super::source_deaths::SourceDeathContext,
        death: crate::foundation::CreatureDeathOccurrenceKey,
        died_at_unix_ms: u64,
    },
    ArbazilothHard {
        source: super::source_deaths::SourceDeathContext,
        death: crate::foundation::CreatureDeathOccurrenceKey,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeQuestDeath {
    pub transition: String,
    pub creature: String,
    pub observed_revision: u64,
    /// Only authored bindings carry this extra immutable definition witness.
    pub definition_hash: Option<[u8; 32]>,
    pub source: NativeDeathSource,
}

impl NativeQuestDeath {
    /// Qualify the captured reward against the same active cosmetics generation
    /// as ordinary quest outfit grants. The writer re-resolves the authored rule.
    pub fn qualify_outfit(
        &mut self,
        catalogue: &QuestStateCatalogue,
        native: Option<&crate::content::native_gameplay::NativeGameplayState>,
    ) -> bool {
        let Some(reward) = counter_for(catalogue, &self.transition).and_then(|c| c.outfit_reward)
        else {
            return true;
        };
        let NativeDeathSource::QualifiedParty(source) = &mut self.source else {
            return false;
        };
        let Some(native) = native else {
            return false;
        };
        if !super::super::character_appearance::quest_grants::outfit_targets_compatible(
            native,
            &reward.outfit,
            false,
        ) {
            return false;
        }
        source.outfit = Some(reward.outfit.clone());
        true
    }

    pub(super) fn proves_authored_checkpoint(&self, catalogue: &QuestStateCatalogue) -> bool {
        matches!(self.source, NativeDeathSource::QualifiedParty(_))
            && counter_for(catalogue, &self.transition)
                .is_some_and(|counter| counter.prerequisite_checkpoint)
    }

    pub(super) async fn apply_outfit(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        fence: CurrentCharacterGameplayFence,
        request: &QuestTransitionRequest,
        catalogue: &QuestStateCatalogue,
    ) -> StoredResult<bool> {
        let Some(reward) = counter_for(catalogue, &self.transition).and_then(|c| c.outfit_reward)
        else {
            return Ok(true);
        };
        let NativeDeathSource::QualifiedParty(source) = &self.source else {
            return Ok(false);
        };
        outfit::apply(tx, fence, request, reward, source).await
    }

    pub(super) fn valid(
        &self,
        request: &QuestTransitionRequest,
        catalogue: &QuestStateCatalogue,
    ) -> bool {
        self.transition == request.transition_key
            && self.observed_revision > 0
            && matches!(request.cause, QuestCause::CreatureDeath(_))
            && oteryn_gameplay_quests::quest::native_kills::credits_party_at_death(&self.transition)
                == matches!(
                    self.source,
                    NativeDeathSource::PositionedParty {
                        hunt_at: Some(_),
                        ..
                    }
                )
            && catalogue
                .transition(&self.transition)
                .is_some_and(|transition| {
                    transition
                        .world_change
                        .as_deref()
                        .is_some_and(|key| key.starts_with("raid:"))
                        == matches!(self.source, NativeDeathSource::RaidParty { .. })
                }) && match &self.source {
            NativeDeathSource::OrganismsPeer {
                uncredited_killer_value,
                ..
            } => {
                oteryn_gameplay_quests::quest::native_kills::organisms_task(&self.transition)
                    && uncredited_killer_value.is_none_or(|value| (1..=50).contains(&value))
                    && self.definition_hash.is_none()
                    && oteryn_gameplay_quests::quest::native_kills::counter_for(
                        catalogue,
                        &self.transition,
                    )
                    .is_some_and(|counter| counter.creature == self.creature)
            }
            NativeDeathSource::QualifiedParty(source) => counter_for(catalogue, &self.transition)
                .is_some_and(|counter| {
                    counter.creature == self.creature
                        && counter.encounter_source.is_none()
                        && self.definition_hash.is_some()
                        && self.definition_hash == catalogue.definition_hash(counter.quest)
                        && counter
                            .death_area
                            .is_none_or(|area: DeathArea| area.contains(source.position))
                        && counter.outfit_reward.map(|reward| &reward.outfit)
                            == source.outfit.as_ref()
                }),
            NativeDeathSource::InstanceBoss { .. }
            | NativeDeathSource::Party(_)
            | NativeDeathSource::PositionedParty { .. } => {
                use oteryn_gameplay_quests::quest::world_change_journals;
                let (position, spawn_cohort) = match &self.source {
                    NativeDeathSource::PositionedParty {
                        position,
                        spawn_cohort,
                        ..
                    } => (Some(*position), *spawn_cohort),
                    _ => (None, None),
                };
                world_change_journals::required_spawn_cohort(&self.transition) == spawn_cohort
                    && spawn_cohort.is_none_or(|key| {
                        position.is_some_and(|(x, y, floor)| {
                            crate::durability::world_event::changes::counters::bindings().is_ok_and(
                                |bindings| {
                                    bindings
                                        .cohort_credit(
                                            key,
                                            &self.creature,
                                            (i32::from(x), i32::from(y), -i16::from(floor)),
                                        )
                                        .is_some()
                                },
                            )
                        })
                    })
                    && world_change_journals::admits_position(&self.transition, position)
                    && oteryn_gameplay_quests::quest::native_kills::counter_for(
                        catalogue,
                        &self.transition,
                    )
                    .is_some_and(|counter| {
                        let spike = oteryn_gameplay_quests::quest::kill_objectives::party_hunt(
                            counter.transition,
                        );
                        counter.outfit_reward.is_none()
                            && !counter.prerequisite_checkpoint
                            && counter.creature == self.creature
                            && oteryn_gameplay_quests::quest::native_kills::death_position_matches(
                                counter.transition,
                                counter.death_area,
                                position.map(|(x, y, floor)| {
                                    [i32::from(x), i32::from(y), -i32::from(floor)]
                                }),
                            )
                            && spike.is_none_or(|rule| {
                                position.is_some_and(|(x, y, floor)| {
                                    rule.contains(i32::from(x), i32::from(y), -i16::from(floor))
                                })
                            })
                            && counter.encounter_source.is_none()
                            && if oteryn_gameplay_quests::quest::native_kills::counter(
                                &self.transition,
                            )
                            .is_some()
                            {
                                self.definition_hash.is_none()
                            } else {
                                self.definition_hash.is_some_and(|hash| {
                                    catalogue.definition_hash(counter.quest) == Some(hash)
                                })
                            }
                    })
            }
            NativeDeathSource::RaidParty { .. } => {
                self.definition_hash.is_none()
                    && oteryn_gameplay_quests::quest::native_kills::counter_for(
                        catalogue,
                        &self.transition,
                    )
                    .is_some_and(|counter| {
                        counter.creature == self.creature && counter.encounter_source.is_none()
                    })
            }
            NativeDeathSource::Encounter(source) => {
                oteryn_gameplay_quests::quest::native_kills::counter_for(
                    catalogue,
                    &self.transition,
                )
                .is_some_and(|counter| {
                    counter.creature == self.creature
                        && counter.encounter_source == Some(source.source.as_str())
                        && self.definition_hash.is_some_and(|hash| {
                            catalogue.definition_hash(counter.quest) == Some(hash)
                        })
                })
            }
            NativeDeathSource::Source(_) => self.definition_hash.is_none()
                && oteryn_gameplay_quests::quest::source_deaths::rule(&self.transition)
                    .is_some_and(|rule| {
                        rule.matches_creature(&self.creature)
                            && rule.encounter_source.is_none()
                            && rule.creature
                                != oteryn_gameplay_quests::quest::source_deaths::ARBAZILOTH_ENRAGED
                    }),
            NativeDeathSource::EncounterRoom { callback, .. } => {
                self.definition_hash.is_none()
                    && oteryn_gameplay_quests::quest::source_deaths::rule(&self.transition)
                        .is_some_and(|rule| {
                            rule.matches_creature(&self.creature)
                                && rule.encounter_source.as_deref() == Some(callback.as_str())
                        })
            }
            NativeDeathSource::HeraldInstance { .. } => {
                self.definition_hash.is_none()
                    && self.creature == ROOM_RULES.herald_creature
                    && oteryn_gameplay_quests::quest::source_deaths::rule(&self.transition)
                        .is_some_and(|rule| rule.creature == self.creature && rule.top_damage_party)
            }
            NativeDeathSource::PrepareReward(_) => self.prepare_reward().is_some_and(|rule| {
                oteryn_gameplay_quests::quest::source_deaths::valid_prepare_death_transition(
                    catalogue,
                    rule.transition,
                    rule.received_track,
                )
            }),
            NativeDeathSource::ArbazilothHard { .. } => {
                self.definition_hash.is_none()
                    && self.creature
                        == oteryn_gameplay_quests::quest::source_deaths::ARBAZILOTH_ENRAGED
                    && oteryn_gameplay_quests::quest::source_deaths::arbaziloth_hard_transitions()
                        .any(|key| key == self.transition)
            }
        }
    }

    pub(super) fn prepare_reward(
        &self,
    ) -> Option<&'static oteryn_gameplay_content::content::prepare_death_reward::PrepareDeathReward>
    {
        let NativeDeathSource::PrepareReward(seal) = &self.source else {
            return None;
        };
        let rule = oteryn_gameplay_content::content::prepare_death_reward::prepare_death_reward(
            seal.definition_key(),
        )?;
        (self.definition_hash.is_none()
            && self.creature == rule.creature
            && self.transition == rule.transition
            && seal.events().first().is_some_and(|event| {
                event.name() == rule.event && event.source_sha256() == rule.source_sha256
            }))
        .then_some(rule)
    }

    pub(super) fn permits_scope(&self, fence: &CurrentCharacterGameplayFence) -> bool {
        match &self.source {
            NativeDeathSource::QualifiedParty(source) => {
                source.occurrence.runtime_scope() == fence.runtime_scope
                    && source.occurrence.scope_ownership_generation()
                        == fence.scope_ownership_generation
            }
            NativeDeathSource::InstanceBoss { death, .. } => {
                self.transition == ROOM_RULES.first_dragon_transition
                    && self.creature == ROOM_RULES.first_dragon
                    && matches!(fence.runtime_scope, RuntimeScopeRefV1::Instance { .. })
                    && death.runtime_scope() == fence.runtime_scope
                    && death.scope_ownership_generation() == fence.scope_ownership_generation
            }
            NativeDeathSource::HeraldInstance { death, .. } => {
                matches!(fence.runtime_scope, RuntimeScopeRefV1::Instance { .. })
                    && death.runtime_scope() == fence.runtime_scope
                    && death.scope_ownership_generation() == fence.scope_ownership_generation
            }
            NativeDeathSource::Source(source) if source.protected_victory.is_some() => {
                matches!(fence.runtime_scope, RuntimeScopeRefV1::Instance { .. })
                    && source.scope == fence.runtime_scope
                    && source.scope_generation == fence.scope_ownership_generation.get()
                    && oteryn_gameplay_quests::quest::source_deaths::rule(&self.transition)
                        .is_some_and(|rule| rule.protected_victory.is_some())
            }
            NativeDeathSource::PrepareReward(seal) => {
                let death = seal.death_key();
                death.runtime_scope() == fence.runtime_scope
                    && death.scope_ownership_generation() == fence.scope_ownership_generation
            }
            _ => matches!(fence.runtime_scope, RuntimeScopeRefV1::Channel { .. }),
        }
    }

    pub(super) fn party(&self) -> Option<&crate::foundation::PartySnapshot> {
        match &self.source {
            NativeDeathSource::QualifiedParty(source) => Some(&source.party),
            NativeDeathSource::OrganismsPeer { party: source, .. }
            | NativeDeathSource::PositionedParty { source, .. }
            | NativeDeathSource::Party(source)
            | NativeDeathSource::InstanceBoss { party: source, .. }
            | NativeDeathSource::RaidParty { party: source, .. } => Some(source.as_ref()),
            NativeDeathSource::Source(_)
            | NativeDeathSource::HeraldInstance { .. }
            | NativeDeathSource::PrepareReward(_)
            | NativeDeathSource::EncounterRoom { .. }
            | NativeDeathSource::Encounter(_)
            | NativeDeathSource::ArbazilothHard { .. } => None,
        }
    }

    pub(super) fn bind(&self, binding: &mut [u8; 33]) -> Result<()> {
        match &self.source {
            NativeDeathSource::Party(source) => super::grizzly::bind_party(binding, source)?,
            NativeDeathSource::OrganismsPeer {
                party,
                uncredited_killer_value,
            } => {
                super::grizzly::bind_party(binding, party)?;
                let digest = Sha256::new()
                    .chain_update(*binding)
                    .chain_update(b"organisms-peer-v1")
                    .chain_update(uncredited_killer_value.unwrap_or(0).to_be_bytes())
                    .finalize();
                binding[1..].copy_from_slice(&digest);
            }
            NativeDeathSource::RaidParty {
                party,
                firing,
                creature,
            } => {
                super::grizzly::bind_party(binding, party)?;
                let digest = Sha256::new()
                    .chain_update(*binding)
                    .chain_update(b"native-raid-death-v1")
                    .chain_update(firing)
                    .chain_update(creature.wave.to_be_bytes())
                    .chain_update(creature.entry.to_be_bytes())
                    .chain_update(creature.index.to_be_bytes())
                    .finalize();
                binding[1..].copy_from_slice(&digest);
            }
            NativeDeathSource::QualifiedParty(source) => {
                super::grizzly::bind_party(binding, &source.party)?;
                let mut digest = Sha256::new()
                    .chain_update(*binding)
                    .chain_update(b"qualified-native-death-v1")
                    .chain_update(source.occurrence.native_bytes());
                for axis in source.position {
                    digest.update(axis.to_be_bytes());
                }
                if let Some((revision, items)) = &source.equipment {
                    digest.update(revision.to_be_bytes());
                    for item in items {
                        digest.update([item.slot]);
                        digest.update(item.item_instance_id);
                        digest.update(item.state_revision.to_be_bytes());
                    }
                }
                binding[1..].copy_from_slice(&digest.finalize());
            }
            NativeDeathSource::InstanceBoss {
                party,
                death,
                died_at_unix_ms,
            } => {
                super::grizzly::bind_party(binding, party)?;
                let digest = Sha256::new()
                    .chain_update(*binding)
                    .chain_update(b"native-instance-boss-v1")
                    .chain_update(death.native_bytes())
                    .chain_update(died_at_unix_ms.to_be_bytes())
                    .finalize();
                binding[1..].copy_from_slice(&digest);
            }
            NativeDeathSource::PositionedParty {
                source,
                position: (x, y, floor),
                hunt_at,
                reset_spawn,
                spawn_cohort,
            } => {
                super::grizzly::bind_party(binding, source)?;
                let mut digest = Sha256::new()
                    .chain_update(*binding)
                    .chain_update(b"native-death-origin-v1")
                    .chain_update(x.to_be_bytes())
                    .chain_update(y.to_be_bytes())
                    .chain_update(floor.to_be_bytes());
                if let Some(at) = hunt_at {
                    digest.update(at.to_be_bytes());
                }
                let digest = if let Some(cohort) = spawn_cohort {
                    digest.chain_update(cohort.as_bytes())
                } else {
                    digest
                };
                let digest = if let Some((epoch, (x, y, z))) = reset_spawn {
                    digest
                        .chain_update(b"reset-spawn-v1")
                        .chain_update(epoch.to_be_bytes())
                        .chain_update(x.to_be_bytes())
                        .chain_update(y.to_be_bytes())
                        .chain_update(z.to_be_bytes())
                } else {
                    digest
                }
                .finalize();
                binding[1..].copy_from_slice(&digest);
            }
            NativeDeathSource::Source(source) => source.bind(binding),
            NativeDeathSource::HeraldInstance {
                source,
                death,
                died_at_unix_ms,
            } => {
                source.bind(binding);
                let digest = Sha256::new()
                    .chain_update(*binding)
                    .chain_update(b"source-herald-instance-v1")
                    .chain_update(death.native_bytes())
                    .chain_update(died_at_unix_ms.to_be_bytes())
                    .finalize();
                binding[1..].copy_from_slice(&digest);
            }
            NativeDeathSource::PrepareReward(seal) => {
                let digest = Sha256::new()
                    .chain_update(*binding)
                    .chain_update(b"quest-prepare-death-reward-v1")
                    .chain_update(seal.death_key().native_bytes())
                    .chain_update(seal.content_digest())
                    .finalize();
                binding[1..].copy_from_slice(&digest);
            }
            NativeDeathSource::EncounterRoom {
                source,
                callback,
                death,
            } => {
                source.bind(binding);
                let digest = Sha256::new()
                    .chain_update(*binding)
                    .chain_update(b"quest-encounter-room-death-v1")
                    .chain_update(death.native_bytes())
                    .chain_update(callback.as_bytes())
                    .finalize();
                binding[1..].copy_from_slice(&digest);
            }
            NativeDeathSource::ArbazilothHard { source, death } => {
                source.bind(binding);
                let digest = Sha256::new()
                    .chain_update(*binding)
                    .chain_update(b"arbaziloth-hard-death-v1")
                    .chain_update(death.native_bytes())
                    .finalize();
                binding[1..].copy_from_slice(&digest);
            }

            NativeDeathSource::Encounter(source) => source.bind(binding),
        }
        let mut digest = Sha256::new()
            .chain_update(*binding)
            .chain_update(b"native-quest-death-v1")
            .chain_update(self.creature.as_bytes());
        // PrepareDeath eligibility is sealed at HP publication, with no
        // mission epoch read from a later Character revision.
        if !matches!(self.source, NativeDeathSource::PrepareReward(_)) {
            digest.update(self.observed_revision.to_be_bytes());
        }
        if let Some(hash) = self.definition_hash {
            digest.update(b"authored-definition-v1");
            digest.update(hash);
        }
        let digest = digest.finalize();
        binding[1..].copy_from_slice(&digest);
        Ok(())
    }

    pub(super) async fn admit(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        fence: CurrentCharacterGameplayFence,
        catalogue: &QuestStateCatalogue,
    ) -> StoredResult<bool> {
        if let Some(change) =
            oteryn_gameplay_quests::quest::world_change_journals::counter_reset_gate(
                &self.transition,
            )
        {
            let NativeDeathSource::PositionedParty {
                reset_spawn: Some((epoch, home)),
                ..
            } = &self.source
            else {
                return Ok(false);
            };
            let gates = oteryn_gameplay_world_change::bindings::layer_spawn_gates()
                .map_err(|_| DurabilityError::InvalidStoredState)?;
            let day = super::super::world_event::changes::load(
                tx,
                fence.runtime_scope.world_id(),
                *epoch,
            )
            .await?;
            if !day.is_some_and(|day| {
                oteryn_gameplay_world_change::owner::is_active(&day, change)
                    && gates.iter().any(|gate| {
                        gate.layer
                            .split_once('/')
                            .is_some_and(|(owner, _)| owner == change)
                            && day.layers().contains(&gate.layer.as_str())
                            && gate.owns(&self.creature, home)
                    })
            }) {
                return Ok(false);
            }
        }
        if let NativeDeathSource::ArbazilothHard { source, death } = &self.source {
            if !self.permits_scope(&fence)
                || death.runtime_scope() != fence.runtime_scope
                || death.scope_ownership_generation() != fence.scope_ownership_generation
            {
                return Ok(false);
            }
            return source.admit(tx, fence, self).await;
        }
        if let NativeDeathSource::PrepareReward(seal) = &self.source {
            return Ok(self.permits_scope(&fence)
                && self.prepare_reward().is_some_and(|rule| {
                    seal.prepare_players().iter().any(|player| {
                        player.lease.character_id().as_bytes() == fence.character_id.as_bytes()
                            && player.lease.generation() == fence.character_lease_generation
                            && player.session == fence.game_session_id
                            && rule.includes(player.source_position)
                    })
                }));
        }
        if let NativeDeathSource::EncounterRoom { source, death, .. } = &self.source {
            if !self.permits_scope(&fence)
                || death.runtime_scope() != fence.runtime_scope
                || death.scope_ownership_generation() != fence.scope_ownership_generation
            {
                return Ok(false);
            }
            return source.admit(tx, fence, self).await;
        }
        if let NativeDeathSource::Source(source) = &self.source {
            return source.admit(tx, fence, self).await;
        }
        let instance = match &self.source {
            NativeDeathSource::InstanceBoss {
                death,
                died_at_unix_ms,
                ..
            } => Some((death, *died_at_unix_ms, ROOM_RULES.first_dragon_boss, None)),
            NativeDeathSource::HeraldInstance {
                source,
                death,
                died_at_unix_ms,
            } => Some((
                death,
                *died_at_unix_ms,
                ROOM_RULES.herald_boss,
                Some(source),
            )),
            _ => None,
        };
        if let Some((death, millis, boss_key, source)) = instance {
            if !self.permits_scope(&fence) {
                return Ok(false);
            }
            let RuntimeScopeRefV1::Instance {
                world_id,
                instance_id,
            } = death.runtime_scope()
            else {
                return Ok(false);
            };
            let died = i64::try_from(millis).map_err(|_| DurabilityError::InvalidStoredState)?;
            // A bound scope, exact current participant session and on-time native death
            // prove this copied boss callback. Other source types stay Channel-scoped.
            let permitted: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_boss_room_activities a JOIN game_activity_handoff_groups g ON g.handoff_id=a.admission JOIN game_activity_handoff_participants p ON p.handoff_id=a.admission JOIN game_durability_reconnect_sessions s ON s.game_session_id=encode($4,'hex')::uuid WHERE a.world_id=encode($1,'hex')::uuid AND a.instance_id=encode($2,'hex')::uuid AND g.ownership_generation=$3::text::numeric AND g.state=2 AND a.state IN(1,2) AND a.boss_key=$8 AND a.boss_creature_key=$5 AND p.character_id=encode($6,'hex')::uuid AND s.character_id=p.character_id AND s.activity_handoff_id=a.admission AND s.session_state=2 AND a.opened_at <= $7 AND $7 <= a.deadline AND $7 <= floor(extract(epoch FROM clock_timestamp())*1000)::bigint AND NOT EXISTS(SELECT 1 FROM game_activity_runtime_returns r WHERE r.handoff_id=a.admission AND r.character_id=p.character_id))")
                .bind(world_id.as_bytes().as_slice()).bind(instance_id.as_slice())
                .bind(fence.scope_ownership_generation.get().to_string())
                .bind(fence.game_session_id.as_bytes().as_slice()).bind(&self.creature)
                .bind(fence.character_id.as_bytes().as_slice()).bind(died).bind(boss_key)
                .fetch_one(&mut **tx).await?;
            if !permitted {
                return Ok(false);
            }
            if let Some(source) = source {
                return source.admit(tx, fence, self).await;
            }
        }
        if let NativeDeathSource::Encounter(source) = &self.source
            && !source.matches(fence)
        {
            return Ok(false);
        }
        if let NativeDeathSource::OrganismsPeer { party, .. } = &self.source
            && (!party.shared_xp_enabled || party.character == *fence.character_id.as_bytes())
        {
            return Ok(false);
        }
        if let NativeDeathSource::RaidParty {
            firing, creature, ..
        } = &self.source
        {
            let RuntimeScopeRefV1::Channel {
                world_id,
                channel_id,
            } = fence.runtime_scope
            else {
                return Ok(false);
            };
            let key = catalogue
                .transition(&self.transition)
                .and_then(|transition| transition.world_change.as_deref())
                .ok_or(DurabilityError::InvalidStoredState)?;
            let placed: bool = sqlx::query_scalar(
                "SELECT EXISTS(
                    SELECT 1 FROM game_world_raid_firings f
                    JOIN game_world_reset_active a USING(world_id, reset_epoch)
                    JOIN game_world_raid_channel_runs r USING(firing_id)
                    JOIN game_world_raid_creatures c USING(firing_id, channel_id)
                    JOIN game_world_raid_creature_placements p
                      USING(firing_id, channel_id, wave, entry, creature_index)
                    WHERE f.firing_id=encode($1,'hex')::uuid AND f.world_id=encode($2,'hex')::uuid
                      AND r.channel_id=encode($3,'hex')::uuid AND r.owner_generation=$4::text::numeric
                      AND f.raid_key=$5 AND f.state=1 AND r.state=1 AND p.placed
                      AND c.wave=$6 AND c.entry=$7 AND c.creature_index=$8 AND c.creature_key=$9
                      AND f.deadline_ms > floor(extract(epoch FROM clock_timestamp())*1000)
                )",
            )
            .bind(firing.as_slice())
            .bind(world_id.as_bytes().as_slice())
            .bind(channel_id.as_bytes().as_slice())
            .bind(fence.scope_ownership_generation.get().to_string())
            .bind(key)
            .bind(i32::from(creature.wave))
            .bind(i32::from(creature.entry))
            .bind(i32::from(creature.index))
            .bind(&self.creature)
            .fetch_one(&mut **tx).await?;
            if !placed {
                return Ok(false);
            }
        }
        let character = fence.character_id;
        let counter =
            oteryn_gameplay_quests::quest::native_kills::counter_for(catalogue, &self.transition)
                .ok_or(DurabilityError::InvalidStoredState)?;
        if counter.track == ROOM_RULES.dragon_counter {
            // Each hoard collection advances this track, even after the achievement unlocks.
            let collected_since_death: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM game_character_quest_tracks
                 WHERE character_id=encode($1,'hex')::uuid AND track_key=$2
                 AND committed_character_revision > $3::text::numeric)",
            )
            .bind(character.as_bytes().as_slice())
            .bind(ROOM_RULES.dragon_achievement)
            .bind(self.observed_revision.to_string())
            .fetch_one(&mut **tx)
            .await?;
            if collected_since_death {
                return Ok(false);
            }
        }
        let initial_gate = catalogue
            .track(counter.gate)
            .ok_or(DurabilityError::InvalidStoredState)?
            .initial;
        // Character root and the track rows are already locked. A queued death
        // cannot enter a mission started or reset after its captured snapshot.
        let (minimum, maximum) =
            oteryn_gameplay_quests::quest::native_kills::counter(counter.transition)
                .map_or((counter.gate_value, counter.gate_value), |counter| {
                    counter.gate_bounds()
                });
        // Older Spike runs have only the main counter. Qualify its persisted
        // revision when there is no newer mission-start flag to fence the run.
        // A kill that materialized the flag continued the legacy run. For deaths
        // captured before that upgrade, apply the same legacy counter fence using
        // its write history. An NPC start always establishes a new run.
        if oteryn_gameplay_quests::quest::native_kills::spike_task(counter.transition).is_some() {
            return Ok(sqlx::query_scalar("SELECT COALESCE(
                (SELECT g.value = 1 AND (g.committed_character_revision <= $3::text::numeric OR EXISTS (
                    SELECT 1 FROM game_character_quest_receipts upgrade
                    WHERE upgrade.character_id=g.character_id
                      AND upgrade.committed_character_revision=g.committed_character_revision
                      AND upgrade.cause_kind='creature_death' AND upgrade.transition_key=$5
                      AND upgrade.values_before[array_position(upgrade.track_keys,$2)]=0
                      AND NOT EXISTS (SELECT 1 FROM game_character_quest_receipts intervening
                          WHERE intervening.character_id=g.character_id AND $4=ANY(intervening.track_keys)
                            AND intervening.committed_character_revision > $3::text::numeric
                            AND intervening.committed_character_revision < upgrade.committed_character_revision)))
                 FROM game_character_quest_tracks g WHERE g.character_id=encode($1,'hex')::uuid AND g.track_key=$2),
                (SELECT value BETWEEN 0 AND 6 AND committed_character_revision <= $3::text::numeric FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND track_key=$4), false)")
                .bind(character.as_bytes().as_slice()).bind(counter.gate)
                .bind(self.observed_revision.to_string()).bind(counter.track).bind(counter.transition).fetch_one(&mut **tx).await?);
        }
        Ok(sqlx::query_scalar("SELECT COALESCE((SELECT value BETWEEN $4::bigint AND $5::bigint AND committed_character_revision <= $3::text::numeric FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND track_key=$2), $6::bigint BETWEEN $4::bigint AND $5::bigint)")
            .bind(character.as_bytes().as_slice()).bind(counter.gate)
            .bind(self.observed_revision.to_string()).bind(minimum).bind(maximum).bind(initial_gate).fetch_one(&mut **tx).await?)
    }
}

pub(super) async fn current_arbaziloth_counter(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    character: CharacterId,
    catalogue: &QuestStateCatalogue,
) -> StoredResult<Option<&'static str>> {
    use oteryn_gameplay_quests::quest::source_deaths;
    let rows = sqlx::query(
        "SELECT track_key, quest_key, value FROM game_character_quest_tracks
          WHERE character_id=encode($1,'hex')::uuid AND track_key=ANY($2::text[])
          ORDER BY track_key FOR UPDATE",
    )
    .bind(character.as_bytes().as_slice())
    .bind(&source_deaths::ARBAZILOTH_HARD_COUNTER_TRACKS[..])
    .fetch_all(&mut **tx)
    .await?;
    let mut tracks = BTreeMap::new();
    for row in rows {
        let key: String = row.try_get("track_key")?;
        let definition = catalogue
            .track(&key)
            .ok_or(DurabilityError::InvalidStoredState)?;
        if row.try_get::<String, _>("quest_key")? != definition.quest {
            return Err(DurabilityError::InvalidStoredState);
        }
        tracks.insert(key, row.try_get("value")?);
    }
    Ok(source_deaths::arbaziloth_hard_counter(&tracks))
}

impl DurabilityRoot {
    pub async fn commit_character_native_quest_kill(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        cause: QuestCause,
        death: NativeQuestDeath,
        catalogue: Arc<QuestStateCatalogue>,
    ) -> Result<QuestTransitionOutcome> {
        let request = QuestTransitionRequest {
            transition_key: death.transition.clone(),
            cause,
        };
        self.commit_quest_inner::<_, 0>(
            authority,
            node,
            fence,
            request,
            catalogue,
            None,
            None,
            None,
            None,
            &super::grizzly::NoGrizzlyPremium,
            None,
            None,
            None,
            Some(death.into()),
            None,
            None,
            None,
            None,
        )
        .await
    }
    #[allow(
        clippy::too_many_arguments,
        reason = "native death evidence and actor admission are independent authorities"
    )]
    pub async fn commit_character_native_quest_kill_with_admission<
        G: super::grizzly::GrizzlyPremiumGate,
    >(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterGameplayFence,
        cause: QuestCause,
        death: NativeQuestDeath,
        catalogue: Arc<QuestStateCatalogue>,
        gate: &G,
        content: Option<&crate::content::native_gameplay::NativeGameplayState>,
    ) -> Result<QuestTransitionOutcome> {
        let request = QuestTransitionRequest {
            transition_key: death.transition.clone(),
            cause,
        };
        self.commit_quest_inner::<_, 0>(
            authority,
            node,
            fence,
            request,
            catalogue,
            None,
            None,
            None,
            None,
            gate,
            None,
            None,
            None,
            Some(super::native_events::NativeQuestEvent::Death(
                death, content,
            )),
            None,
            None,
            None,
            None,
        )
        .await
    }
}
