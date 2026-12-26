//! Source-qualified multi-effect attacks and sealed delayed callback stages.
//! The original sixteen retain their PROJECT snapshot primary-then-callback
//! batching, stronger PZ gates and GlobalUnverified uniform draw qualification.
//! Sealed callback readers supply their separately qualified donor normal law.
use super::*;
mod omrafir;
use crate::content::{ProjectV2AffectsKind, ProjectV2Draft, ProjectV2EffectAffects};
use crate::creature_area_heal::CreatureHealCatalog;
use crate::foundation::{OwnerDamageCommand, OwnerDamageResult};
use crate::player_lethal::PlayerHealReceipt;
#[derive(Debug, Clone)]
pub struct ComposedSource {
    caster: Ref,
    pub ability: Ref,
    index: usize,
    details: Box<crate::content::ProjectV2AbilityDetails>,
    primary: Option<SpellSource>,
    pub callbacks: Vec<Callback>,
    fingerprint: [u8; 32],
    content: [u8; 32],
    pub range: u16,
    pub magnitude: Option<ProjectV2Magnitude>,
    callback_stage: Option<u8>,
    anchor: Option<SourcePositionAnchor>,
    omrafir_stage: Option<crate::content::native_omrafir::QualifiedOmrafirBeamStage>,
    retained_caster: Option<(
        oteryn_gameplay_entities::NativeRetainedCallbackCaster,
        crate::content::native_monster_callbacks::QualifiedNativeCallbackStage,
    )>,
}
#[derive(Debug, Clone)]
pub struct Callback {
    filter: ProjectV2EffectAffects,
    heal: bool,
    minimum: u32,
    maximum: u32,
}
impl ComposedSource {
    /// Compile one sealed source callback stage without synthesizing a native profile.
    pub fn from_callback_stage(
        native: &crate::content::native_gameplay::NativeGameplayState,
        stage: &crate::content::native_monster_callbacks::QualifiedNativeCallbackStage,
        anchor: Option<SourcePositionAnchor>,
    ) -> Result<Self, AttackError> {
        let parent = stage.parent();
        let entry = parent.entry();
        if parent.content() != native.source_digest() || stage.index() >= 3 {
            return Err(AttackError::ContentChanged);
        }
        let record = native
            .creature_records(&entry.creature.key)
            .find(|record| record.profile.target == entry.creature)
            .ok_or(AttackError::InvalidSource)?;
        let Data::Creature(creature) = &record.profile.data else {
            return Err(AttackError::InvalidSource);
        };
        let critical = crate::source_critical_baseline::SourceCriticalBaseline::qualify(
            &entry.creature.key,
            creature
                .details
                .as_ref()
                .map_or(0, |details| details.critical_chance_ppm),
            false,
        )
        .map_err(|_| AttackError::InvalidSource)?;
        let needs_target =
            entry.ability.key == crate::content::native_monster_callbacks::CANDY_HORROR_WAVE;
        let primary = SpellSource {
            list: ScheduleList::Attack,
            creature_key: entry.creature.key.clone(),
            ability: entry.ability.clone(),
            entry_index: entry.index,
            minimum: stage.minimum(),
            maximum: stage.maximum(),
            reference_level: creature
                .details
                .as_ref()
                .and_then(|details| details.reference_level),
            reference_level_overrides: creature.details.as_ref().map_or_else(Vec::new, |details| {
                details.reference_level_overrides.clone()
            }),
            critical,
            conditions: Vec::new(),
            appearances: Vec::new(),
            appearance_cast: false,
            formula_revision: None,
            fingerprint: stage.fingerprint(),
            content_digest: parent.content(),
            element: Some(stage.element().to_owned()),
            armor: stage.armor(),
            range: 0,
            magnitude: None,
            area: stage.area().cloned(),
            chain: None,
            presentation: stage.presentation().cloned().map(Box::new),
            source_none_correction: false,
            dispel_invisible: false,
            variants: Vec::new(),
            variant_child: None,
            windup: None,
            needs_target,
            needs_direction: stage.needs_direction(),
        };
        let details = crate::content::ProjectV2AbilityDetails {
            kind: crate::content::ProjectV2AbilityKind::Spell,
            range_tiles: 0,
            needs_target,
            needs_direction: stage.needs_direction(),
            area: stage.area().cloned(),
            effects: Vec::new(),
            variants: Vec::new(),
            encounter: None,
            path_requirement: None,
            chain: None,
            windup: None,
            cast_cue: None,
            impact_cue: None,
        };
        Ok(Self {
            caster: entry.creature.clone(),
            ability: entry.ability.clone(),
            index: entry.index,
            details: Box::new(details),
            primary: Some(primary),
            callbacks: Vec::new(),
            fingerprint: stage.fingerprint(),
            content: parent.content(),
            range: stage.range_tiles(),
            magnitude: stage.magnitude(),
            callback_stage: Some(stage.index() as u8),
            anchor,
            omrafir_stage: None,
            retained_caster: None,
        })
    }
    /// Attach only the live-scheduled native caster capability to the exact
    /// immutable stage from which this composed source was derived.
    pub fn with_native_retained_caster(
        mut self,
        stage: &crate::content::native_monster_callbacks::QualifiedNativeCallbackStage,
        caster: oteryn_gameplay_entities::NativeRetainedCallbackCaster,
    ) -> Result<Self, AttackError> {
        let entry = stage.parent().entry();
        if self.callback_stage != Some(stage.index() as u8)
            || self.fingerprint != stage.fingerprint()
            || self.caster != entry.creature
            || self.ability != entry.ability
            || self.index != entry.index
            || self.content != stage.parent().content()
            || self.range != stage.range_tiles()
            || self.magnitude != stage.magnitude()
            || !self.callbacks.is_empty()
        {
            return Err(AttackError::InvalidSource);
        }
        self.retained_caster = Some((caster, stage.clone()));
        Ok(self)
    }
    fn retained_caster_is_current(&self, runtime: &ChannelRuntimeV1, actor: ExactActorRef) -> bool {
        self.retained_caster
            .as_ref()
            .is_some_and(|(caster, stage)| caster.matches_stage(runtime, actor, stage))
    }
    pub fn from_native(
        draft: &ProjectV2Draft,
        caster: &Ref,
        index: usize,
        content: [u8; 32],
    ) -> Result<Self, AttackError> {
        Self::from_native_parts(
            caster,
            index,
            &draft.core.records,
            &draft.state.authoring_profiles,
            content,
        )
    }
    /// Qualify the same exact source bodies from the loaded creature's admitted closure.
    pub fn from_native_parts(
        caster: &Ref,
        index: usize,
        records: &[ProjectReferenceRecord],
        profiles: &[ProjectV2AuthoringProfile],
        content: [u8; 32],
    ) -> Result<Self, AttackError> {
        let (expected, case) = SOURCES
            .as_ref()
            .map_err(|_| AttackError::InvalidSource)?
            .iter()
            .find_map(|source| {
                source
                    .cases
                    .iter()
                    .find(|case| case.creature == caster.key && case.entry == index)
                    .map(|case| (source, case))
            })
            .ok_or(AttackError::UnsupportedShape)?;
        if caster.family != ProjectV2Family::Creature || caster.revision != "definition-r1" {
            return Err(AttackError::InvalidSource);
        }
        let mut map = BTreeMap::new();
        for p in profiles {
            if map.insert(p.target.clone(), &p.data).is_some() {
                return Err(AttackError::InvalidSource);
            }
        }
        let Some(ProjectReferenceRecord::Creature{behavior,..})=records.iter().find(|r|matches!(r,ProjectReferenceRecord::Creature{identity,..}if identity.key==caster.key&&identity.revision==caster.revision))else{return Err(AttackError::InvalidSource)};
        let bref = Ref {
            family: ProjectV2Family::Behavior,
            key: behavior.key.clone(),
            revision: behavior.revision.clone(),
        };
        let Some(Data::Behavior(b)) = map.get(&bref).copied() else {
            return Err(AttackError::InvalidSource);
        };
        let entry = b.attacks.get(index).ok_or(AttackError::InvalidSource)?;
        if index >= 16 || b.attacks.len() > 16 || case.ability != entry.ability.key {
            return Err(AttackError::InvalidSource);
        }
        if let Some(schedule) = &case.schedule
            && serde_json::to_value(entry).map_err(|_| AttackError::InvalidSource)? != *schedule
        {
            return Err(AttackError::InvalidSource);
        }
        let Some(Data::Creature(cp)) = map.get(caster).copied() else {
            return Err(AttackError::InvalidSource);
        };
        if !cp.abilities.contains(&entry.ability) {
            return Err(AttackError::InvalidSource);
        }
        // Exact source-corrected native closure; no guessing a removed/changed secondary branch.
        let body = expected
            .abilities
            .get(&entry.ability.key)
            .ok_or(AttackError::InvalidSource)?;
        for p in body["profiles"]
            .as_array()
            .ok_or(AttackError::InvalidSource)?
        {
            let reference: Ref = serde_json::from_value(p["target"].clone())
                .map_err(|_| AttackError::InvalidSource)?;
            let actual = map
                .get(&reference)
                .copied()
                .ok_or(AttackError::InvalidSource)?;
            if serde_json::to_value(actual).map_err(|_| AttackError::InvalidSource)? != p["data"] {
                return Err(AttackError::InvalidSource);
            }
        }
        for record in body["records"]
            .as_array()
            .ok_or(AttackError::InvalidSource)?
        {
            let key = record["identity"]["key"]
                .as_str()
                .ok_or(AttackError::InvalidSource)?;
            let actual = records
                .iter()
                .find(|r| {
                    serde_json::to_value(r)
                        .ok()
                        .is_some_and(|v| v["identity"]["key"] == key)
                })
                .ok_or(AttackError::InvalidSource)?;
            if serde_json::to_value(actual).map_err(|_| AttackError::InvalidSource)? != *record {
                return Err(AttackError::InvalidSource);
            }
        }
        let Some(Data::Ability(a)) = map.get(&entry.ability).copied() else {
            return Err(AttackError::InvalidSource);
        };
        let details = a.details.as_deref().ok_or(AttackError::InvalidSource)?;
        let primary = body["primary"]
            .as_u64()
            .map(|i| {
                SpellSource::from_native_executable(
                    caster, index, records, profiles, content, i as usize,
                )
            })
            .transpose()?;
        let mut callbacks = Vec::new();
        for c in body["callbacks"]
            .as_array()
            .ok_or(AttackError::InvalidSource)?
        {
            let filter: ProjectV2EffectAffects = serde_json::from_value(c["filter"].clone())
                .map_err(|_| AttackError::InvalidSource)?;
            let minimum = c["minimum"]
                .as_u64()
                .and_then(|x| u32::try_from(x).ok())
                .ok_or(AttackError::InvalidSource)?;
            let maximum = c["maximum"]
                .as_u64()
                .and_then(|x| u32::try_from(x).ok())
                .ok_or(AttackError::InvalidSource)?;
            if minimum > maximum {
                return Err(AttackError::InvalidSource);
            }
            callbacks.push(Callback {
                filter,
                heal: c["heal"].as_bool().ok_or(AttackError::InvalidSource)?,
                minimum,
                maximum,
            });
        }
        let fingerprint = Sha256::digest(
            serde_json::to_vec(&(caster, index, entry, body, content))
                .map_err(|_| AttackError::InvalidSource)?,
        )
        .into();
        Ok(Self {
            caster: caster.clone(),
            ability: entry.ability.clone(),
            index,
            details: Box::new(details.clone()),
            primary,
            callbacks,
            fingerprint,
            content,
            range: entry.range_tiles.unwrap_or(details.range_tiles),
            magnitude: entry.magnitude,
            callback_stage: None,
            anchor: None,
            omrafir_stage: None,
            retained_caster: None,
        })
    }
}
/// Every fact is read from the existing current map/combat/role owner. No default allow.
pub trait ComposedWorldReader: SpellWorldReader {
    fn creature_combat(
        &mut self,
        _r: &ChannelRuntimeV1,
        _issuer: ExactActorRef,
        _target: ExactActorRef,
        _element: Option<&str>,
        _stamp: RuntimeWorkStamp,
    ) -> Option<CreatureCombatFacts> {
        None
    }
    /// Apply the current creature response to the actual post-armor magnitude.
    /// Existing snapshot readers retain their admitted multiplier arithmetic;
    /// production readers may delegate to the creature combat-rule owner directly.
    #[allow(clippy::too_many_arguments)]
    fn creature_damage_response(
        &mut self,
        _r: &ChannelRuntimeV1,
        _issuer: ExactActorRef,
        _target: ExactActorRef,
        _element: Option<&str>,
        amount: u32,
        facts: CreatureCombatFacts,
        _stamp: RuntimeWorkStamp,
    ) -> Option<u32> {
        if facts.multiplier_ppm > 10_000_000 {
            return None;
        }
        if facts.immune {
            Some(0)
        } else {
            u32::try_from(u64::from(amount) * u64::from(facts.multiplier_ppm) / 1_000_000).ok()
        }
    }
    fn callback_allowed(
        &mut self,
        _r: &ChannelRuntimeV1,
        _issuer: ExactActorRef,
        _target: ExactActorRef,
        _ability: &Ref,
        _stamp: RuntimeWorkStamp,
    ) -> Option<bool> {
        None
    }
    fn non_player_side(
        &mut self,
        _r: &ChannelRuntimeV1,
        _target: ExactActorRef,
        _stamp: RuntimeWorkStamp,
    ) -> Option<bool> {
        None
    }
    fn top_creature(
        &mut self,
        _r: &ChannelRuntimeV1,
        _target: ExactActorRef,
        _stamp: RuntimeWorkStamp,
    ) -> Option<bool> {
        None
    }
}
#[derive(Debug, Clone, Copy)]
pub struct CreatureCombatFacts {
    pub allowed: bool,
    pub immune: bool,
    pub armor: u32,
    pub multiplier_ppm: u32,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BranchReceipt {
    Creature(OwnerDamageResult),
    PlayerDamage(PlayerDamageReceipt),
    PlayerHeal(PlayerHealReceipt),
    Zero,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComposedOutcome {
    pub primary: Option<SpellOutcome>,
    pub branches: Vec<(usize, ExactActorRef, Result<BranchReceipt, AttackError>)>,
    pub qualification: &'static str,
}
pub struct Memo {
    actor: ExactActorRef,
    index: usize,
    callback_stage: Option<u8>,
    sequence: u64,
    at: SemanticTimeMicros,
    binding: [u8; 32],
    activation: u64,
    result: ComposedOutcome,
}
#[derive(Default)]
pub struct ComposedOwner {
    pub memos: Vec<Memo>,
}
impl std::fmt::Debug for ComposedOwner {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ComposedOwner")
            .field("memos", &self.memos.len())
            .finish()
    }
}
enum Request {
    CreatureDamage {
        key: String,
        amount: u32,
        occurrence: String,
        binding: Vec<u8>,
    },
    CreatureHeal {
        requests: Vec<(ExactActorRef, String, u64, u64)>,
    },
    Player {
        session: GameSessionId,
        amount: u32,
        base_damage: u32,
        heal: bool,
        hazard_critical: bool,
        occurrence: String,
    },
}
struct Task {
    branch: usize,
    target: ExactActorRef,
    request: Request,
}
impl ComposedOwner {
    // Keep execute ABI explicit: current runtime owner, independent fence/stamp, exact actor/session/source and occurrence/policy facts are separate admission inputs.
    #[allow(clippy::too_many_arguments)]
    pub fn execute(
        &mut self,
        r: &mut ChannelRuntimeV1,
        fence: &ScopeRuntimeFence,
        stamp: RuntimeWorkStamp,
        vitals: &mut dyn PlayerLethalVitals,
        catalog: &CreatureHealCatalog,
        source: &ComposedSource,
        proposal: &ProfileAbilityProposal,
        reader: &mut dyn ComposedWorldReader,
        now: SemanticTimeMicros,
    ) -> Result<ComposedOutcome, AttackError> {
        self.execute_inner(
            r,
            Some(fence),
            stamp,
            vitals,
            catalog,
            source,
            proposal,
            reader,
            now,
        )
    }
    #[allow(clippy::too_many_arguments)]
    pub fn execute_current(
        &mut self,
        r: &mut ChannelRuntimeV1,
        stamp: RuntimeWorkStamp,
        vitals: &mut dyn PlayerLethalVitals,
        catalog: &CreatureHealCatalog,
        source: &ComposedSource,
        proposal: &ProfileAbilityProposal,
        reader: &mut dyn ComposedWorldReader,
        now: SemanticTimeMicros,
    ) -> Result<ComposedOutcome, AttackError> {
        self.execute_inner(
            r, None, stamp, vitals, catalog, source, proposal, reader, now,
        )
    }
    #[allow(clippy::too_many_arguments)]
    fn execute_inner(
        &mut self,
        r: &mut ChannelRuntimeV1,
        fence: Option<&ScopeRuntimeFence>,
        stamp: RuntimeWorkStamp,
        vitals: &mut dyn PlayerLethalVitals,
        catalog: &CreatureHealCatalog,
        source: &ComposedSource,
        proposal: &ProfileAbilityProposal,
        reader: &mut dyn ComposedWorldReader,
        now: SemanticTimeMicros,
    ) -> Result<ComposedOutcome, AttackError> {
        let binding = r.binding();
        let current = fence
            .or_else(|| r.owner_fence().ok())
            .ok_or(AttackError::StaleOwner)?;
        if !current.is_current_for_scope(binding.runtime_scope(), binding.scope_generation())
            || !current.accepts_stamp(stamp)
        {
            return Err(AttackError::StaleOwner);
        }
        if r.content_pin().server_artifact_digest() != source.content || !catalog.matches_current(r)
        {
            return Err(AttackError::ContentChanged);
        }
        // All retained native source callback/primary formulas in this bounded source set
        // are definition-r1; preparing a branch must not bypass the occurrence revision guard.
        if proposal.occurrence.revisions().formula() != "definition-r1" {
            return Err(AttackError::InvalidSource);
        }
        if !r.matches_live_creature_identity(proposal.issuer, source.caster.key.as_bytes())
            && !source.retained_caster_is_current(r, proposal.issuer)
            && !r
                .companion_snapshot_including_dead(proposal.issuer)
                .is_ok_and(|snapshot| snapshot.state.policy.definition_key == source.caster.key)
        {
            return Err(AttackError::StaleIssuer);
        }
        if proposal.list != ScheduleList::Attack
            || proposal.ability != source.ability
            || proposal.entry_index != source.index
            || proposal.range_tiles != source.range
            || proposal.magnitude != source.magnitude
        {
            return Err(AttackError::InvalidSource);
        }
        let prefix = format!("ai-profile:{}:", hex(&proposal.issuer.placement_identity()));
        let occurrence = proposal.occurrence.id().as_str();
        let parent_occurrence = if let Some(stage) = source.callback_stage {
            occurrence
                .strip_prefix("callback:")
                .and_then(|parent| parent.strip_suffix(&format!(":stage:{stage}")))
                .ok_or(AttackError::InvalidPlan)?
        } else {
            occurrence
        };
        let tail = parent_occurrence
            .strip_prefix(&prefix)
            .ok_or(AttackError::InvalidPlan)?;
        let (raw, suffix) = tail.split_once(':').ok_or(AttackError::InvalidPlan)?;
        let sequence = raw.parse::<u64>().map_err(|_| AttackError::InvalidPlan)?;
        if suffix != format!("attack:{}", source.index) {
            return Err(AttackError::InvalidPlan);
        }
        let proof = Sha256::digest(
            serde_json::to_vec(&(source.fingerprint, format!("{proposal:?}")))
                .map_err(|_| AttackError::InvalidPlan)?,
        )
        .into();
        let activation = r.content_pin().activation_sequence();
        self.memos.retain(|m| {
            (r.contains_live_creature(m.actor)
                || source.retained_caster_is_current(r, m.actor)
                || r.companion_snapshot_including_dead(m.actor).is_ok())
                && m.activation == activation
        });
        let old = self.memos.iter().position(|m| {
            m.actor == proposal.issuer
                && m.index == source.index
                && m.callback_stage == source.callback_stage
        });
        if let Some(i) = old {
            let m = &self.memos[i];
            if sequence < m.sequence || now < m.at {
                return Err(AttackError::InvalidPlan);
            }
            if sequence == m.sequence {
                return if m.binding == proof {
                    Ok(m.result.clone())
                } else {
                    Err(AttackError::InvalidPlan)
                };
            }
        }
        if !r.contains_live_creature(proposal.issuer)
            && !source.retained_caster_is_current(r, proposal.issuer)
        {
            return Err(AttackError::StaleIssuer);
        }
        if old.is_none() {
            if self.memos.len() >= 64 * 16 {
                return Err(AttackError::LedgerFull);
            }
            self.memos
                .try_reserve(1)
                .map_err(|_| AttackError::LedgerFull)?;
        }
        let generic = DamageSpellOwner::default();
        let mut prepared = source
            .primary
            .as_ref()
            .map(|p| {
                generic.prepare_target_anchored(
                    r,
                    p,
                    proposal,
                    reader,
                    stamp,
                    None,
                    now,
                    source.anchor.as_ref(),
                )
            })
            .transpose()?;
        // Independently current player state, including immutable maximum, before ANY owner write.
        if let Some(p) = &prepared {
            for t in &p.targets {
                vitals
                    .source_player_health(r, t.target, t.session)
                    .ok_or(AttackError::MissingVitals)?;
            }
        }
        let tiles = source.tiles(r, proposal, reader, stamp)?;
        // Bound the actual cast area, not the entire Channel's creature population.
        // The current census remains complete; never silently truncate recipients.
        let mut candidates = Vec::new();
        for (actor, position, session) in r
            .positioned_actors_around(tiles.iter().copied(), false)
            .map_err(|_| AttackError::InvalidPlan)?
        {
            let at = position.position();
            if session.is_some() || !tiles.contains(&(at.x, at.y, at.floor)) {
                continue;
            }
            if candidates.len() >= 64 {
                return Err(AttackError::LedgerFull);
            }
            candidates
                .try_reserve(1)
                .map_err(|_| AttackError::LedgerFull)?;
            candidates.push(actor);
        }
        let players = reader
            .current_players(r, stamp)
            .ok_or(AttackError::MissingCombatFacts)?;
        if players.len() > 64 {
            return Err(AttackError::LedgerFull);
        }
        let mut seen = std::collections::BTreeSet::new();
        if players
            .iter()
            .any(|(a, _)| !seen.insert(a.placement_identity()))
        {
            return Err(AttackError::InvalidPlan);
        }
        let root = GameplayDecisionRoot::from_bytes(source.content);
        let digest = Sha256::new()
            .chain_update(b"oteryn:composed-source-callback:v1")
            .chain_update(proposal.occurrence.id().as_str().as_bytes())
            .finalize();
        let mut id = [0; 16];
        id.copy_from_slice(&digest[..16]);
        let id = DecisionOccurrenceId::from_bytes(id);
        let mut tasks = Vec::new();
        // Preflight follows the existing primary-then-callback order. A primary's
        // planned Hazard critical reserves the same target window for this batch.
        let mut hazard_critical_targets = Vec::new();
        hazard_critical_targets
            .try_reserve(64)
            .map_err(|_| AttackError::LedgerFull)?;
        if let Some(primary) = &prepared {
            for target in &primary.targets {
                if target.hazard_critical {
                    hazard_critical_targets.push((target.target, target.session));
                }
            }
        }
        // Primary HP precedes tile callbacks in pinned Combat::CombatFunc. PROJECT batches
        // current snapshot tiles; cross-owner commits retain partial receipts, not atomic fiction.
        if let (Some(primary), Some(prepared)) = (&source.primary, &prepared) {
            for target in &candidates {
                if *target == proposal.issuer
                    || !source.contains(r, *target, &tiles, proposal.issuer)?
                {
                    continue;
                }
                let facts = reader
                    .creature_combat(
                        r,
                        proposal.issuer,
                        *target,
                        primary.element.as_deref(),
                        stamp,
                    )
                    .ok_or(AttackError::MissingCombatFacts)?;
                if !facts.allowed {
                    continue;
                }
                if facts.multiplier_ppm > 10_000_000 {
                    return Err(AttackError::InvalidPlan);
                }
                let (key, _) = catalog
                    .current_target(r, *target)
                    .map_err(|_| AttackError::InvalidSource)?;
                let target_child = format!(
                    "{}:target:{}",
                    proposal.occurrence.id().as_str(),
                    hex(&target.placement_identity())
                );
                let target_digest = Sha256::new()
                    .chain_update(b"oteryn:creature-damage-spell-target:v1")
                    .chain_update(target_child.as_bytes())
                    .finalize();
                let mut target_id = [0; 16];
                target_id.copy_from_slice(&target_digest[..16]);
                let target_draw = deterministic_decision_u64(
                    &root,
                    DecisionOccurrenceId::from_bytes(target_id),
                    "source_target_damage",
                    source.index as u64,
                )
                .map_err(|_| AttackError::InvalidPlan)?;
                let raw = match reader.source_damage_draw(
                    primary.minimum,
                    primary.maximum,
                    target_draw,
                    Some(*target),
                )? {
                    Some(amount) => u32::try_from(
                        r.encounter_source_damage(
                            proposal.issuer,
                            u64::from(amount),
                            super::source_overpower_roll(primary, proposal)?,
                        )
                        .map_err(|_| AttackError::NumericOverflow)?
                        .0,
                    )
                    .map_err(|_| AttackError::NumericOverflow)?,
                    None => prepared.result.requested,
                };
                let armor = if primary.armor {
                    let (lo, hi) =
                        crate::creature_auto_attack::canonical_armor_bounds(facts.armor)?;
                    if lo == hi {
                        lo
                    } else {
                        let d = deterministic_decision_u64(
                            &root,
                            id,
                            "composed_npc_armor",
                            source.index as u64,
                        )
                        .map_err(|_| AttackError::InvalidPlan)?;
                        u32::try_from(crate::spell::uniform_draw(d, i64::from(lo), i64::from(hi)))
                            .map_err(|_| AttackError::NumericOverflow)?
                    }
                } else {
                    0
                };
                let amount = reader
                    .creature_damage_response(
                        r,
                        proposal.issuer,
                        *target,
                        primary.element.as_deref(),
                        raw.saturating_sub(armor),
                        facts,
                        stamp,
                    )
                    .ok_or(AttackError::MissingCombatFacts)?;
                let occurrence = format!(
                    "{}:primary:{}",
                    proposal.occurrence.id().as_str(),
                    hex(&target.placement_identity())
                );
                tasks.try_reserve(1).map_err(|_| AttackError::LedgerFull)?;
                tasks.push(Task {
                    branch: 0,
                    target: *target,
                    request: Request::CreatureDamage {
                        key,
                        amount,
                        binding: damage_binding(&occurrence, &source.fingerprint)?,
                        occurrence,
                    },
                });
            }
        }
        for (i, callback) in source.callbacks.iter().enumerate() {
            for target in &candidates {
                if !source.contains(r, *target, &tiles, proposal.issuer)? {
                    continue;
                }
                let key = std::str::from_utf8(
                    r.current_live_creature_identity(*target)
                        .map_err(|_| AttackError::StaleTarget)?,
                )
                .map_err(|_| AttackError::InvalidSource)?;
                if *target == proposal.issuer && !callback.filter.includes_caster
                    || callback.filter.excludes_caster_name && key == source.caster.key
                {
                    continue;
                }
                let admitted = match callback.filter.kind {
                    ProjectV2AffectsKind::NamedCreatures => {
                        callback.filter.creatures.iter().any(|c| c.key == key)
                    }
                    ProjectV2AffectsKind::NonPlayerSide => reader
                        .non_player_side(r, *target, stamp)
                        .ok_or(AttackError::MissingCombatFacts)?,
                    ProjectV2AffectsKind::PlayerSide => !reader
                        .non_player_side(r, *target, stamp)
                        .ok_or(AttackError::MissingCombatFacts)?,
                    ProjectV2AffectsKind::Players => false,
                    _ => return Err(AttackError::UnsupportedShape),
                };
                if !admitted {
                    continue;
                }
                if callback.filter.top_creature_only
                    && !reader
                        .top_creature(r, *target, stamp)
                        .ok_or(AttackError::MissingCombatFacts)?
                {
                    continue;
                }
                if !reader
                    .callback_allowed(r, proposal.issuer, *target, &source.ability, stamp)
                    .ok_or(AttackError::MissingCombatFacts)?
                {
                    continue;
                }
                let (key, max) = catalog
                    .current_target(r, *target)
                    .map_err(|_| AttackError::InvalidSource)?;
                let (amount, occurrence) = callback.draw(&root, id, proposal, *target, i)?;
                let request = if callback.heal {
                    let mut requests = Vec::new();
                    requests
                        .try_reserve_exact(1)
                        .map_err(|_| AttackError::LedgerFull)?;
                    requests.push((*target, key, max, u64::from(amount)));
                    Request::CreatureHeal { requests }
                } else {
                    Request::CreatureDamage {
                        key,
                        amount,
                        binding: damage_binding(&occurrence, &source.fingerprint)?,
                        occurrence,
                    }
                };
                tasks.try_reserve(1).map_err(|_| AttackError::LedgerFull)?;
                tasks.push(Task {
                    branch: i + 1,
                    target: *target,
                    request,
                });
            }
            if matches!(
                callback.filter.kind,
                ProjectV2AffectsKind::Players | ProjectV2AffectsKind::PlayerSide
            ) {
                for (target, session) in &players {
                    if !source.contains(r, *target, &tiles, proposal.issuer)? {
                        continue;
                    }
                    if callback.filter.top_creature_only
                        && !reader
                            .top_creature(r, *target, stamp)
                            .ok_or(AttackError::MissingCombatFacts)?
                    {
                        continue;
                    }
                    let facts = reader
                        .combat(r, proposal.issuer, *target, *session, None, stamp)
                        .ok_or(AttackError::MissingCombatFacts)?;
                    let a = facts.attack;
                    if a.issuer != proposal.issuer
                        || a.target != *target
                        || a.session != *session
                        || a.revision == 0
                    {
                        return Err(AttackError::InvalidPlan);
                    }
                    // Source callbacks operate on area occupants, without an AI
                    // visibility check: frozen_minion_wave.lua:16-30 and
                    // source_of_corruption_wave.lua:11-24 (Crystal 201189f).
                    if a.issuer_pz || a.target_pz || a.issuer_protected || a.target_protected {
                        continue;
                    }
                    vitals
                        .source_player_health(r, *target, *session)
                        .ok_or(AttackError::MissingVitals)?;
                    let (amount, occurrence) = callback.draw(&root, id, proposal, *target, i)?;
                    let hazard = if callback.heal {
                        oteryn_gameplay_combat::hazard::IncomingHazardDamage {
                            amount,
                            critical: false,
                        }
                    } else {
                        let digest = Sha256::new()
                            .chain_update(b"oteryn:callback-hazard:v1")
                            .chain_update(occurrence.as_bytes())
                            .finalize();
                        let mut child = [0; 16];
                        child.copy_from_slice(&digest[..16]);
                        let draw = deterministic_decision_u64(
                            &root,
                            DecisionOccurrenceId::from_bytes(child),
                            "hazard_critical",
                            i as u64,
                        )
                        .map_err(|_| AttackError::InvalidPlan)?
                            % 1_000_000;
                        oteryn_gameplay_combat::hazard::incoming_damage(
                            r,
                            &a,
                            amount,
                            draw as u32,
                            now.get(),
                            hazard_critical_targets.contains(&(*target, *session)),
                        )
                        .map_err(|_| AttackError::NumericOverflow)?
                    };
                    if hazard.critical {
                        if hazard_critical_targets.len() >= 64 {
                            return Err(AttackError::LedgerFull);
                        }
                        hazard_critical_targets.push((*target, *session));
                    }
                    tasks.try_reserve(1).map_err(|_| AttackError::LedgerFull)?;
                    tasks.push(Task {
                        branch: i + 1,
                        target: *target,
                        request: Request::Player {
                            session: *session,
                            amount: hazard.amount,
                            base_damage: amount,
                            heal: callback.heal,
                            hazard_critical: hazard.critical,
                            occurrence,
                        },
                    });
                }
            }
        }
        // Health components share the one incoming-hit selection and original summed roll.
        let mut incoming = Vec::new();
        incoming
            .try_reserve(players.len())
            .map_err(|_| AttackError::LedgerFull)?;
        for (target, session) in &players {
            let primary = prepared.as_mut().and_then(|prepared| {
                prepared
                    .targets
                    .iter_mut()
                    .find(|prepared| prepared.target == *target && prepared.session == *session)
            });
            let primary_health = source
                .primary
                .as_ref()
                .is_some_and(|source| source.element.as_deref() != Some("mana_drain"));
            let mut base_damage = if primary_health {
                primary.as_ref().map_or(0, |primary| primary.base_damage)
            } else {
                0
            };
            for task in &tasks {
                if task.target == *target
                    && let Request::Player {
                        session: target_session,
                        base_damage: amount,
                        heal: false,
                        ..
                    } = task.request
                    && target_session == *session
                {
                    base_damage = base_damage
                        .checked_add(amount)
                        .ok_or(AttackError::NumericOverflow)?;
                }
            }
            let handled = if let Some(primary) = primary.filter(|_| primary_health) {
                primary.base_damage = base_damage;
                !primary.blocked
                    && vitals
                        .source_hit_gate(
                            r,
                            *target,
                            *session,
                            primary.amount,
                            crate::player_lethal::PlayerHitKind::from_element(
                                source
                                    .primary
                                    .as_ref()
                                    .and_then(|primary| primary.element.as_deref()),
                            ),
                            now,
                        )
                        .ok_or(AttackError::MissingVitals)?
            } else {
                false
            };
            let text = format!(
                "{}:target:{}",
                proposal.occurrence.id().as_str(),
                hex(&target.placement_identity())
            );
            let digest = Sha256::new()
                .chain_update(b"oteryn.charm.source.v1")
                .chain_update(text.as_bytes())
                .finalize();
            let mut identity = [0; 16];
            identity.copy_from_slice(&digest[..16]);
            incoming.push((
                *target,
                *session,
                base_damage,
                handled,
                DecisionOccurrenceId::from_bytes(identity),
            ));
        }
        // One target selection cancels every Player branch of this source occurrence,
        // including callback-only spells. Freeze it before any primary or callback writes.
        let mut cancelled = Vec::new();
        cancelled
            .try_reserve(players.len())
            .map_err(|_| AttackError::LedgerFull)?;
        for (target, session) in &players {
            let harmful = prepared.as_ref().is_some_and(|prepared| prepared.targets.iter().any(|prepared| prepared.target == *target && prepared.session == *session))
                || tasks.iter().any(|task| task.target == *target && matches!(task.request, Request::Player { session: target_session, heal: false, .. } if target_session == *session));
            if !harmful {
                continue;
            }
            let occurrence = format!(
                "{}:target:{}",
                proposal.occurrence.id().as_str(),
                hex(&target.placement_identity())
            );
            let dodge =
                vitals.dodge_source_attack(r, proposal.issuer, *target, *session, &occurrence);
            if let Some(prepared) = &mut prepared {
                for prepared in &mut prepared.targets {
                    if prepared.target == *target && prepared.session == *session {
                        prepared.dodge = Some(dodge);
                    }
                }
            }
            if dodge {
                cancelled.push((*target, *session));
            }
        }
        let mut result = ComposedOutcome {
            primary: None,
            branches: Vec::new(),
            qualification: "SOURCE_ALL_HP_BRANCHES;PROJECT_SNAPSHOT_PRIMARY_THEN_CALLBACK_ORDER;PROJECT_UNIFORM_DRAW;STRONGER_PZ_GATES;GLOBAL_UNVERIFIED;PRESENTATION_NETWORK_PENDING",
        };
        result
            .branches
            .try_reserve(tasks.len())
            .map_err(|_| AttackError::LedgerFull)?;
        let mut memo_result = result.clone();
        memo_result
            .branches
            .try_reserve(tasks.len())
            .map_err(|_| AttackError::LedgerFull)?;
        // Presentation ownership is prepared, never claimed network-delivered. Preallocate memo
        // target receipts before HP. Every later branch refusal is retained alongside earlier writes.
        let mut primary_memo = prepared.as_ref().map(|p| p.result.clone());
        if let (Some(p), Some(m)) = (&prepared, &mut primary_memo) {
            m.targets
                .try_reserve(p.targets.len())
                .map_err(|_| AttackError::LedgerFull)?;
        }
        if let (Some(primary), Some(prepared)) = (&source.primary, prepared) {
            let hit = generic
                .commit_prepared(r, vitals, primary, proposal, prepared, now, fence, stamp)?;
            if let Some(m) = &mut primary_memo {
                m.targets.extend(hit.targets.iter().cloned());
            }
            result.primary = Some(hit);
            memo_result.primary = primary_memo;
        }
        for Task {
            branch,
            target,
            request,
        } in tasks
        {
            let receipt = match request {
                Request::CreatureHeal { requests } => r
                    .commit_source_creature_heal_batch(source.content, &requests)
                    .map_err(|_| AttackError::MissingVitals)
                    .and_then(|v| {
                        v.first()
                            .copied()
                            .map(BranchReceipt::Creature)
                            .ok_or(AttackError::MissingVitals)
                    }),
                Request::CreatureDamage {
                    key,
                    amount,
                    occurrence,
                    binding,
                } => {
                    if amount == 0 {
                        Ok(BranchReceipt::Zero)
                    } else {
                        let receipt = r.borrow_exact_actor_commit_at_us(now.get()).commit_damage(
                            target,
                            OwnerDamageCommand {
                                target: key.as_bytes(),
                                occurrence: occurrence.as_bytes(),
                                binding: &binding,
                                damage: i64::from(amount),
                            },
                        );
                        if let Ok(hit) = &receipt
                            && hit.applied
                            && hit.health_after < hit.health_before
                        {
                            // Keep the actual issuer separate from any master's reward credit.
                            r.record_tibiadrome_source_hit(proposal.issuer, target);
                        }
                        receipt
                            .map(BranchReceipt::Creature)
                            .map_err(|_| AttackError::MissingVitals)
                    }
                }
                Request::Player {
                    session,
                    amount,
                    base_damage: _,
                    heal,
                    hazard_critical,
                    occurrence,
                } => {
                    if cancelled.contains(&(target, session)) {
                        Ok(BranchReceipt::Zero)
                    } else if heal {
                        vitals
                            .apply_source_player_heal(r, target, session, amount, &occurrence, now)
                            .map(BranchReceipt::PlayerHeal)
                            .ok_or(AttackError::MissingVitals)
                    } else if amount == 0 {
                        Ok(BranchReceipt::Zero)
                    } else {
                        let selected =
                            incoming
                                .iter_mut()
                                .find(|(actor, target_session, _, _, _)| {
                                    *actor == target && *target_session == session
                                });
                        let receipt = if let Some((_, _, base_damage, handled, identity)) = selected
                            && !*handled
                            && vitals
                                .source_hit_gate(
                                    r,
                                    target,
                                    session,
                                    amount,
                                    crate::player_lethal::PlayerHitKind::Mitigated,
                                    now,
                                )
                                .ok_or(AttackError::MissingVitals)?
                        {
                            *handled = true;
                            vitals.apply_source_incoming_hit(
                                r,
                                proposal.issuer,
                                target,
                                session,
                                amount,
                                *base_damage,
                                Some(*identity),
                                crate::player_lethal::PlayerHitKind::Mitigated,
                                &occurrence,
                                now,
                                None,
                                None,
                            )
                        } else {
                            vitals.apply_attack_damage(r, target, session, amount, &occurrence, now)
                        };
                        receipt
                            .ok_or(AttackError::MissingVitals)
                            .and_then(|receipt| {
                                if hazard_critical {
                                    r.record_hazard_critical(target, session, now.get())
                                        .map_err(|_| AttackError::StaleTarget)?;
                                }
                                Ok(BranchReceipt::PlayerDamage(receipt))
                            })
                    }
                }
            };
            memo_result.branches.push((branch, target, receipt.clone()));
            result.branches.push((branch, target, receipt));
        }
        let memo = Memo {
            actor: proposal.issuer,
            index: source.index,
            callback_stage: source.callback_stage,
            sequence,
            at: now,
            binding: proof,
            activation,
            result: memo_result,
        };
        if let Some(i) = old {
            self.memos[i] = memo
        } else {
            self.memos.push(memo)
        }
        Ok(result)
    }
}
impl ComposedSource {
    pub fn creature_key(&self) -> &str {
        &self.caster.key
    }
    pub fn omrafir_beam_stage(
        &self,
    ) -> Option<&crate::content::native_omrafir::QualifiedOmrafirBeamStage> {
        self.omrafir_stage.as_ref()
    }
    pub fn primary_source(&self) -> Option<&SpellSource> {
        self.primary.as_ref()
    }
    pub fn details(&self) -> &crate::content::ProjectV2AbilityDetails {
        &self.details
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn source_fingerprint(&self) -> [u8; 32] {
        self.fingerprint
    }
    pub fn cast_center(
        &self,
        from: crate::foundation::MovementLocalPosition,
        to: crate::foundation::MovementLocalPosition,
        facing: Option<Facing>,
    ) -> Result<crate::foundation::MovementLocalPosition, AttackError> {
        source_cast_center(
            self.details.area.as_ref(),
            self.details.needs_target,
            self.details.needs_direction,
            from,
            to,
            facing,
        )
    }
    pub fn target_tiles(
        &self,
        from: crate::foundation::MovementLocalPosition,
        to: crate::foundation::MovementLocalPosition,
        facing: Option<Facing>,
    ) -> Result<Vec<(i32, i32, i16)>, AttackError> {
        source_target_tiles(
            self.details.area.as_ref(),
            self.details.needs_target,
            self.details.needs_direction,
            from,
            to,
            facing,
        )
    }
    fn contains(
        &self,
        r: &ChannelRuntimeV1,
        target: ExactActorRef,
        tiles: &[(i32, i32, i16)],
        issuer: ExactActorRef,
    ) -> Result<bool, AttackError> {
        let a = r
            .read_actor_position(target)
            .map_err(|_| AttackError::StaleTarget)?;
        let b = r
            .read_actor_position(issuer)
            .map_err(|_| AttackError::StaleIssuer)?;
        Ok(a.context() == b.context()
            && tiles.contains(&(a.position().x, a.position().y, a.position().floor)))
    }
    fn tiles(
        &self,
        r: &ChannelRuntimeV1,
        p: &ProfileAbilityProposal,
        reader: &mut dyn ComposedWorldReader,
        stamp: RuntimeWorkStamp,
    ) -> Result<Vec<(i32, i32, i16)>, AttackError> {
        let from = r
            .read_actor_position(p.issuer)
            .map_err(|_| AttackError::StaleIssuer)?;
        let to = r
            .read_actor_position(p.target)
            .map_err(|_| AttackError::StaleTarget)?;
        let captured = match (&self.anchor, &self.primary) {
            (Some(anchor), Some(primary)) => Some(anchor.current_position(r, primary, p)?),
            _ => None,
        };
        let fp = if self
            .primary
            .as_ref()
            .is_some_and(SpellSource::uses_captured_directional_position)
        {
            from.position()
        } else {
            captured.unwrap_or(from.position())
        };
        let tp = captured.unwrap_or(to.position());
        if from.context() != to.context() || fp.floor != tp.floor {
            return Err(AttackError::OutOfRange);
        }
        if self.range != 0
            && (i64::from(tp.x) - i64::from(fp.x))
                .abs()
                .max((i64::from(tp.y) - i64::from(fp.y)).abs())
                > i64::from(self.range)
        {
            return Err(AttackError::OutOfRange);
        }
        let facing = if self.details.needs_direction {
            Some(
                reader
                    .current_facing(r, p.issuer, stamp)
                    .ok_or(AttackError::MissingCombatFacts)?,
            )
        } else {
            None
        };
        if self.details.area.is_none() {
            return Err(AttackError::UnsupportedShape);
        }
        let authored = self.target_tiles(fp, tp, facing)?;
        let mut tiles = Vec::new();
        for (x, y, floor) in authored {
            match reader.tile_allowed(r, p.issuer, x, y, floor, stamp) {
                None => return Err(AttackError::MissingCombatFacts),
                Some(false) => continue,
                Some(true) => tiles.push((x, y, floor)),
            }
        }
        Ok(tiles)
    }
}
impl Callback {
    pub fn filter(&self) -> &ProjectV2EffectAffects {
        &self.filter
    }
    fn draw(
        &self,
        root: &GameplayDecisionRoot,
        _parent: DecisionOccurrenceId,
        p: &ProfileAbilityProposal,
        target: ExactActorRef,
        branch: usize,
    ) -> Result<(u32, String), AttackError> {
        let occurrence = format!(
            "{}:callback:{branch}:{}",
            p.occurrence.id().as_str(),
            hex(&target.placement_identity())
        );
        let hash = Sha256::new()
            .chain_update(p.occurrence.id().as_str().as_bytes())
            .chain_update(occurrence.as_bytes())
            .finalize();
        let mut bytes = [0; 16];
        bytes.copy_from_slice(&hash[..16]);
        let id = DecisionOccurrenceId::from_bytes(bytes);
        let draw = deterministic_decision_u64(root, id, "source_callback_health", branch as u64)
            .map_err(|_| AttackError::InvalidPlan)?;
        let amount = u32::try_from(crate::spell::uniform_draw(
            draw,
            i64::from(self.minimum),
            i64::from(self.maximum),
        ))
        .map_err(|_| AttackError::NumericOverflow)?;
        Ok((amount, occurrence))
    }
}

fn damage_binding(occurrence: &str, fingerprint: &[u8; 32]) -> Result<Vec<u8>, AttackError> {
    let mut bytes = Vec::new();
    bytes
        .try_reserve(occurrence.len() + 33)
        .map_err(|_| AttackError::LedgerFull)?;
    bytes.extend_from_slice(occurrence.as_bytes());
    bytes.push(0);
    bytes.extend_from_slice(fingerprint);
    Ok(bytes)
}

pub const SOURCE_BODIES: &str =
    include_str!("../../../../../content/abilities/source-imports/composed-attacks.json");

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SourceBodies {
    cases: Vec<SourceCase>,
    // Keep the original JSON representation for the source fingerprint.
    abilities: BTreeMap<String, serde_json::Value>,
    #[serde(rename = "source_revision")]
    _revision: Option<String>,
    #[serde(rename = "sources")]
    _sources: Option<serde_json::Value>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct SourceCase {
    creature: String,
    entry: usize,
    ability: String,
    schedule: Option<serde_json::Value>,
}

static SOURCES: std::sync::LazyLock<Result<[SourceBodies; 2], serde_json::Error>> =
    std::sync::LazyLock::new(|| {
        Ok([
            serde_json::from_str(SOURCE_BODIES)?,
            serde_json::from_str(include_str!(
                "../../../../../content/abilities/source-imports/nibblemaw-wave.json"
            ))?,
        ])
    });

#[test]
fn composed_cases_resolve_to_source_bodies() -> Result<(), &'static serde_json::Error> {
    for source in SOURCES.as_ref()? {
        assert!(!source.cases.is_empty());
        for case in &source.cases {
            let body = &source.abilities[&case.ability];
            assert!(body["callbacks"].is_array());
            assert!(body["profiles"].is_array());
            assert!(body["records"].is_array());
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "callback_stage_composed_tests.rs"]
mod callback_stage_composed_tests;

#[cfg(test)]
mod tests {
    use super::*;

    // The test loads an authored fixture from the committed repository.
    #[allow(clippy::expect_used)]
    #[test]
    fn nibblemaw_wave_loads_crystal_schedule_and_directional_area()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::content::native_gameplay::CreatureProfilesDocument;
        use crate::foundation::MovementLocalPosition;

        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(|| -> Result<(), String> {
                let bytes = std::fs::read(concat!(
                    env!("CARGO_MANIFEST_DIR"),
                    "/../../../content/creatures/definitions/spell-native-profiles.json"
                ))
                .expect("native creature profile bytes");
                let loaded: CreatureProfilesDocument =
                    serde_json::from_slice(&bytes).expect("native creature profiles");
                let nibblemaw = loaded
                    .records
                    .iter()
                    .find(|record| record.profile.target.key == "oteryn:creature.nibblemaw")
                    .expect("Nibblemaw");
                let definitions = nibblemaw
                    .attack_definitions
                    .as_ref()
                    .expect("attack closure");
                let source = ComposedSource::from_native_parts(
                    &nibblemaw.profile.target,
                    2,
                    &definitions.records,
                    &definitions.profiles,
                    [1; 32],
                )
                .expect("composed Nibblemaw Wave");
                let primary = source.primary_source().expect("earth damage");
                assert_eq!(
                    (primary.minimum, primary.maximum, primary.element.as_deref()),
                    (152, 352, Some("earth"))
                );
                let Some(crate::content::ProjectV2AuthoringProfileData::Behavior(behavior)) =
                    nibblemaw.behavior.as_ref().map(|profile| &profile.data)
                else {
                    return Err("missing Nibblemaw behavior".into());
                };
                assert_eq!(
                    (
                        behavior.attacks[2].interval_ms,
                        behavior.attacks[2].chance_ppm
                    ),
                    (2000, 200_000)
                );
                let from = MovementLocalPosition {
                    x: 100,
                    y: 100,
                    floor: 7,
                };
                // Crystal spells.cpp:1311-1313 anchors needDirection one step ahead.
                assert_eq!(
                    source.cast_center(from, from, Some(Facing::North)),
                    Ok(MovementLocalPosition { y: 99, ..from }),
                );
                let mut north = source
                    .target_tiles(from, from, Some(Facing::North))
                    .expect("north wave");
                north.sort_unstable();
                assert_eq!(
                    north,
                    vec![
                        (99, 95, 7),
                        (99, 96, 7),
                        (99, 97, 7),
                        (100, 95, 7),
                        (100, 96, 7),
                        (100, 97, 7),
                        (100, 98, 7),
                        (100, 99, 7),
                        (101, 95, 7),
                        (101, 96, 7),
                        (101, 97, 7),
                    ]
                );
                let mut east = source
                    .target_tiles(from, from, Some(Facing::East))
                    .expect("east wave");
                east.sort_unstable();
                let mut rotated: Vec<_> = north.iter().map(|&(x, y, z)| (200 - y, x, z)).collect();
                rotated.sort_unstable();
                assert_eq!(east, rotated);
                assert_eq!(
                    SpellSource::from_native(
                        &nibblemaw.profile.target,
                        2,
                        &definitions.records,
                        &definitions.profiles,
                        [1; 32]
                    )
                    .err(),
                    Some(AttackError::UnsupportedShape)
                );
                let mut legacy_profiles = definitions.profiles.clone();
                let legacy_ability = legacy_profiles
                    .iter_mut()
                    .find(|profile| profile.target == source.ability)
                    .expect("wave ability");
                let Data::Ability(legacy_ability) = &mut legacy_ability.data else {
                    return Err("missing legacy ability".into());
                };
                legacy_ability
                    .details
                    .as_mut()
                    .expect("ability details")
                    .area = Some(ProjectV2AbilityArea::Beam {
                    length_tiles: 5,
                    spread_tiles: 5,
                });
                assert!(
                    SpellSource::from_native(
                        &nibblemaw.profile.target,
                        2,
                        &definitions.records,
                        &legacy_profiles,
                        [1; 32],
                    )
                    .is_ok()
                );
                Ok(())
            })?
            .join()
            .map_err(|_| "wave test thread panicked")??;
        Ok(())
    }
}
