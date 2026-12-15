//! Native death context is frozen at capture, then independently fenced in SQL.
use super::*;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NativeDeathSource {
    Party(Arc<crate::foundation::PartySnapshot>),
    OrganismsPeer {
        party: Arc<crate::foundation::PartySnapshot>,
        /// Only needed when the killer was not running the mission at death.
        uncredited_killer_value: Option<i64>,
    },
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
        spawn_cohort: Option<&'static str>,
    },
    Encounter(super::encounter_deaths::EncounterDeathContext),
    Source(super::source_deaths::SourceDeathContext),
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
    pub(super) fn valid(
        &self,
        request: &QuestTransitionRequest,
        catalogue: &QuestStateCatalogue,
    ) -> bool {
        self.transition == request.transition_key
            && self.observed_revision > 0
            && matches!(request.cause, QuestCause::CreatureDeath(_))
            && oteryn_gameplay_quests::quest::native_kills::credits_party_at_death(&self.transition)
                == matches!(self.source, NativeDeathSource::PositionedParty { hunt_at: Some(_), .. })
            && match &self.source {
                NativeDeathSource::OrganismsPeer { uncredited_killer_value, .. } => {
                    oteryn_gameplay_quests::quest::native_kills::organisms_task(&self.transition)
                        && uncredited_killer_value.is_none_or(|value| (1..=50).contains(&value))
                        && self.definition_hash.is_none()
                        && oteryn_gameplay_quests::quest::native_kills::counter_for(catalogue,&self.transition)
                            .is_some_and(|counter| counter.creature == self.creature)
                }
                NativeDeathSource::InstanceBoss { .. } | NativeDeathSource::Party(_) | NativeDeathSource::PositionedParty { .. } => {
                    use oteryn_gameplay_quests::quest::world_change_journals;
                    let (position, spawn_cohort) = match &self.source {
                        NativeDeathSource::PositionedParty { position, spawn_cohort, .. } => (Some(*position), *spawn_cohort),
                        _ => (None, None),
                    };
                    world_change_journals::required_spawn_cohort(&self.transition) == spawn_cohort
                    && spawn_cohort.is_none_or(|key| {
                        position.is_some_and(|(x,y,floor)| {
                            crate::durability::world_event::changes::counters::bindings()
                                .is_ok_and(|bindings| bindings.cohort_credit(key, &self.creature,
                                    (i32::from(x), i32::from(y), -i16::from(floor))).is_some())
                        })
                    })
                    && world_change_journals::admits_position(&self.transition, position)
                    && oteryn_gameplay_quests::quest::native_kills::counter_for(
                        catalogue,
                        &self.transition,
                    )
                    .is_some_and(|counter| {
                        let spike = oteryn_gameplay_quests::quest::kill_objectives::party_hunt(counter.transition);
                        counter.creature == self.creature
                            && oteryn_gameplay_quests::quest::native_kills::death_position_matches(
                                counter.transition,
                                counter.death_area,
                                position.map(|(x, y, floor)| {
                                    [i32::from(x), i32::from(y), -i32::from(floor)]
                                }),
                            )
                            && spike.is_none_or(|rule| position.is_some_and(|(x, y, floor)| {
                                rule.contains(i32::from(x), i32::from(y), -i16::from(floor))
                            }))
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
                NativeDeathSource::Source(_) => {
                    self.definition_hash.is_none()
                        && oteryn_gameplay_quests::quest::source_deaths::rule(&self.transition)
                            .is_some_and(|rule| rule.matches_creature(&self.creature) && rule.encounter_source.is_none() && rule.creature != oteryn_gameplay_quests::quest::source_deaths::ARBAZILOTH_ENRAGED)
                }
                NativeDeathSource::EncounterRoom { callback, .. } => {
                    self.definition_hash.is_none()
                        && oteryn_gameplay_quests::quest::source_deaths::rule(&self.transition)
                            .is_some_and(|rule| rule.matches_creature(&self.creature)
                                && rule.encounter_source.as_deref() == Some(callback.as_str()))
                }
                NativeDeathSource::HeraldInstance { .. } => {
                self.definition_hash.is_none()
                    && self.creature == "oteryn:creature.herald_of_fire"
                    && oteryn_gameplay_quests::quest::source_deaths::rule(&self.transition)
                        .is_some_and(|rule| rule.creature == self.creature && rule.top_damage_party)
            }
            NativeDeathSource::ArbazilothHard { .. } => {
                    self.definition_hash.is_none()
                        && self.creature == oteryn_gameplay_quests::quest::source_deaths::ARBAZILOTH_ENRAGED
                        && oteryn_gameplay_quests::quest::source_deaths::arbaziloth_hard_transitions().any(|key| key == self.transition)
                }
            }
    }

    pub(super) fn permits_scope(&self, fence: &CurrentCharacterGameplayFence) -> bool {
        match &self.source {
            NativeDeathSource::InstanceBoss { death, .. } => {
                self.transition == "oteryn:quest-transition/native-kills/first-dragon-selected"
                    && self.creature == "oteryn:creature.the_first_dragon"
                    && matches!(fence.runtime_scope, RuntimeScopeRefV1::Instance { .. })
                    && death.runtime_scope() == fence.runtime_scope
                    && death.scope_ownership_generation() == fence.scope_ownership_generation
            }
            NativeDeathSource::HeraldInstance { death, .. } => {
                matches!(fence.runtime_scope, RuntimeScopeRefV1::Instance { .. })
                    && death.runtime_scope() == fence.runtime_scope
                    && death.scope_ownership_generation() == fence.scope_ownership_generation
            }
            _ => matches!(fence.runtime_scope, RuntimeScopeRefV1::Channel { .. }),
        }
    }

    pub(super) fn party(&self) -> Option<&crate::foundation::PartySnapshot> {
        match &self.source {
            NativeDeathSource::OrganismsPeer { party: source, .. } | NativeDeathSource::PositionedParty { source, .. } | NativeDeathSource::Party(source)
            | NativeDeathSource::InstanceBoss { party: source, .. } => Some(source.as_ref()),
            NativeDeathSource::Source(_) | NativeDeathSource::HeraldInstance { .. } | NativeDeathSource::EncounterRoom { .. } | NativeDeathSource::Encounter(_)  | NativeDeathSource::ArbazilothHard { .. } => None,
        }
    }

    pub(super) fn bind(&self, binding: &mut [u8; 33]) -> Result<()> {
        match &self.source {
            NativeDeathSource::Party(source) => super::grizzly::bind_party(binding, source)?,
            NativeDeathSource::OrganismsPeer { party, uncredited_killer_value } => {
                super::grizzly::bind_party(binding, party)?;
                let digest = Sha256::new().chain_update(*binding).chain_update(b"organisms-peer-v1")
                    .chain_update(uncredited_killer_value.unwrap_or(0).to_be_bytes()).finalize();
                binding[1..].copy_from_slice(&digest);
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
                spawn_cohort,
            } => {
                super::grizzly::bind_party(binding, source)?;
                let mut digest = Sha256::new()
                    .chain_update(*binding)
                    .chain_update(b"native-death-origin-v1")
                    .chain_update(x.to_be_bytes())
                    .chain_update(y.to_be_bytes())
                    .chain_update(floor.to_be_bytes());
                if let Some(at) = hunt_at { digest.update(at.to_be_bytes()); }
                let digest = if let Some(cohort) = spawn_cohort {
                    digest.chain_update(cohort.as_bytes())
                } else {
                    digest
                };
                binding[1..].copy_from_slice(&digest.finalize());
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
            NativeDeathSource::EncounterRoom { source, callback, death } => {
                source.bind(binding);
                let digest = Sha256::new().chain_update(*binding)
                    .chain_update(b"quest-encounter-room-death-v1")
                    .chain_update(death.native_bytes())
                    .chain_update(callback.as_bytes())
                    .finalize();
                binding[1..].copy_from_slice(&digest);
            }
            NativeDeathSource::ArbazilothHard { source, death } => {
                source.bind(binding);
                let digest = Sha256::new().chain_update(*binding)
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
            .chain_update(self.creature.as_bytes())
            .chain_update(self.observed_revision.to_be_bytes());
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
        if let NativeDeathSource::ArbazilothHard { source, death } = &self.source {
            if !self.permits_scope(&fence)
                || death.runtime_scope() != fence.runtime_scope
                || death.scope_ownership_generation() != fence.scope_ownership_generation
            {
                return Ok(false);
            }
            return source.admit(tx, fence, self).await;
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
            } => Some((
                death,
                *died_at_unix_ms,
                "oteryn:boss.the_first_dragon",
                None,
            )),
            NativeDeathSource::HeraldInstance {
                source,
                death,
                died_at_unix_ms,
            } => Some((
                death,
                *died_at_unix_ms,
                "oteryn:boss.herald_of_fire",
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
        let character = fence.character_id;
        let counter =
            oteryn_gameplay_quests::quest::native_kills::counter_for(catalogue, &self.transition)
                .ok_or(DurabilityError::InvalidStoredState)?;
        if counter.track == "oteryn:quest-progress/quest/u10_80/the_great_dragon_hunt/dragon_counter" {
            // Each hoard collection advances this track, even after the achievement unlocks.
            let collected_since_death: bool = sqlx::query_scalar(
                "SELECT EXISTS(SELECT 1 FROM game_character_quest_tracks
                 WHERE character_id=encode($1,'hex')::uuid AND track_key=$2
                 AND committed_character_revision > $3::text::numeric)",
            )
            .bind(character.as_bytes().as_slice())
            .bind("oteryn:quest-progress/quest/u10_80/the_great_dragon_hunt/achievement")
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
        let (minimum, maximum) = oteryn_gameplay_quests::quest::native_kills::counter(counter.transition).map_or((counter.gate_value, counter.gate_value), |counter| counter.gate_bounds());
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
        let definition = catalogue.track(&key).ok_or(DurabilityError::InvalidStoredState)?;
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
        None, None, None,)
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
            Some(death.into()),
            None,
            None,
            None,
            None,
        )
        .await
    }
}
