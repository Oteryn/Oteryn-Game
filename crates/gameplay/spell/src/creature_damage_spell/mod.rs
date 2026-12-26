//! Existing CREATURE-AI-0 proposal → current Channel HP/condition owner. No new schedule/RNG owner.
use std::collections::BTreeMap;
mod activity_time;
pub mod composed;
pub mod native_event;
use crate::content::{
    EffectFamilyDocument, ProjectReferenceRecord, ProjectV2AbilityArea, ProjectV2AbilityEffect,
    ProjectV2AbilityKind, ProjectV2AuthoringProfile, ProjectV2AuthoringProfileData as Data,
    ProjectV2DefinitionRef as Ref, ProjectV2Family, ProjectV2FormulaAuthoring, ProjectV2Magnitude,
};
use crate::creature_auto_attack::ProfileAbilityProposal;
use crate::creature_auto_attack::{
    AttackError, CurrentConditionPolicy, DAMAGE_MULTIPLIER_SCALE,
    monster_reference_level_damage_multiplier,
};
use crate::creature_damage_spell_delayed as delayed;
use crate::foundation::owner_timer::SemanticTimeMicros;
use crate::foundation::{
    ApplicationFacts, AttributeModifier, AttributeModifiers, ConditionDefinition, ConditionValues,
};
use crate::foundation::{
    ChannelRuntimeV1, ExactActorRef, GameSessionId, RuntimeWorkStamp, ScopeRuntimeFence,
};
use crate::player_lethal::{PlayerDamageReceipt, PlayerLethalVitals, PlayerManaDrainReceipt};
pub use composed::{
    ComposedOutcome, ComposedOwner, ComposedSource, ComposedWorldReader, CreatureCombatFacts,
};
use oteryn_gameplay_content::content::creature_attack_geometry::{self as geometry, Facing};
use oteryn_gameplay_foundation::foundation::profile_schedule::ScheduleList;
use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, deterministic_decision_u64,
};
use sha2::{Digest, Sha256};
/// Captured source VARIANT_POSITION. This token supplies geometry only; every
/// application still validates the actual current issuer, owner and map facts.
#[derive(Debug, Clone)]
pub struct SourcePositionAnchor {
    captured_target: Option<ExactActorRef>,
    parent_occurrence: String,
    issuer: ExactActorRef,
    context: crate::foundation::MovementPositionContext,
    position: crate::foundation::MovementLocalPosition,
    content: [u8; 32],
    fingerprint: [u8; 32],
}
impl SourcePositionAnchor {
    pub fn capture(
        runtime: &ChannelRuntimeV1,
        source: &SpellSource,
        proposal: &ProfileAbilityProposal,
    ) -> Result<Self, AttackError> {
        runtime.owner_fence().map_err(|_| AttackError::StaleOwner)?;
        if runtime.content_pin().server_artifact_digest() != source.content_digest {
            return Err(AttackError::ContentChanged);
        }
        if !runtime.matches_live_creature_identity(proposal.issuer, source.creature_key.as_bytes())
        {
            return Err(AttackError::StaleIssuer);
        }
        let snapshot = runtime
            .read_actor_position(proposal.issuer)
            .map_err(|_| AttackError::StaleIssuer)?;
        Ok(Self {
            captured_target: None,
            parent_occurrence: proposal.occurrence.id().as_str().to_owned(),
            issuer: proposal.issuer,
            context: snapshot.context(),
            position: snapshot.position(),
            content: source.content_digest,
            fingerprint: source.fingerprint,
        })
    }
    /// Source VARIANT_NUMBER retains the exact target ID, resolving its current
    /// position when the delayed Combat executes.
    pub fn capture_target_variant(
        runtime: &ChannelRuntimeV1,
        source: &SpellSource,
        proposal: &ProfileAbilityProposal,
    ) -> Result<Self, AttackError> {
        let mut anchor = Self::capture(runtime, source, proposal)?;
        let target = runtime
            .read_actor_position(proposal.target)
            .map_err(|_| AttackError::StaleTarget)?;
        if target.context() != anchor.context {
            return Err(AttackError::OutOfRange);
        }
        anchor.captured_target = Some(proposal.target);
        Ok(anchor)
    }
    /// Crystal's direction-only InstantSpell saves the position one tile ahead
    /// in the Lua variant. The callback later rotates from the current caster.
    pub fn capture_directional_variant(
        runtime: &ChannelRuntimeV1,
        source: &SpellSource,
        proposal: &ProfileAbilityProposal,
    ) -> Result<Self, AttackError> {
        if !source.uses_captured_directional_position() {
            return Err(AttackError::InvalidSource);
        }
        let mut anchor = Self::capture(runtime, source, proposal)?;
        use crate::foundation::MovementFacing;
        let facing = runtime
            .read_actor_position(proposal.issuer)
            .map_err(|_| AttackError::StaleIssuer)?
            .facing()
            .ok_or(AttackError::MissingCombatFacts)?;
        let facing = match facing {
            MovementFacing::North => Facing::North,
            MovementFacing::East => Facing::East,
            MovementFacing::South => Facing::South,
            MovementFacing::West => Facing::West,
        };
        let (x, y) = geometry::step(facing);
        anchor.position.x = anchor
            .position
            .x
            .checked_add(x)
            .ok_or(AttackError::NumericOverflow)?;
        anchor.position.y = anchor
            .position
            .y
            .checked_add(y)
            .ok_or(AttackError::NumericOverflow)?;
        Ok(anchor)
    }
    /// Read the saved geometry only while its exact source cast remains current.
    pub fn current_position(
        &self,
        runtime: &ChannelRuntimeV1,
        source: &SpellSource,
        proposal: &ProfileAbilityProposal,
    ) -> Result<crate::foundation::MovementLocalPosition, AttackError> {
        let current = runtime
            .read_actor_position(proposal.issuer)
            .map_err(|_| AttackError::StaleIssuer)?;
        let occurrence = proposal.occurrence.id().as_str();
        let child_prefix = format!("callback:{}:stage:", self.parent_occurrence);
        let same_cast = occurrence == self.parent_occurrence
            || occurrence
                .strip_prefix(&child_prefix)
                .is_some_and(|stage| stage.parse::<u8>().is_ok_and(|stage| stage < 3));
        if !same_cast
            || self.issuer != proposal.issuer
            || self.context != current.context()
            || self.content != source.content_digest
            || self.fingerprint != source.fingerprint
            || runtime.content_pin().server_artifact_digest() != self.content
        {
            return Err(AttackError::ContentChanged);
        }
        if let Some(target) = self.captured_target {
            if proposal.target != target {
                return Err(AttackError::StaleTarget);
            }
            let target = runtime
                .read_actor_position(target)
                .map_err(|_| AttackError::StaleTarget)?;
            if target.context() != self.context {
                return Err(AttackError::OutOfRange);
            }
            let position = target.position();
            // Crystal plagirath_bog.lua:39: the saved target must remain strictly
            // within twenty tiles of the CURRENT caster when the event executes.
            if source.creature_key == "oteryn:creature.plagirath"
                && (i64::from(position.x) - i64::from(current.position().x))
                    .abs()
                    .max((i64::from(position.y) - i64::from(current.position().y)).abs())
                    .max((i64::from(position.floor) - i64::from(current.position().floor)).abs())
                    >= 20
            {
                return Err(AttackError::OutOfRange);
            }
            Ok(position)
        } else {
            if source.uses_captured_directional_position()
                && self.position.floor != current.position().floor
            {
                return Err(AttackError::OutOfRange);
            }
            Ok(self.position)
        }
    }
}
#[derive(Debug, Clone)]
pub struct SpellSource {
    pub list: ScheduleList,
    pub creature_key: String,
    pub ability: Ref,
    pub entry_index: usize,
    pub minimum: u32,
    pub maximum: u32,
    /// Creature-owned cap for the observed MRL approximation.
    pub reference_level: Option<u32>,
    pub reference_level_overrides: Vec<crate::content::ProjectV2ReferenceLevelOverride>,
    pub critical: Option<crate::source_critical_baseline::SourceCriticalBaseline>,
    pub conditions: Vec<ConditionDefinition>,
    pub appearances: Vec<crate::content::ProjectV2InlineEffect>,
    pub appearance_cast: bool,
    pub formula_revision: Option<String>,
    pub fingerprint: [u8; 32],
    pub content_digest: [u8; 32],
    pub element: Option<String>,
    pub armor: bool,
    pub range: u16,
    pub magnitude: Option<ProjectV2Magnitude>,
    pub area: Option<ProjectV2AbilityArea>,
    pub chain: Option<crate::content::ProjectV2Chain>,
    pub presentation: Option<Box<crate::content::ProjectV2AbilityDetails>>,
    pub source_none_correction: bool,
    pub dispel_invisible: bool,
    pub variants: Vec<Result<SpellSource, AttackError>>,
    pub variant_child: Option<Ref>,
    pub windup: Option<Box<crate::content::ProjectV2AbilityDetails>>,
    pub needs_target: bool,
    pub needs_direction: bool,
}
fn source_cast_center(
    area: Option<&ProjectV2AbilityArea>,
    needs_target: bool,
    needs_direction: bool,
    from: crate::foundation::MovementLocalPosition,
    to: crate::foundation::MovementLocalPosition,
    facing: Option<Facing>,
) -> Result<crate::foundation::MovementLocalPosition, AttackError> {
    if from.floor != to.floor {
        return Err(AttackError::OutOfRange);
    }
    if area.is_none() || needs_target {
        return Ok(to);
    }
    if needs_direction {
        let (x, y) = geometry::step(facing.ok_or(AttackError::MissingCombatFacts)?);
        return Ok(crate::foundation::MovementLocalPosition {
            x: from.x.checked_add(x).ok_or(AttackError::NumericOverflow)?,
            y: from.y.checked_add(y).ok_or(AttackError::NumericOverflow)?,
            floor: from.floor,
        });
    }
    Ok(from)
}
fn source_target_tiles(
    area: Option<&ProjectV2AbilityArea>,
    needs_target: bool,
    needs_direction: bool,
    from: crate::foundation::MovementLocalPosition,
    to: crate::foundation::MovementLocalPosition,
    facing: Option<Facing>,
) -> Result<Vec<(i32, i32, i16)>, AttackError> {
    let center = source_cast_center(area, needs_target, needs_direction, from, to, facing)?;
    let Some(area) = area else {
        return Ok(vec![(center.x, center.y, center.floor)]);
    };
    let diagonal =
        matches!(area,ProjectV2AbilityArea::Matrix { diagonal,.. } if !diagonal.is_empty());
    let direction = geometry::direction(
        i64::from(center.x) - i64::from(from.x),
        i64::from(center.y) - i64::from(from.y),
        diagonal,
    );
    geometry::offsets(area, direction)
        .map_err(|_| AttackError::UnsupportedShape)?
        .into_iter()
        .map(|(x, y)| {
            Ok((
                center
                    .x
                    .checked_add(x)
                    .ok_or(AttackError::NumericOverflow)?,
                center
                    .y
                    .checked_add(y)
                    .ok_or(AttackError::NumericOverflow)?,
                center.floor,
            ))
        })
        .collect()
}
impl SpellSource {
    pub fn uses_captured_directional_position(&self) -> bool {
        self.ability.key == crate::content::native_monster_callbacks::CANDY_HORROR_WAVE
    }
    /// Source cast center shared by tile admission and the damage owner.
    /// Crystal CombatSpell::castSpell selects the target, next facing tile, or caster.
    pub fn cast_center(
        &self,
        from: crate::foundation::MovementLocalPosition,
        to: crate::foundation::MovementLocalPosition,
        facing: Option<Facing>,
    ) -> Result<crate::foundation::MovementLocalPosition, AttackError> {
        source_cast_center(
            self.area.as_ref(),
            self.needs_target,
            self.needs_direction,
            from,
            to,
            facing,
        )
    }
    /// Authored tiles before independently current collision, sight and PZ admission.
    /// Reuses the existing area geometry owner for every admitted creature.
    pub fn target_tiles(
        &self,
        from: crate::foundation::MovementLocalPosition,
        to: crate::foundation::MovementLocalPosition,
        facing: Option<Facing>,
    ) -> Result<Vec<(i32, i32, i16)>, AttackError> {
        source_target_tiles(
            self.area.as_ref(),
            self.needs_target,
            self.needs_direction,
            from,
            to,
            facing,
        )
    }

    /// Select the existing source variant once for this parent occurrence. The same
    /// child supplies dispatch geometry and the effect owner; this is not a new draw stream.
    pub fn selected_variant(
        &self,
        proposal: &ProfileAbilityProposal,
    ) -> Result<Option<(usize, &Self)>, AttackError> {
        if self.variants.is_empty() {
            return Ok(None);
        }
        if proposal.ability != self.ability
            || proposal.entry_index != self.entry_index
            || proposal.list != self.list
        {
            return Err(AttackError::InvalidSource);
        }
        let root = GameplayDecisionRoot::from_bytes(self.content_digest);
        let digest = Sha256::new()
            .chain_update(b"oteryn:creature-source-variant:v1")
            .chain_update(proposal.occurrence.id().as_str().as_bytes())
            .finalize();
        let mut id = [0; 16];
        id.copy_from_slice(&digest[..16]);
        let decision = deterministic_decision_u64(
            &root,
            DecisionOccurrenceId::from_bytes(id),
            "source_variant_once_per_cast",
            self.entry_index as u64,
        )
        .map_err(|_| AttackError::InvalidPlan)?;
        let selected = usize::try_from(oteryn_gameplay_domain::domain::uniform_draw::uniform_draw(
            decision,
            0,
            (self.variants.len() - 1) as i64,
        ))
        .map_err(|_| AttackError::InvalidPlan)?;
        match self
            .variants
            .get(selected)
            .ok_or(AttackError::InvalidPlan)?
        {
            Ok(child) => Ok(Some((selected, child))),
            Err(error) => Err(*error),
        }
    }

    pub fn from_native(
        creature: &Ref,
        index: usize,
        records: &[ProjectReferenceRecord],
        profiles: &[ProjectV2AuthoringProfile],
        content_digest: [u8; 32],
    ) -> Result<Self, AttackError> {
        let mut source = Self::from_native_branch(
            creature,
            index,
            records,
            profiles,
            content_digest,
            None,
            None,
            ScheduleList::Attack,
        )?;
        if source.creature_key == "oteryn:creature.dark_torturer"
            && source.ability.key == "oteryn:ability.spell.dark_torturer_skill_reducer"
            && source.ability.revision == "definition-r1"
        {
            source.add_dark_torturer_cone_variants()?;
        }
        Ok(source)
    }

    fn add_dark_torturer_cone_variants(&mut self) -> Result<(), AttackError> {
        let Some(presentation) = self.presentation.as_ref() else {
            return Err(AttackError::UnsupportedShape);
        };
        let [ProjectV2AbilityEffect::Inline(effect)] = presentation.effects.as_slice() else {
            return Err(AttackError::UnsupportedShape);
        };
        if !self.needs_direction
            || self.needs_target
            || !matches!(self.area, Some(ProjectV2AbilityArea::Matrix { .. }))
            || self.windup.is_some()
            || self.chain.is_some()
            || !self.variants.is_empty()
            || !self.conditions.is_empty()
            || !matches!(
                effect.operation,
                crate::content::ProjectV2InlineEffectOperation::PresentationOnly
            )
            || effect
                .presentation
                .as_ref()
                .and_then(|cue| cue.impact_asset_binding.as_deref())
                != Some("canary.appearance:effect/sound_purple")
        {
            return Err(AttackError::UnsupportedShape);
        }

        // TibiaWiki Dark Torturer (2026-06-16): Great Musical Wave reduces
        // shielding by 60–95% for about four seconds. Crystal 201189f8 provides
        // the cone and cue, but its Lua uses the unregistered SKILL_DEFENSEPERCENT.
        const DURATION_MS: u32 = 4_000;
        const MIN_PERCENT: i32 = 5;
        const MAX_PERCENT: i32 = 40;
        let condition_key = format!("{}.defence", effect.key);
        let mut variants = Vec::new();
        for percent in MIN_PERCENT..=MAX_PERCENT {
            let mut child = self.clone();
            let mut identity = self.ability.clone();
            identity.key = format!("{}.variant-{percent}", identity.key);
            child.conditions.push(
                ConditionDefinition::new(
                    &condition_key,
                    1,
                    ConditionValues::SourceAttributes {
                        modifiers: AttributeModifiers {
                            shielding: Some(AttributeModifier::PercentOfBase(percent)),
                            ..AttributeModifiers::default()
                        },
                        duration_ms: DURATION_MS,
                    },
                )
                .ok_or(AttackError::InvalidSource)?,
            );
            child.variant_child = Some(identity);
            variants.push(Ok(child));
        }
        self.fingerprint = Sha256::new()
            .chain_update(self.fingerprint)
            .chain_update(b"dark_torturer_shielding_percent_v2")
            .chain_update(MIN_PERCENT.to_be_bytes())
            .chain_update(MAX_PERCENT.to_be_bytes())
            .chain_update(DURATION_MS.to_be_bytes())
            .finalize()
            .into();
        self.variants = variants;
        Ok(())
    }
    /// Appearance-only defense retains its native schedule and source body; it mutates
    /// the existing physical creature condition owner rather than a player roster.
    pub fn from_native_appearance_defense(
        creature: &Ref,
        index: usize,
        records: &[ProjectReferenceRecord],
        profiles: &[ProjectV2AuthoringProfile],
        digest: [u8; 32],
    ) -> Result<Self, AttackError> {
        let source = Self::from_native_branch(
            creature,
            index,
            records,
            profiles,
            digest,
            None,
            None,
            ScheduleList::Defence,
        )?;
        if source.appearances.len() != 1
            || !source.conditions.is_empty()
            || source.minimum != 0
            || source.maximum != 0
            || source.needs_direction
            || source.range != 0
        {
            return Err(AttackError::UnsupportedShape);
        }
        Ok(source)
    }
    pub fn has_appearance_area(&self) -> bool {
        !self.appearances.is_empty() && self.area.is_some()
    }
    pub fn current_appearance_conditions(
        &self,
        runtime: &ChannelRuntimeV1,
        content: &crate::content::native_gameplay::NativeGameplayState,
    ) -> Result<Vec<ConditionDefinition>, AttackError> {
        if self.content_digest != content.source_digest()
            || runtime.content_pin().server_artifact_digest() != self.content_digest
        {
            return Err(AttackError::ContentChanged);
        }
        self.appearances
            .iter()
            .map(|effect| {
                crate::creature_appearance_content::lower_current_appearance(
                    runtime, content, effect,
                )
                .map_err(|_| AttackError::InvalidSource)
            })
            .collect()
    }
    /// Private selected source Defense extension, preserving the native parent list.
    /// Its exact31 child source bodies must match, not merely the generic leaf type.
    pub fn from_native_defense(
        creature: &Ref,
        index: usize,
        records: &[ProjectReferenceRecord],
        profiles: &[ProjectV2AuthoringProfile],
        content_digest: [u8; 32],
    ) -> Result<Self, AttackError> {
        if index != 1
            || !matches!(
                creature.key.as_str(),
                "oteryn:creature.the_sinister_hermit" | "oteryn:creature.the_sinister_hermit_dirty"
            )
        {
            return Err(AttackError::UnsupportedShape);
        }
        let expected: Vec<ProjectV2AuthoringProfile> =
            serde_json::from_str(DEFENSE_VARIANT_SOURCE_BODY)
                .map_err(|_| AttackError::InvalidSource)?;
        for source in &expected {
            let actual = profiles
                .iter()
                .find(|p| p.target == source.target)
                .ok_or(AttackError::InvalidSource)?;
            if actual != source {
                return Err(AttackError::InvalidSource);
            }
        }
        let prepared = Self::from_native_branch(
            creature,
            index,
            records,
            profiles,
            content_digest,
            None,
            None,
            ScheduleList::Defence,
        )?;
        if prepared.ability.key != "oteryn:ability.spell.shock_head_skill_reducer_2"
            || prepared.variants.len() != 31
            || prepared.variants.iter().any(|c| c.is_err())
        {
            return Err(AttackError::InvalidSource);
        }
        Ok(prepared)
    }
    /// Private composed-owner seam. The full parent remains bound to its Creature and
    /// native record; this does not qualify a whole multi-effect spell by its primary.
    fn from_native_executable(
        creature: &Ref,
        index: usize,
        records: &[ProjectReferenceRecord],
        profiles: &[ProjectV2AuthoringProfile],
        content_digest: [u8; 32],
        executable_index: usize,
    ) -> Result<Self, AttackError> {
        Self::from_native_branch(
            creature,
            index,
            records,
            profiles,
            content_digest,
            None,
            Some(executable_index),
            ScheduleList::Attack,
        )
    }
    // Keep from_native_branch source/owner ABI explicit: exact actor/source binding, occurrence, immutable definition and separately owned runtime/policy facts must not be conflated.
    #[allow(clippy::too_many_arguments)]
    fn from_native_branch(
        creature: &Ref,
        index: usize,
        records: &[ProjectReferenceRecord],
        profiles: &[ProjectV2AuthoringProfile],
        content_digest: [u8; 32],
        branch: Option<usize>,
        executable_index: Option<usize>,
        list: ScheduleList,
    ) -> Result<Self, AttackError> {
        let mut map = BTreeMap::new();
        for p in profiles {
            if map.insert(p.target.clone(), &p.data).is_some() {
                return Err(AttackError::InvalidSource);
            }
        }
        if creature.family != ProjectV2Family::Creature {
            return Err(AttackError::InvalidSource);
        }
        let record=records.iter().find(|r| matches!(r,ProjectReferenceRecord::Creature{identity,..} if identity.key==creature.key && identity.revision==creature.revision)).ok_or(AttackError::InvalidSource)?;
        let ProjectReferenceRecord::Creature { behavior, .. } = record else {
            unreachable!()
        };
        let bref = Ref {
            family: ProjectV2Family::Behavior,
            key: behavior.key.clone(),
            revision: behavior.revision.clone(),
        };
        let Some(Data::Behavior(b)) = map.get(&bref).copied() else {
            return Err(AttackError::InvalidSource);
        };
        let entries = match list {
            ScheduleList::Attack => {
                if index >= 16 || b.attacks.len() > 16 {
                    return Err(AttackError::InvalidSource);
                };
                &b.attacks
            }
            ScheduleList::Defence => {
                if index >= 8 || b.defenses.len() > 8 {
                    return Err(AttackError::InvalidSource);
                };
                &b.defenses
            }
        };
        let e = entries.get(index).ok_or(AttackError::InvalidSource)?;
        let Some(Data::Ability(parent)) = map.get(&e.ability).copied() else {
            return Err(AttackError::InvalidSource);
        };
        let parent_details = parent
            .details
            .as_deref()
            .ok_or(AttackError::InvalidSource)?;
        let expected = match e.ability.key.as_str() {
            "oteryn:ability.spell.barbarian_brutetamer_skill_reducer" => 10,
            "oteryn:ability.spell.betrayed_wraith_skill_reducer" => 20,
            "oteryn:ability.spell.cliff_strider_skill_reducer" => 31,
            "oteryn:ability.spell.deepling_spellsinger_skill_reducer" => 31,
            "oteryn:ability.spell.demon_outcast_skill_reducer" => 6,
            "oteryn:ability.spell.diabolic_imp_skill_reducer" => 16,
            "oteryn:ability.spell.dreadbeast_skill_reducer" => 11,
            "oteryn:ability.spell.enslaved_dwarf_skill_reducer_2" => 41,
            "oteryn:ability.spell.feversleep_skill_reducer" => 26,
            "oteryn:ability.spell.glooth_fairy_skill_reducer" => 21,
            "oteryn:ability.spell.hirintror_skill_reducer" => 21,
            "oteryn:ability.spell.ice_golem_skill_reducer" => 21,
            "oteryn:ability.spell.lord_azaram_wave" => 2,
            "oteryn:ability.spell.pirate_corsair_skill_reducer" => 31,
            "oteryn:ability.spell.shock_head_skill_reducer_2" => 31,
            "oteryn:ability.spell.silencer_skill_reducer" => 31,
            "oteryn:ability.spell.stampor_skill_reducer" => 26,
            "oteryn:ability.spell.timira_explosion" => 2,
            "oteryn:ability.spell.timira_fire_ring" => 3,
            "oteryn:ability.spell.tyrn_skill_reducer" => 16,
            "oteryn:ability.spell.undead_dragon_curse" => 2,
            "oteryn:ability.spell.warlock_skill_reducer" => 11,
            "oteryn:ability.spell.werewolf_skill_reducer" => 21,
            "oteryn:ability.spell.white_weretiger_ice_ring" => 3,
            _ => 0,
        };
        if !parent_details.variants.is_empty() {
            if expected == 0
                || parent_details.variants.len() != expected
                || parent_details.kind != ProjectV2AbilityKind::Spell
                || parent_details.windup.is_some()
                || parent_details.encounter.is_some()
                || parent_details.chain.is_some()
                || !parent_details.effects.is_empty()
            {
                return Err(AttackError::UnsupportedShape);
            }
            for (i, child) in parent_details.variants.iter().enumerate() {
                if child.family!=ProjectV2Family::Ability||child.revision!=e.ability.revision
                    ||child.key!=format!("{}.variant-{}",e.ability.key,i+1)
                    ||!records.iter().any(|r|matches!(r,ProjectReferenceRecord::Ability{identity,..}if identity.family=="Ability"&&identity.key==child.key&&identity.revision==child.revision))
                    ||!matches!(map.get(child).copied(),Some(Data::Ability(_))){return Err(AttackError::InvalidSource)}
            }
            if branch.is_none() {
                let mut branches = Vec::new();
                for i in 0..expected {
                    let prepared = Self::from_native_branch(
                        creature,
                        index,
                        records,
                        profiles,
                        content_digest,
                        Some(i),
                        None,
                        list,
                    );
                    if let Err(error) = &prepared
                        && *error != AttackError::UnsupportedShape
                    {
                        return Err(*error);
                    }
                    branches.push(prepared);
                }
                let mut host = branches
                    .iter()
                    .find_map(|r| r.as_ref().ok())
                    .cloned()
                    .ok_or(AttackError::UnsupportedShape)?;
                let child_profiles = parent_details
                    .variants
                    .iter()
                    .map(|r| map.get(r).copied())
                    .collect::<Vec<_>>();
                host.fingerprint = Sha256::digest(
                    serde_json::to_vec(&(
                        creature,
                        list == ScheduleList::Defence,
                        index,
                        e,
                        parent,
                        child_profiles,
                        content_digest,
                        "SOURCE_UNIFORM_ONCE_PER_PARENT_CAST_PROJECT_DETERMINISTIC_RNG",
                    ))
                    .map_err(|_| AttackError::InvalidSource)?,
                )
                .into();
                host.range = e.range_tiles.unwrap_or(parent_details.range_tiles);
                host.variant_child = None;
                host.variants = branches;
                return Ok(host);
            }
        } else if branch.is_some() {
            return Err(AttackError::InvalidSource);
        }
        let selected = match branch {
            Some(i) => parent_details
                .variants
                .get(i)
                .ok_or(AttackError::InvalidSource)?,
            None => &e.ability,
        };
        let Some(Data::Ability(a)) = map.get(selected).copied() else {
            return Err(AttackError::InvalidSource);
        };
        let d = a.details.as_deref().ok_or(AttackError::InvalidSource)?;
        if d.kind != ProjectV2AbilityKind::Spell || !d.variants.is_empty() || d.encounter.is_some()
        {
            return Err(AttackError::UnsupportedShape);
        }
        let windup = if let Some(w) = &d.windup {
            if e.ability.key != "oteryn:ability.spell.soulwars_fear"
                || !matches!(
                    creature.key.as_str(),
                    "oteryn:creature.bony_sea_devil"
                        | "oteryn:creature.goshnar_s_megalomania_green"
                        | "oteryn:creature.goshnar_s_megalomania_purple"
                        | "oteryn:creature.goshnar_s_spite"
                        | "oteryn:creature.hazardous_phantom"
                        | "oteryn:creature.turbulent_elemental"
                )
                || w.delay_ms != 2000
                || w.caster_asset_binding.as_str() != "canary.appearance:effect/ghost_smoke"
                || !d.needs_target
                || d.needs_direction
                || d.area.is_some()
                || d.chain.is_some()
                || d.effects.len() != 1
                || !matches!(&d.effects[0],ProjectV2AbilityEffect::Inline(e) if matches!(&e.operation,crate::content::ProjectV2InlineEffectOperation::Condition{duration_ms:Some(3000),condition} if condition.condition_type=="feared"))
            {
                return Err(AttackError::UnsupportedShape);
            }
            Some(Box::new(d.clone()))
        } else {
            None
        };
        if d.chain.as_ref().is_some_and(|c| {
            c.backtracking || c.max_targets == 0 || c.max_targets > 63 || d.area.is_some()
        }) {
            return Err(AttackError::UnsupportedShape);
        }
        let mut executable = Vec::new();
        let mut conditions = Vec::new();
        let mut appearances = Vec::new();
        let mut presentation_only = false;
        let dispel_invisible = e.ability.key == "oteryn:ability.spell.djinn_cancel_invisibility"
            && matches!(
                creature.key.as_str(),
                "oteryn:creature.blue_djinn" | "oteryn:creature.green_djinn"
            )
            && d.variants.is_empty()
            && d.windup.is_none()
            && d.encounter.is_none()
            && !d.needs_target
            && !d.needs_direction
            && d.range_tiles == 0
            && d.chain.is_none()
            && d.area
                == Some(ProjectV2AbilityArea::Matrix {
                    north: vec![
                        "..xxx..".into(),
                        ".xxxxx.".into(),
                        "xxxxxxx".into(),
                        "xxxCxxx".into(),
                        "xxxxxxx".into(),
                        ".xxxxx.".into(),
                        "..xxx..".into(),
                    ],
                    diagonal: Vec::new(),
                })
            && d.effects.len() == 1
            && matches!(&d.effects[0],ProjectV2AbilityEffect::Inline(inline) if matches!(&inline.operation,crate::content::ProjectV2InlineEffectOperation::RemoveCondition{condition} if condition=="invisible") && inline.presentation.is_none());
        for effect in &d.effects {
            match effect {
                ProjectV2AbilityEffect::Executable(r) => executable.push(r),
                ProjectV2AbilityEffect::Inline(inline) => {
                    if dispel_invisible {
                        continue;
                    }
                    if matches!(
                        inline.operation,
                        crate::content::ProjectV2InlineEffectOperation::PresentationOnly
                    ) {
                        presentation_only = true;
                        continue;
                    }
                    if matches!(
                        inline.operation,
                        crate::content::ProjectV2InlineEffectOperation::AppearanceTransform { .. }
                    ) {
                        if d.effects.len() != 1
                            || d.chain.is_some()
                            || d.windup.is_some()
                            || !d.variants.is_empty()
                        {
                            return Err(AttackError::UnsupportedShape);
                        }
                        appearances.push(inline.as_ref().clone());
                        continue;
                    }
                    let revision = e
                        .ability
                        .revision
                        .strip_prefix("definition-r")
                        .and_then(|r| r.parse::<u32>().ok())
                        .filter(|r| *r > 0)
                        .ok_or(AttackError::InvalidSource)?;
                    let resolved_formula = match &inline.operation {
                        crate::content::ProjectV2InlineEffectOperation::Condition {
                            condition,
                            ..
                        } => match &condition.speed_formula {
                            Some(reference) => {
                                let Some(Data::Formula(formula)) = map.get(reference).copied()
                                else {
                                    return Err(AttackError::InvalidSource);
                                };
                                Some((reference, formula))
                            }
                            None => None,
                        },
                        _ => None,
                    };
                    let definition = crate::creature_condition_content::lower_condition_definition(
                        inline,
                        revision,
                        resolved_formula,
                    )
                    .map_err(|_| AttackError::UnsupportedShape)?;
                    conditions.push(definition);
                }
            }
        }
        if d.chain.is_some() && !conditions.is_empty() {
            return Err(AttackError::UnsupportedShape);
        }
        if executable.is_empty()
            && (!conditions.is_empty()
                || !appearances.is_empty()
                || presentation_only
                || dispel_invisible)
        {
            let Some(Data::Creature(cp)) = map.get(creature).copied() else {
                return Err(AttackError::InvalidSource);
            };
            if !cp.abilities.contains(&e.ability) || !records.iter().any(|r|matches!(r,ProjectReferenceRecord::Ability{identity,..}if identity.key==e.ability.key&&identity.revision==e.ability.revision&&identity.family=="Ability")){return Err(AttackError::InvalidSource)}
            let fingerprint = Sha256::digest(
                serde_json::to_vec(&(
                    creature,
                    list == ScheduleList::Defence,
                    index,
                    e,
                    a,
                    content_digest,
                ))
                .map_err(|_| AttackError::InvalidSource)?,
            )
            .into();
            return Ok(Self {
                list,
                creature_key: creature.key.clone(),
                ability: e.ability.clone(),
                entry_index: index,
                minimum: 0,
                maximum: 0,
                reference_level: cp
                    .details
                    .as_ref()
                    .and_then(|details| details.reference_level),
                reference_level_overrides: cp.details.as_ref().map_or_else(Vec::new, |details| {
                    details.reference_level_overrides.clone()
                }),
                critical: None,
                conditions,
                appearance_cast: !appearances.is_empty(),
                appearances: appearances.clone(),
                formula_revision: None,
                fingerprint,
                content_digest,
                element: None,
                armor: false,
                range: e.range_tiles.unwrap_or(d.range_tiles),
                magnitude: e.magnitude,
                area: d.area.clone(),
                chain: d.chain.clone(),
                presentation: ((presentation_only || !appearances.is_empty())
                    && executable_index.is_none())
                .then(|| Box::new(d.clone())),
                source_none_correction: false,
                dispel_invisible,
                variants: Vec::new(),
                variant_child: branch.map(|_| selected.clone()),
                windup,
                needs_target: d.needs_target,
                needs_direction: d.needs_direction,
            });
        }
        // ComposedSource seals the Crystal matrix and schedule. Older content
        // generations still use the ordinary beam.
        if executable_index.is_none()
            && e.ability.key == "oteryn:ability.creature.nibblemaw.attack-3"
            && matches!(d.area, Some(ProjectV2AbilityArea::Matrix { .. }))
        {
            return Err(AttackError::UnsupportedShape);
        }
        let effect = match executable_index {
            Some(i)
                if branch.is_none()
                    && d.variants.is_empty()
                    && d.windup.is_none()
                    && d.chain.is_none()
                    && conditions.is_empty() =>
            {
                *executable.get(i).ok_or(AttackError::InvalidSource)?
            }
            Some(_) => return Err(AttackError::UnsupportedShape),
            None => {
                let [effect] = executable.as_slice() else {
                    return Err(AttackError::UnsupportedShape);
                };
                *effect
            }
        };
        if effect.family != ProjectV2Family::Effect
            || e.ability.family != ProjectV2Family::Ability
            || behavior.family != "Behavior"
        {
            return Err(AttackError::InvalidSource);
        }
        let Some(Data::Creature(cp)) = map.get(creature).copied() else {
            return Err(AttackError::InvalidSource);
        };
        let critical = crate::source_critical_baseline::SourceCriticalBaseline::qualify(
            &creature.key,
            cp.details.as_ref().map_or(0, |d| d.critical_chance_ppm),
            false,
        )
        .map_err(|_| AttackError::UnsupportedShape)?;
        if !cp.abilities.contains(&e.ability) {
            return Err(AttackError::InvalidSource);
        }
        let ar=records.iter().find(|r|matches!(r,ProjectReferenceRecord::Ability{identity,..} if identity.key==selected.key && identity.revision==selected.revision && identity.family=="Ability")).ok_or(AttackError::InvalidSource)?;
        let ProjectReferenceRecord::Ability { effects, .. } = ar else {
            unreachable!()
        };
        if !effects
            .iter()
            .any(|r| r.family == "Effect" && r.key == effect.key && r.revision == effect.revision)
        {
            return Err(AttackError::InvalidSource);
        }
        let er=records.iter().find(|r| matches!(r,ProjectReferenceRecord::Effect{identity,..} if identity.key==effect.key && identity.revision==effect.revision)).ok_or(AttackError::InvalidSource)?;
        let ProjectReferenceRecord::Effect {
            effect_family: EffectFamilyDocument::Damage,
            formula,
            ..
        } = er
        else {
            return Err(AttackError::UnsupportedShape);
        };
        let Some(Data::Effect(ep)) = map.get(effect).copied() else {
            return Err(AttackError::InvalidSource);
        };
        let known_none_source = creature.key == "oteryn:creature.angry_sugar_fairy"
            && matches!(index, 1 | 2)
            && ep.damage_type == "untyped";
        if !known_none_source
            && !matches!(
                ep.damage_type.as_str(),
                "physical"
                    // Crystal src/creatures/monsters/monsters.hpp:244 defaults an omitted family
                    // to Undefined; Cake Golem's second attack preserves it.
                    | "undefined"
                    | "fire"
                    | "earth"
                    | "energy"
                    | "ice"
                    | "holy"
                    | "death"
                    | "drowning"
                    | "life_drain"
                    | "mana_drain"
            )
            || ep.affects.is_some()
            || ep
                .mitigated_by
                .contains(&crate::content::ProjectV2Mitigation::Shield)
        {
            return Err(AttackError::UnsupportedShape);
        }
        if formula.family != "Formula" {
            return Err(AttackError::InvalidSource);
        }
        let fref = Ref {
            family: ProjectV2Family::Formula,
            key: formula.key.clone(),
            revision: formula.revision.clone(),
        };
        let Some(Data::Formula(f)) = map.get(&fref).copied() else {
            return Err(AttackError::InvalidSource);
        };
        let (minimum, maximum) = match f {
            ProjectV2FormulaAuthoring::Range { minimum, maximum } => (*minimum, *maximum),
            // Exact integer ceil((skill*attack)/20+attack/2), cached Canary weapons.cpp.
            ProjectV2FormulaAuthoring::MeleeAttackSkill { attack, skill } => {
                crate::creature_auto_attack::canonical_melee_bounds(*attack, *skill)?
            }
            ProjectV2FormulaAuthoring::CasterMagnitude => {
                let m = e.magnitude.as_ref().ok_or(AttackError::InvalidSource)?;
                (m.minimum, m.maximum)
            }
            _ => return Err(AttackError::UnsupportedShape),
        };
        if ep.damage_type == "mana_drain" && !conditions.is_empty() {
            return Err(AttackError::UnsupportedShape);
        }
        if minimum > maximum || e.interval_ms == 0 || e.chance_ppm > 1_000_000 {
            return Err(AttackError::InvalidSource);
        }
        let minimum = u32::try_from(minimum).map_err(|_| AttackError::NumericOverflow)?;
        let maximum = u32::try_from(maximum).map_err(|_| AttackError::NumericOverflow)?;
        if known_none_source {
            let expected = if index == 1 { (100, 230) } else { (130, 280) };
            if (minimum, maximum) != expected
                || ep.affects.is_some()
                || !ep.mitigated_by.is_empty()
                || d.chain.is_some()
                || !conditions.is_empty()
            {
                return Err(AttackError::UnsupportedShape);
            }
            // Pinned Canary47df Fairy spells omit COMBAT type. Native COMBAT_NONE goes to
            // doCombatDefault/CombatNullFunc; min/max fields are NOT HP damage authority.
            let mut corrected = d.clone();
            corrected.effects = vec![ProjectV2AbilityEffect::Inline(Box::new(
                crate::content::ProjectV2InlineEffect {
                    key: effect.key.clone(),
                    operation: crate::content::ProjectV2InlineEffectOperation::PresentationOnly,
                    presentation: ep.presentation.clone(),
                },
            ))];
            let fingerprint = Sha256::digest(
                serde_json::to_vec(&(
                    creature,
                    list == ScheduleList::Defence,
                    index,
                    e,
                    a,
                    ep,
                    f,
                    content_digest,
                    "SOURCE_COMBAT_NONE_NO_HP_CORRECTION",
                ))
                .map_err(|_| AttackError::InvalidSource)?,
            )
            .into();
            return Ok(Self {
                list,
                creature_key: creature.key.clone(),
                ability: e.ability.clone(),
                entry_index: index,
                minimum: 0,
                maximum: 0,
                reference_level: cp
                    .details
                    .as_ref()
                    .and_then(|details| details.reference_level),
                reference_level_overrides: cp.details.as_ref().map_or_else(Vec::new, |details| {
                    details.reference_level_overrides.clone()
                }),
                critical: None,
                conditions: Vec::new(),
                appearances: Vec::new(),
                appearance_cast: false,
                formula_revision: Some(fref.revision.clone()),
                fingerprint,
                content_digest,
                element: None,
                armor: false,
                range: e.range_tiles.unwrap_or(d.range_tiles),
                magnitude: e.magnitude,
                area: d.area.clone(),
                chain: None,
                presentation: Some(Box::new(corrected)),
                source_none_correction: true,
                dispel_invisible: false,
                variants: Vec::new(),
                variant_child: None,
                windup: None,
                needs_target: d.needs_target,
                needs_direction: d.needs_direction,
            });
        }
        let fingerprint = if let Some(policy) = critical {
            Sha256::digest(
                serde_json::to_vec(&(
                    creature,
                    list == ScheduleList::Defence,
                    index,
                    e,
                    a,
                    ep,
                    f,
                    content_digest,
                    policy.fingerprint_parts(),
                ))
                .map_err(|_| AttackError::InvalidSource)?,
            )
            .into()
        } else {
            Sha256::digest(
                serde_json::to_vec(&(
                    creature,
                    list == ScheduleList::Defence,
                    index,
                    e,
                    a,
                    ep,
                    f,
                    content_digest,
                ))
                .map_err(|_| AttackError::InvalidSource)?,
            )
            .into()
        };
        Ok(Self {
            list,
            creature_key: creature.key.clone(),
            ability: e.ability.clone(),
            entry_index: index,
            minimum,
            maximum,
            reference_level: cp
                .details
                .as_ref()
                .and_then(|details| details.reference_level),
            reference_level_overrides: cp.details.as_ref().map_or_else(Vec::new, |details| {
                details.reference_level_overrides.clone()
            }),
            critical,
            conditions,
            appearance_cast: !appearances.is_empty(),
            appearances,
            formula_revision: Some(fref.revision.clone()),
            fingerprint,
            content_digest,
            element: Some(ep.damage_type.clone()),
            armor: ep
                .mitigated_by
                .contains(&crate::content::ProjectV2Mitigation::Armor),
            range: e.range_tiles.unwrap_or(d.range_tiles),
            magnitude: e.magnitude,
            area: d.area.clone(),
            chain: d.chain.clone(),
            presentation: None,
            source_none_correction: false,
            dispel_invisible,
            variants: Vec::new(),
            variant_child: branch.map(|_| selected.clone()),
            windup,
            needs_target: d.needs_target,
            needs_direction: d.needs_direction,
        })
    }
    pub fn validate_chain_proposal(
        &self,
        proposal: &ProfileAbilityProposal,
    ) -> Result<u64, AttackError> {
        if proposal.list != ScheduleList::Attack
            || proposal.ability != self.ability
            || proposal.entry_index != self.entry_index
            || proposal.range_tiles != self.range
            || proposal.magnitude != self.magnitude
            || self
                .formula_revision
                .as_ref()
                .is_some_and(|r| proposal.occurrence.revisions().formula() != r)
        {
            return Err(AttackError::InvalidSource);
        }
        let prefix = format!("ai-profile:{}:", hex(&proposal.issuer.placement_identity()));
        let tail = proposal
            .occurrence
            .id()
            .as_str()
            .strip_prefix(&prefix)
            .ok_or(AttackError::InvalidPlan)?;
        let (n, suffix) = tail.split_once(':').ok_or(AttackError::InvalidPlan)?;
        if suffix != format!("attack:{}", self.entry_index) {
            return Err(AttackError::InvalidPlan);
        }
        n.parse::<u64>().map_err(|_| AttackError::InvalidPlan)
    }
    pub fn chain_details(&self) -> Option<&crate::content::ProjectV2Chain> {
        self.chain.as_ref()
    }
    pub fn chain_binding(&self) -> (&str, usize, [u8; 32], [u8; 32]) {
        (
            &self.creature_key,
            self.entry_index,
            self.fingerprint,
            self.content_digest,
        )
    }
    pub fn range_tiles(&self) -> u16 {
        self.range
    }
    pub fn element(&self) -> Option<&str> {
        self.element.as_deref()
    }
}
impl crate::creature_chain_attack::ChainSource for SpellSource {
    type Outcome = SpellOutcome;

    fn chain_binding(&self) -> (&str, usize, [u8; 32], [u8; 32]) {
        self.chain_binding()
    }
    fn validate_chain_proposal(
        &self,
        proposal: &ProfileAbilityProposal,
    ) -> Result<u64, AttackError> {
        self.validate_chain_proposal(proposal)
    }
    fn chain_details(&self) -> Option<&crate::content::ProjectV2Chain> {
        self.chain_details()
    }
    fn range_tiles(&self) -> u16 {
        self.range_tiles()
    }
    fn element(&self) -> Option<&str> {
        self.element()
    }
}

impl crate::creature_chain_attack::ChainDamage<SpellSource> for DamageSpellOwner {
    type World<'a> = dyn SpellWorldReader + 'a;

    fn consume_chain_pulse(
        &self,
        runtime: &mut ChannelRuntimeV1,
        fence: &ScopeRuntimeFence,
        stamp: RuntimeWorkStamp,
        vitals: &mut dyn PlayerLethalVitals,
        pulse: crate::creature_chain_attack::ChainPulse<SpellSource>,
        world: &mut Self::World<'_>,
        now: SemanticTimeMicros,
    ) -> Result<SpellOutcome, AttackError> {
        self.consume_chain_pulse(runtime, fence, stamp, vitals, pulse, world, now)
    }
    fn consume_chain_pulse_current(
        &self,
        runtime: &mut ChannelRuntimeV1,
        stamp: RuntimeWorkStamp,
        vitals: &mut dyn PlayerLethalVitals,
        pulse: crate::creature_chain_attack::ChainPulse<SpellSource>,
        world: &mut Self::World<'_>,
        now: SemanticTimeMicros,
    ) -> Result<SpellOutcome, AttackError> {
        self.consume_chain_pulse_current(runtime, stamp, vitals, pulse, world, now)
    }
}

/// Independent current Combat owner snapshot, never inferred from the source artifact.
pub use oteryn_gameplay_combat::creature_spell_facts::{SpellCombatFacts, SpellWorldReader};

/// Arithmetic result only; it grants no source, target, HP or occurrence authority.
/// Native Creature events use the same post-source-component preparation as spells.
#[derive(Debug, Clone, Copy)]
pub struct PreparedNativeCreaturePlayerHit {
    pub blocked: bool,
    pub hazard: oteryn_gameplay_combat::hazard::IncomingHazardDamage,
}

/// Apply canonical armor, immunity, equipment/element protection and Hazard once.
/// The caller first qualifies current source/target facts, source components and RNG;
/// the existing PlayerLethalVitals owner still performs reflection and the HP commit.
#[allow(
    clippy::too_many_arguments,
    reason = "shared canonical preparation retains the actual source, target facts, clock and draw inputs"
)]
pub fn prepare_native_creature_player_hit(
    runtime: &ChannelRuntimeV1,
    facts: &SpellCombatFacts,
    requested: u32,
    armor: u32,
    armor_applies: bool,
    element: Option<&str>,
    hazard_draw: u32,
    source_critical: bool,
    now: SemanticTimeMicros,
) -> Result<PreparedNativeCreaturePlayerHit, AttackError> {
    let remaining = requested.saturating_sub(armor);
    let blocked = element.is_some() && facts.immune || armor_applies && remaining == 0;
    let amount = if blocked {
        0
    } else {
        facts
            .mitigate_damage(remaining)
            .ok_or(AttackError::NumericOverflow)?
    };
    let hazard = if element == Some("mana_drain") {
        oteryn_gameplay_combat::hazard::IncomingHazardDamage {
            amount,
            critical: false,
        }
    } else {
        oteryn_gameplay_combat::hazard::incoming_damage(
            runtime,
            &facts.attack,
            amount,
            hazard_draw,
            now.get(),
            source_critical,
        )
        .map_err(|_| AttackError::NumericOverflow)?
    };
    Ok(PreparedNativeCreaturePlayerHit { blocked, hazard })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpellTargetOutcome {
    pub damage: Option<PlayerDamageReceipt>,
    pub mana: Option<PlayerManaDrainReceipt>,
    pub condition_only_applied: bool,
}
/// Adapts the spell owner's current reader to Combat's presentation-only facts.
pub struct SpellPresentationReader<'a, T: ?Sized>(pub &'a mut T);

impl<T: SpellWorldReader + ?Sized>
    crate::creature_defense_presentation::DefensePresentationWorldReader
    for SpellPresentationReader<'_, T>
{
    fn current_facing(
        &mut self,
        runtime: &ChannelRuntimeV1,
        issuer: ExactActorRef,
        stamp: RuntimeWorkStamp,
    ) -> Option<Facing> {
        SpellWorldReader::current_facing(self.0, runtime, issuer, stamp)
    }

    fn tile_allowed(
        &mut self,
        runtime: &ChannelRuntimeV1,
        issuer: ExactActorRef,
        x: i32,
        y: i32,
        floor: i16,
        stamp: RuntimeWorkStamp,
    ) -> Option<bool> {
        SpellWorldReader::tile_allowed(self.0, runtime, issuer, x, y, floor, stamp)
    }
}

pub use crate::creature_defense_presentation::SourcePresentationEvent;
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceVariantReceipt {
    pub parent: Ref,
    pub child: Ref,
    pub index: usize,
    pub qualification: &'static str,
}
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(dead_code)]
pub struct DelayedCastReceipt {
    pub due: SemanticTimeMicros,
    pub qualification: &'static str,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpellOutcome {
    pub delayed_cast: Option<DelayedCastReceipt>,
    pub source_variant: Option<SourceVariantReceipt>,
    pub presentation: Option<SourcePresentationEvent>,
    pub requested: u32,
    pub source_critical: Option<crate::source_critical_baseline::SourceCriticalEvent>,
    /// Explicit PROJECT_ARMOR_ONLY_ATTACK1_APPROXIMATION / GlobalUnverified: native armor formula, current ATTACK1 budget semantics.
    pub armor_only_attack1_approximation: bool,
    pub targets: Vec<(ExactActorRef, Result<SpellTargetOutcome, AttackError>)>,
}
/// Sealed, one-use read-only preparation. Every target policy, draw and owned
/// occurrence string is resolved before a composed caller starts any HP mutation.
pub struct PreparedPlayerCast {
    result: SpellOutcome,
    pub targets: Vec<PreparedPlayerTarget>,
}
pub struct PreparedPlayerTarget {
    target: ExactActorRef,
    session: GameSessionId,
    facts: SpellCombatFacts,
    amount: u32,
    base_damage: u32,
    dodge: Option<bool>,
    blocked: bool,
    hazard_critical: bool,
    child_id: DecisionOccurrenceId,
    occurrence: String,
}
pub struct CastMemo {
    issuer: ExactActorRef,
    pub list: ScheduleList,
    pub entry: usize,
    pub sequence: u64,
    at: SemanticTimeMicros,
    binding: [u8; 32],
    result: Result<SpellOutcome, AttackError>,
}
#[derive(Default)]
pub struct DamageSpellOwner {
    pub casts: Vec<CastMemo>,
    pub delayed: Option<delayed::DelayedOwner>,
}
impl std::fmt::Debug for DamageSpellOwner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DamageSpellOwner")
            .field("casts", &self.casts.len())
            .field("delayed", &self.delayed.is_some())
            .finish()
    }
}
/// Narrow immutable loader context; every mutable world fact still comes from its owner.
struct NativeAppearanceReader<'a> {
    inner: &'a mut dyn SpellWorldReader,
    native: Option<&'a crate::content::native_gameplay::NativeGameplayState>,
}
impl SpellWorldReader for NativeAppearanceReader<'_> {
    fn source_damage_draw(
        &mut self,
        minimum: u32,
        maximum: u32,
        draw: u64,
        target: Option<ExactActorRef>,
    ) -> Result<Option<u32>, AttackError> {
        self.inner
            .source_damage_draw(minimum, maximum, draw, target)
    }
    fn source_combat_component_damage(
        &mut self,
        runtime: &ChannelRuntimeV1,
        issuer: ExactActorRef,
        target: ExactActorRef,
        magnitude: u32,
        now: u64,
        stamp: RuntimeWorkStamp,
    ) -> Option<u32> {
        self.inner
            .source_combat_component_damage(runtime, issuer, target, magnitude, now, stamp)
    }
    fn native_gameplay<'a>(
        &'a self,
        r: &ChannelRuntimeV1,
    ) -> Option<&'a crate::content::native_gameplay::NativeGameplayState> {
        self.native.or_else(|| self.inner.native_gameplay(r))
    }
    fn current_players(
        &mut self,
        r: &ChannelRuntimeV1,
        s: RuntimeWorkStamp,
    ) -> Option<Vec<(ExactActorRef, GameSessionId)>> {
        self.inner.current_players(r, s)
    }
    fn current_facing(
        &mut self,
        r: &ChannelRuntimeV1,
        a: ExactActorRef,
        s: RuntimeWorkStamp,
    ) -> Option<Facing> {
        self.inner.current_facing(r, a, s)
    }
    fn tile_allowed(
        &mut self,
        r: &ChannelRuntimeV1,
        a: ExactActorRef,
        x: i32,
        y: i32,
        z: i16,
        s: RuntimeWorkStamp,
    ) -> Option<bool> {
        self.inner.tile_allowed(r, a, x, y, z, s)
    }
    fn combat(
        &mut self,
        r: &ChannelRuntimeV1,
        a: ExactActorRef,
        t: ExactActorRef,
        g: GameSessionId,
        e: Option<&str>,
        s: RuntimeWorkStamp,
    ) -> Option<SpellCombatFacts> {
        self.inner.combat(r, a, t, g, e, s)
    }
}
impl DamageSpellOwner {
    // Keep independently current runtime/fence, loaded content, source/proposal and owner facts explicit at this native composition boundary.
    #[allow(clippy::too_many_arguments)]
    pub fn execute_with_native(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        fence: &ScopeRuntimeFence,
        stamp: RuntimeWorkStamp,
        vitals: &mut dyn PlayerLethalVitals,
        source: &SpellSource,
        proposal: &ProfileAbilityProposal,
        reader: &mut dyn SpellWorldReader,
        now: SemanticTimeMicros,
        native: Option<&crate::content::native_gameplay::NativeGameplayState>,
    ) -> Result<SpellOutcome, AttackError> {
        self.execute(
            runtime,
            fence,
            stamp,
            vitals,
            source,
            proposal,
            &mut NativeAppearanceReader {
                inner: reader,
                native,
            },
            now,
        )
    }

    /// Called only for a real existing ProfileScheduleState prepared proposal. Timing/chance
    /// remain in that owner. This consumer rechecks source binding and current world authority.
    // Keep execute ABI explicit: current runtime owner, independent fence/stamp, exact actor/session/source and occurrence/policy facts are separate admission inputs.
    #[allow(clippy::too_many_arguments)]
    pub fn execute(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        fence: &ScopeRuntimeFence,
        stamp: RuntimeWorkStamp,
        vitals: &mut dyn PlayerLethalVitals,
        source: &SpellSource,
        proposal: &ProfileAbilityProposal,
        reader: &mut dyn SpellWorldReader,
        now: SemanticTimeMicros,
    ) -> Result<SpellOutcome, AttackError> {
        self.execute_inner(
            runtime,
            Some(fence),
            stamp,
            vitals,
            source,
            proposal,
            reader,
            now,
        )
    }

    /// Execute a source-bound attack using the runtime's current owner fence.
    /// Scheduling remains with ProfileScheduleState; this owner retains source,
    /// replay, geometry, protections and the current player HP/MP/condition paths.
    #[allow(clippy::too_many_arguments)]
    pub fn execute_current(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        stamp: RuntimeWorkStamp,
        vitals: &mut dyn PlayerLethalVitals,
        source: &SpellSource,
        proposal: &ProfileAbilityProposal,
        reader: &mut dyn SpellWorldReader,
        now: SemanticTimeMicros,
    ) -> Result<SpellOutcome, AttackError> {
        if source.list != ScheduleList::Attack || source.chain.is_some() {
            return Err(AttackError::UnsupportedShape);
        }
        self.execute_inner(runtime, None, stamp, vitals, source, proposal, reader, now)
    }

    /// Execute a source-bound physical, holy, earth or death target spell under the current fence.
    /// The restricted shape needs no external condition authority or timer installation.
    #[allow(clippy::too_many_arguments)]
    pub fn execute_current_target_damage(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        stamp: RuntimeWorkStamp,
        vitals: &mut dyn PlayerLethalVitals,
        source: &SpellSource,
        proposal: &ProfileAbilityProposal,
        reader: &mut dyn SpellWorldReader,
        now: SemanticTimeMicros,
    ) -> Result<SpellOutcome, AttackError> {
        if source.list != ScheduleList::Attack
            || !matches!(
                source.element.as_deref(),
                Some("physical" | "holy" | "earth" | "death")
            )
            || !source.needs_target
            || source.needs_direction
            || source.area.is_some()
            || source.chain.is_some()
            || source.windup.is_some()
            || !source.variants.is_empty()
            || !source.conditions.is_empty()
            || !source.appearances.is_empty()
            || source.dispel_invisible
            || source.appearance_cast
            || source.source_none_correction
        {
            return Err(AttackError::UnsupportedShape);
        }
        self.execute_inner(runtime, None, stamp, vitals, source, proposal, reader, now)
    }

    /// A zero-primary, target-only condition uses the same cast receipt and canonical
    /// condition store. Its caller must qualify the source body and current condition policy.
    #[allow(
        clippy::too_many_arguments,
        reason = "current runtime, exact source/proposal and independent world/vitals owners remain explicit"
    )]
    pub fn execute_current_target_condition(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        stamp: RuntimeWorkStamp,
        vitals: &mut dyn PlayerLethalVitals,
        source: &SpellSource,
        proposal: &ProfileAbilityProposal,
        reader: &mut dyn SpellWorldReader,
        now: SemanticTimeMicros,
    ) -> Result<SpellOutcome, AttackError> {
        if source.list != ScheduleList::Attack
            || !source.needs_target
            || source.needs_direction
            || source.minimum != 0
            || source.maximum != 0
            || source.conditions.is_empty()
            || source.conditions.len() > 16
            || source.area.is_some()
            || source.chain.is_some()
            || source.windup.is_some()
            || !source.variants.is_empty()
            || !source.appearances.is_empty()
            || source.dispel_invisible
            || source.appearance_cast
            || source.source_none_correction
        {
            return Err(AttackError::UnsupportedShape);
        }
        self.execute_inner(runtime, None, stamp, vitals, source, proposal, reader, now)
    }

    /// Execute a source-bound ice, fire or energy circle spell under the runtime's own current fence.
    /// The restricted shape needs no external condition authority or timer installation.
    #[allow(clippy::too_many_arguments)]
    pub fn execute_current_elemental_area(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        stamp: RuntimeWorkStamp,
        vitals: &mut dyn PlayerLethalVitals,
        source: &SpellSource,
        proposal: &ProfileAbilityProposal,
        reader: &mut dyn SpellWorldReader,
        now: SemanticTimeMicros,
    ) -> Result<SpellOutcome, AttackError> {
        if source.list != ScheduleList::Attack
            || !matches!(source.element.as_deref(), Some("ice" | "fire" | "energy"))
            || source.needs_target
            || source.needs_direction
            || !matches!(
                source.area,
                Some(ProjectV2AbilityArea::Circle { radius_tiles: 4 })
            )
            || source.chain.is_some()
            || source.windup.is_some()
            || !source.variants.is_empty()
            || !source.conditions.is_empty()
            || !source.appearances.is_empty()
            || source.dispel_invisible
            || source.appearance_cast
            || source.source_none_correction
        {
            return Err(AttackError::UnsupportedShape);
        }
        self.execute_inner(runtime, None, stamp, vitals, source, proposal, reader, now)
    }

    #[allow(clippy::too_many_arguments)]
    fn execute_inner(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        fence: Option<&ScopeRuntimeFence>,
        stamp: RuntimeWorkStamp,
        vitals: &mut dyn PlayerLethalVitals,
        source: &SpellSource,
        proposal: &ProfileAbilityProposal,
        reader: &mut dyn SpellWorldReader,
        now: SemanticTimeMicros,
    ) -> Result<SpellOutcome, AttackError> {
        if source.chain.is_some() {
            return Err(AttackError::UnsupportedShape);
        }
        let b = runtime.binding();
        let current = fence
            .or_else(|| runtime.owner_fence().ok())
            .ok_or(AttackError::StaleOwner)?;
        if !current.is_current_for_scope(b.runtime_scope(), b.scope_generation())
            || !current.accepts_stamp(stamp)
        {
            return Err(AttackError::StaleOwner);
        }
        if runtime.content_pin().server_artifact_digest() != source.content_digest {
            return Err(AttackError::ContentChanged);
        }
        if !runtime.matches_live_creature_identity(proposal.issuer, source.creature_key.as_bytes())
            && !runtime
                .companion_snapshot_including_dead(proposal.issuer)
                .is_ok_and(|snapshot| snapshot.state.policy.definition_key == source.creature_key)
        {
            return Err(AttackError::StaleIssuer);
        }
        if proposal.list != source.list
            || proposal.ability != source.ability
            || proposal.entry_index != source.entry_index
            || proposal.range_tiles != source.range
            || proposal.magnitude != source.magnitude
            || source
                .formula_revision
                .as_ref()
                .is_some_and(|r| proposal.occurrence.revisions().formula() != r)
        {
            return Err(AttackError::InvalidSource);
        }
        let prefix = format!("ai-profile:{}:", hex(&proposal.issuer.placement_identity()));
        let tail = proposal
            .occurrence
            .id()
            .as_str()
            .strip_prefix(&prefix)
            .ok_or(AttackError::InvalidPlan)?;
        let (sequence, suffix) = tail.split_once(':').ok_or(AttackError::InvalidPlan)?;
        let sequence = sequence
            .parse::<u64>()
            .map_err(|_| AttackError::InvalidPlan)?;
        if suffix
            != format!(
                "{}:{}",
                if source.list == ScheduleList::Attack {
                    "attack"
                } else {
                    "defence"
                },
                source.entry_index
            )
        {
            return Err(AttackError::InvalidPlan);
        }
        let resolved;
        let source = if source.appearances.is_empty() {
            source
        } else {
            let content = reader
                .native_gameplay(runtime)
                .ok_or(AttackError::MissingCombatFacts)?;
            let definitions = source.current_appearance_conditions(runtime, content)?;
            resolved = {
                let mut current = source.clone();
                current.conditions = definitions;
                current.appearances.clear();
                current
            };
            &resolved
        };
        let binding = Sha256::digest(
            serde_json::to_vec(&(source.fingerprint, format!("{proposal:?}")))
                .map_err(|_| AttackError::InvalidPlan)?,
        )
        .into();
        self.casts.retain(|m| {
            runtime.contains_live_creature(m.issuer)
                || runtime.companion_snapshot_including_dead(m.issuer).is_ok()
        });
        let index = self.casts.iter().position(|m| {
            m.issuer == proposal.issuer && m.list == source.list && m.entry == source.entry_index
        });
        if let Some(i) = index {
            let m = &self.casts[i];
            if sequence == m.sequence {
                return if binding == m.binding {
                    m.result.clone()
                } else {
                    Err(AttackError::OccurrenceConflict)
                };
            }
            if sequence < m.sequence {
                return Err(AttackError::OccurrenceSuperseded);
            }
            if now <= m.at {
                return Err(AttackError::NotDue);
            }
        }
        // A retained exact incarnation may replay after Parry killed it; it cannot cast anew.
        if !runtime.contains_live_creature(proposal.issuer) {
            return Err(AttackError::StaleIssuer);
        }
        if index.is_none() {
            if self.casts.len() >= 64 * 16 {
                return Err(AttackError::LedgerFull);
            }
            self.casts
                .try_reserve(1)
                .map_err(|_| AttackError::LedgerFull)?;
        }
        let result = if source.windup.is_some() {
            let current = fence
                .or_else(|| runtime.owner_fence().ok())
                .ok_or(AttackError::StaleOwner)?;
            self.schedule_windup(runtime, current, stamp, source, proposal, reader, now)
        } else {
            source.selected_variant(proposal).and_then(|selected| {
                let (cast_source, receipt) = match selected {
                    Some((index, child)) => (
                        child,
                        Some(SourceVariantReceipt {
                            parent: source.ability.clone(),
                            child: child.variant_child.clone().ok_or(AttackError::InvalidSource)?,
                            index,
                            qualification: "SOURCE_UNIFORM_SELECTOR_PROJECT_DETERMINISTIC_RNG_GLOBAL_UNVERIFIED",
                        }),
                    ),
                    None => (source, None),
                };
                let mut result = match fence {
                    Some(fence) => self.apply(
                        runtime, vitals, cast_source, proposal, reader, stamp, now, fence,
                    ),
                    None if cast_source.appearance_cast => self.apply_appearance_cast(
                        runtime, vitals, cast_source, proposal, reader, stamp, now, None,
                    ),
                    None => self
                        .prepare_target(runtime, cast_source, proposal, reader, stamp, None, now)
                        .and_then(|prepared| {
                            self.commit_prepared(
                                runtime, vitals, cast_source, proposal, prepared, now, None, stamp,
                            )
                        }),
                }?;
                result.source_variant = receipt;
                Ok(result)
            })
        };
        let memo = CastMemo {
            issuer: proposal.issuer,
            list: source.list,
            entry: source.entry_index,
            sequence,
            at: now,
            binding,
            result: result.clone(),
        };
        match index {
            Some(i) => self.casts[i] = memo,
            None => self.casts.push(memo),
        }
        result
    }

    // Keep schedule_windup ABI explicit: current runtime owner, independent fence/stamp, exact actor/session/source and occurrence/policy facts are separate admission inputs.
    #[allow(clippy::too_many_arguments)]
    fn schedule_windup(
        &mut self,
        r: &ChannelRuntimeV1,
        f: &ScopeRuntimeFence,
        stamp: RuntimeWorkStamp,
        s: &SpellSource,
        p: &ProfileAbilityProposal,
        reader: &mut dyn SpellWorldReader,
        now: SemanticTimeMicros,
    ) -> Result<SpellOutcome, AttackError> {
        let due = SemanticTimeMicros::from_micros(
            now.get()
                .checked_add(2_000_000)
                .ok_or(AttackError::NumericOverflow)?,
        );
        let players = reader
            .current_players(r, stamp)
            .ok_or(AttackError::MissingCombatFacts)?;
        if players.len() > 64 {
            return Err(AttackError::InvalidPlan);
        }
        let mut sessions = players.iter().filter(|(a, _)| *a == p.target);
        let (_, session) = sessions.next().ok_or(AttackError::StaleTarget)?;
        if sessions.next().is_some() {
            return Err(AttackError::InvalidPlan);
        }
        let session = *session;
        let control = r
            .player_control_facts(p.target, session)
            .map_err(|_| AttackError::StaleTarget)?;
        if control.control_loss.is_some() {
            return Err(AttackError::StaleTarget);
        }
        let origin = r
            .read_actor_position(p.issuer)
            .map_err(|_| AttackError::StaleIssuer)?;
        let target = r
            .read_actor_position(p.target)
            .map_err(|_| AttackError::StaleTarget)?;
        if origin.context() != target.context()
            || origin.position().floor != target.position().floor
        {
            return Err(AttackError::OutOfRange);
        }
        let pos = origin.position();
        // Prepare the bounded presentation producer before the timer publication. Network emission
        // remains the existing presentation owner's responsibility, never a claimed wire receipt.
        let mut start = s
            .windup
            .as_ref()
            .ok_or(AttackError::InvalidSource)?
            .as_ref()
            .clone();
        let binding = start
            .windup
            .as_ref()
            .ok_or(AttackError::InvalidSource)?
            .caster_asset_binding
            .clone();
        // Project only the source caster start phase; do not emit the due blueGhost impact early.
        start.windup = None;
        start.needs_target = false;
        start.effects = vec![ProjectV2AbilityEffect::Inline(Box::new(
            crate::content::ProjectV2InlineEffect {
                key: "oteryn:effect.spell.soulwars_fear.source-windup-start".into(),
                operation: crate::content::ProjectV2InlineEffectOperation::PresentationOnly,
                presentation: Some(crate::content::ProjectV2EffectPresentation {
                    impact_asset_binding: Some(binding),
                    projectile_asset_binding: None,
                    path_asset_binding: None,
                }),
            },
        ))];
        let presentation = SourcePresentationEvent {
            issuer: p.issuer,
            ability: s.ability.clone(),
            occurrence: p.occurrence.id().as_str().into(),
            content_digest: s.content_digest,
            stamp,
            tiles: vec![(pos.x, pos.y, pos.floor)],
            source: Box::new(start),
            qualification: "SOURCE_GHOST_SMOKE_WINDUP_START_PRODUCER_NETWORK_PENDING",
        };
        if self.delayed.is_none() {
            self.delayed = Some(delayed::DelayedOwner::new(r, f)?);
        }
        self.delayed
            .as_mut()
            .ok_or(AttackError::InvalidPlan)?
            .schedule(r, f, stamp, s, p, session, now, due)?;
        Ok(SpellOutcome {
            delayed_cast: Some(DelayedCastReceipt {
                due,
                qualification: "PROJECT_BOUNDED_DELAYED_CAST1_SOURCE2000MS",
            }),
            source_variant: None,
            presentation: Some(presentation),
            requested: 0,
            source_critical: None,
            armor_only_attack1_approximation: false,
            targets: Vec::new(),
        })
    }
    /// Actual pending deadline metadata; it carries no authority to execute a cast.
    pub fn next_windup_due_time(&self) -> Option<SemanticTimeMicros> {
        self.delayed
            .as_ref()
            .and_then(delayed::DelayedOwner::next_due_time)
    }
    /// Original deadline metadata, refusing a retired runtime owner.
    pub fn next_windup_due_time_current(
        &self,
        runtime: &ChannelRuntimeV1,
    ) -> Result<Option<SemanticTimeMicros>, AttackError> {
        self.delayed
            .as_ref()
            .map(|owner| owner.next_due_time_current(runtime))
            .transpose()
            .map(Option::flatten)
    }
    /// Source/session snapshots for independently resolving facts at the next owner turn.
    pub fn pending_windups(
        &self,
    ) -> Vec<(
        SpellSource,
        ProfileAbilityProposal,
        GameSessionId,
        SemanticTimeMicros,
    )> {
        self.delayed
            .as_ref()
            .map_or_else(Vec::new, delayed::DelayedOwner::pending_sources)
    }
    pub fn run_windup_due(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        fence: &mut ScopeRuntimeFence,
        vitals: &mut dyn PlayerLethalVitals,
        reader: &mut dyn SpellWorldReader,
        clock: &impl crate::foundation::owner_timer::OwnerClock,
    ) -> WindupCastResults {
        self.run_windup_due_inner(
            runtime,
            Some(fence),
            None,
            clock,
            clock.now(),
            |owner, runtime, fence, pulse, now| {
                owner.commit_windup_pulse(runtime, fence, vitals, reader, pulse, now)
            },
        )
    }
    /// Use caller-issued work so the prepared reader is bound to this exact current turn.
    #[cfg(any(test, feature = "test-support"))]
    pub fn run_windup_due_current(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        stamp: RuntimeWorkStamp,
        vitals: &mut dyn PlayerLethalVitals,
        reader: &mut dyn SpellWorldReader,
        clock: &impl crate::foundation::owner_timer::OwnerClock,
    ) -> WindupCastResults {
        self.run_windup_due_inner(
            runtime,
            None,
            Some(stamp),
            clock,
            clock.now(),
            |owner, runtime, fence, pulse, now| {
                owner.commit_windup_pulse(runtime, fence, vitals, reader, pulse, now)
            },
        )
    }
    /// Select an owned source-specific reader for each sealed due pulse.
    pub fn run_windup_due_current_with<'a, F>(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        stamp: RuntimeWorkStamp,
        vitals: &mut dyn PlayerLethalVitals,
        clock: &impl crate::foundation::owner_timer::OwnerClock,
        reader_for: F,
    ) -> WindupCastResults
    where
        F: FnMut(
            &SpellSource,
            &ProfileAbilityProposal,
            GameSessionId,
            RuntimeWorkStamp,
        ) -> Option<Box<dyn SpellWorldReader + 'a>>,
    {
        self.run_windup_due_current_through_with(
            runtime,
            stamp,
            vitals,
            clock,
            clock.now(),
            reader_for,
        )
    }
    /// Select only original deadlines through the cutoff, while current facts
    /// and committed effects observe the actual execution clock.
    pub fn run_windup_due_current_through_with<'a, F>(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        stamp: RuntimeWorkStamp,
        vitals: &mut dyn PlayerLethalVitals,
        clock: &impl crate::foundation::owner_timer::OwnerClock,
        through: SemanticTimeMicros,
        mut reader_for: F,
    ) -> WindupCastResults
    where
        F: FnMut(
            &SpellSource,
            &ProfileAbilityProposal,
            GameSessionId,
            RuntimeWorkStamp,
        ) -> Option<Box<dyn SpellWorldReader + 'a>>,
    {
        self.run_windup_due_inner(
            runtime,
            None,
            Some(stamp),
            clock,
            through,
            |owner, runtime, fence, pulse, now| {
                let (source, proposal, session, stamp) = pulse.context();
                let mut reader = reader_for(source, proposal, session, stamp)
                    .ok_or(AttackError::MissingCombatFacts)?;
                owner.commit_windup_pulse(runtime, fence, vitals, reader.as_mut(), pulse, now)
            },
        )
    }
    fn run_windup_due_inner<F>(
        &mut self,
        runtime: &mut ChannelRuntimeV1,
        mut fence: Option<&mut ScopeRuntimeFence>,
        supplied_stamp: Option<RuntimeWorkStamp>,
        clock: &impl crate::foundation::owner_timer::OwnerClock,
        through: SemanticTimeMicros,
        mut apply: F,
    ) -> WindupCastResults
    where
        F: FnMut(
            &Self,
            &mut ChannelRuntimeV1,
            Option<&ScopeRuntimeFence>,
            delayed::Pulse,
            SemanticTimeMicros,
        ) -> Result<SpellOutcome, AttackError>,
    {
        let mut out = Vec::new();
        out.try_reserve(64).map_err(|_| AttackError::LedgerFull)?;
        let Some(owner) = &mut self.delayed else {
            return Ok(out);
        };
        let (pulses, cancellations) = match fence.as_deref_mut() {
            Some(fence) => owner.drain(runtime, fence, clock, through)?,
            None => owner.drain_current(
                runtime,
                supplied_stamp.ok_or(AttackError::StaleOwner)?,
                clock,
                through,
            )?,
        };
        for (ability, error) in cancellations {
            out.push((ability, Err(error)));
        }
        for pulse in pulses {
            let ability = pulse.context().0.ability.clone();
            let result = apply(self, runtime, fence.as_deref(), pulse, clock.now());
            out.push((ability, result));
        }
        Ok(out)
    }
    fn commit_windup_pulse(
        &self,
        runtime: &mut ChannelRuntimeV1,
        fence: Option<&ScopeRuntimeFence>,
        vitals: &mut dyn PlayerLethalVitals,
        reader: &mut dyn SpellWorldReader,
        pulse: delayed::Pulse,
        now: SemanticTimeMicros,
    ) -> Result<SpellOutcome, AttackError> {
        let (source, proposal, session, stamp) = pulse.into_parts();
        let current = fence.or_else(|| runtime.owner_fence().ok());
        if current.is_none_or(|fence| !fence.accepts_stamp(stamp)) {
            return Err(AttackError::StaleOwner);
        }
        if runtime.content_pin().server_artifact_digest() != source.content_digest {
            return Err(AttackError::ContentChanged);
        }
        if !runtime.matches_live_creature_identity(proposal.issuer, source.creature_key.as_bytes())
        {
            return Err(AttackError::StaleIssuer);
        }
        let prepared = self.prepare_target(
            runtime,
            &source,
            &proposal,
            reader,
            stamp,
            Some((proposal.target, session)),
            now,
        )?;
        self.commit_prepared(
            runtime, vitals, &source, &proposal, prepared, now, fence, stamp,
        )
    }

    // Keep consume_chain_pulse ABI explicit: current runtime owner, independent fence/stamp, exact actor/session/source and occurrence/policy facts are separate admission inputs.
    #[allow(clippy::too_many_arguments)]
    pub fn consume_chain_pulse(
        &self,
        runtime: &mut ChannelRuntimeV1,
        fence: &ScopeRuntimeFence,
        stamp: RuntimeWorkStamp,
        vitals: &mut dyn PlayerLethalVitals,
        pulse: crate::creature_chain_attack::ChainPulse<SpellSource>,
        reader: &mut dyn SpellWorldReader,
        now: SemanticTimeMicros,
    ) -> Result<SpellOutcome, AttackError> {
        self.consume_chain_pulse_inner(runtime, Some(fence), stamp, vitals, pulse, reader, now)
    }
    /// Consume only the existing chain owner's sealed, one-use due pulse.
    #[allow(clippy::too_many_arguments)]
    pub fn consume_chain_pulse_current(
        &self,
        runtime: &mut ChannelRuntimeV1,
        stamp: RuntimeWorkStamp,
        vitals: &mut dyn PlayerLethalVitals,
        pulse: crate::creature_chain_attack::ChainPulse<SpellSource>,
        reader: &mut dyn SpellWorldReader,
        now: SemanticTimeMicros,
    ) -> Result<SpellOutcome, AttackError> {
        self.consume_chain_pulse_inner(runtime, None, stamp, vitals, pulse, reader, now)
    }
    #[allow(clippy::too_many_arguments)]
    fn consume_chain_pulse_inner(
        &self,
        runtime: &mut ChannelRuntimeV1,
        fence: Option<&ScopeRuntimeFence>,
        stamp: RuntimeWorkStamp,
        vitals: &mut dyn PlayerLethalVitals,
        pulse: crate::creature_chain_attack::ChainPulse<SpellSource>,
        reader: &mut dyn SpellWorldReader,
        now: SemanticTimeMicros,
    ) -> Result<SpellOutcome, AttackError> {
        let (source, proposal, session) = pulse.into_owned_parts();
        let b = runtime.binding();
        let current = fence
            .or_else(|| runtime.owner_fence().ok())
            .ok_or(AttackError::StaleOwner)?;
        if !current.is_current_for_scope(b.runtime_scope(), b.scope_generation())
            || !current.accepts_stamp(stamp)
        {
            return Err(AttackError::StaleOwner);
        }
        if runtime.content_pin().server_artifact_digest() != source.content_digest {
            return Err(AttackError::ContentChanged);
        }
        if !runtime.matches_live_creature_identity(proposal.issuer, source.creature_key.as_bytes())
        {
            return Err(AttackError::StaleIssuer);
        }
        let prepared = self.prepare_target(
            runtime,
            &source,
            &proposal,
            reader,
            stamp,
            Some((proposal.target, session)),
            now,
        )?;
        self.commit_prepared(
            runtime, vitals, &source, &proposal, prepared, now, fence, stamp,
        )
    }

    // Keep apply ABI explicit: current runtime owner, independent fence/stamp, exact actor/session/source and occurrence/policy facts are separate admission inputs.
    #[allow(clippy::too_many_arguments)]
    fn apply(
        &self,
        runtime: &mut ChannelRuntimeV1,
        vitals: &mut dyn PlayerLethalVitals,
        source: &SpellSource,
        proposal: &ProfileAbilityProposal,
        reader: &mut dyn SpellWorldReader,
        stamp: RuntimeWorkStamp,
        now: SemanticTimeMicros,
        fence: &ScopeRuntimeFence,
    ) -> Result<SpellOutcome, AttackError> {
        if source.appearance_cast {
            return self.apply_appearance_cast(
                runtime,
                vitals,
                source,
                proposal,
                reader,
                stamp,
                now,
                Some(fence),
            );
        }
        self.apply_target(
            runtime, vitals, source, proposal, reader, stamp, now, None, fence,
        )
    }
    // Keep independently current runtime/fence, loaded content, source/proposal and owner facts explicit at this native composition boundary.
    #[allow(clippy::too_many_arguments)]
    fn apply_appearance_cast(
        &self,
        runtime: &mut ChannelRuntimeV1,
        vitals: &mut dyn PlayerLethalVitals,
        source: &SpellSource,
        proposal: &ProfileAbilityProposal,
        reader: &mut dyn SpellWorldReader,
        stamp: RuntimeWorkStamp,
        now: SemanticTimeMicros,
        fence: Option<&ScopeRuntimeFence>,
    ) -> Result<SpellOutcome, AttackError> {
        let content = reader
            .native_gameplay(runtime)
            .ok_or(AttackError::MissingCombatFacts)?;
        if content.source_digest() != source.content_digest {
            return Err(AttackError::ContentChanged);
        }
        let from = runtime
            .read_actor_position(proposal.issuer)
            .map_err(|_| AttackError::StaleIssuer)?;
        let to = runtime
            .read_actor_position(proposal.target)
            .map_err(|_| AttackError::StaleTarget)?;
        if from.context() != runtime.pinned_movement_context()
            || from.context() != to.context()
            || from.position().floor != to.position().floor
        {
            return Err(AttackError::OutOfRange);
        }
        let fp = from.position();
        let tp = to.position();
        if source.range != 0
            && (i64::from(fp.x) - i64::from(tp.x))
                .abs()
                .max((i64::from(fp.y) - i64::from(tp.y)).abs())
                > i64::from(source.range)
        {
            return Err(AttackError::OutOfRange);
        }
        let facing = if source.area.is_some() && source.needs_direction {
            Some(
                reader
                    .current_facing(runtime, proposal.issuer, stamp)
                    .ok_or(AttackError::MissingCombatFacts)?,
            )
        } else {
            None
        };
        let tiles = source.target_tiles(fp, tp, facing)?;
        let census = runtime
            .positioned_actors_around(tiles.iter().copied(), false)
            .map_err(|_| AttackError::StaleTarget)?;
        let root = GameplayDecisionRoot::from_bytes(source.content_digest);
        let mut cancelled = Vec::new();
        cancelled
            .try_reserve(64)
            .map_err(|_| AttackError::LedgerFull)?;
        let mut targets = Vec::new();
        targets
            .try_reserve(census.len().min(64))
            .map_err(|_| AttackError::LedgerFull)?;
        let mut shown = Vec::new();
        shown
            .try_reserve(tiles.len())
            .map_err(|_| AttackError::LedgerFull)?;
        // Resolve every tile and actor's policy before the existing owners stage any state.
        for (x, y, _) in tiles {
            match reader.tile_allowed(runtime, proposal.issuer, x, y, fp.floor, stamp) {
                None => return Err(AttackError::MissingCombatFacts),
                Some(false) => continue,
                Some(true) => {}
            }
            shown.push((x, y, fp.floor));
            for (actor, pos, session) in &census {
                if pos.context() != from.context()
                    || pos.position().floor != fp.floor
                    || pos.position().x != x
                    || pos.position().y != y
                {
                    continue;
                }
                let (policy, target_protected, source_protected) = if let Some(session) = session {
                    let facts = reader
                        .combat(runtime, proposal.issuer, *actor, *session, None, stamp)
                        .ok_or(AttackError::MissingCombatFacts)?;
                    let a = facts.attack;
                    if a.issuer != proposal.issuer
                        || a.target != *actor
                        || a.session != *session
                        || a.revision == 0
                    {
                        return Err(AttackError::InvalidPlan);
                    }
                    // Crystal 201189f combat.cpp:1626-1658,1757-1759 applies
                    // area conditions to occupants independently of AI visibility.
                    if (source.area.is_none() && !a.visible)
                        || a.issuer_pz
                        || a.target_pz
                        || a.issuer_protected
                        || a.target_protected
                    {
                        continue;
                    }
                    (
                        facts
                            .condition_policy
                            .ok_or(AttackError::MissingCombatFacts)?,
                        a.target_protected,
                        a.issuer_protected,
                    )
                } else {
                    let content = reader
                        .native_gameplay(runtime)
                        .ok_or(AttackError::MissingCombatFacts)?;
                    let key = runtime
                        .current_live_creature_identity(*actor)
                        .map_err(|_| AttackError::StaleTarget)?;
                    let profile = content
                        .creature_profiles()
                        .records
                        .iter()
                        .find(|r| {
                            r.profile.target.family == ProjectV2Family::Creature
                                && r.profile.target.revision == "definition-r1"
                                && r.profile.target.key.as_bytes() == key
                        })
                        .ok_or(AttackError::InvalidSource)?;
                    let Data::Creature(c) = &profile.profile.data else {
                        return Err(AttackError::InvalidSource);
                    };
                    let base_speed = u16::try_from(c.speed.ok_or(AttackError::InvalidSource)?)
                        .map_err(|_| AttackError::NumericOverflow)?;
                    let details = c.details.as_ref().ok_or(AttackError::InvalidSource)?;
                    let immunities = if details.condition_immunities.iter().any(|s| s == "outfit") {
                        vec![crate::foundation::ConditionType::Outfit]
                    } else {
                        Vec::new()
                    };
                    // A physical Creature has no Player re-entry window; these fields are
                    // not numeric/source-stat fallbacks. Base speed is its exact loaded base.
                    (
                        CurrentConditionPolicy {
                            base_speed,
                            immunities,
                        },
                        false,
                        false,
                    )
                };
                let mut digest = Sha256::new();
                digest.update(b"oteryn:source-appearance-target:v1");
                digest.update(proposal.occurrence.id().as_str().as_bytes());
                digest.update(actor.placement_identity());
                let bytes = digest.finalize();
                let mut id = [0; 16];
                id.copy_from_slice(&bytes[..16]);
                // Keep the existing recipient bound after current geometry and
                // protection selection, independent of distant Channel actors.
                if targets.len() + cancelled.len() >= 64 {
                    return Err(AttackError::LedgerFull);
                }
                if let Some(session) = session {
                    let occurrence = format!(
                        "{}:target:{}",
                        proposal.occurrence.id().as_str(),
                        hex(&actor.placement_identity())
                    );
                    if vitals.dodge_source_attack(
                        runtime,
                        proposal.issuer,
                        *actor,
                        *session,
                        &occurrence,
                    ) {
                        if cancelled.len() >= 64 {
                            return Err(AttackError::LedgerFull);
                        }
                        cancelled.push(*actor);
                        continue;
                    }
                }
                targets.push(crate::player_lethal::SourceAppearanceTarget {
                    actor: *actor,
                    session: *session,
                    facts: ApplicationFacts {
                        now: now.get(),
                        base_speed: policy.base_speed,
                        mana_shield_capacity: 0,
                        target_reentry_protected: target_protected,
                        source_reentry_protected: source_protected,
                        target_is_player: session.is_some(),
                        decision_root: &root,
                        occurrence: DecisionOccurrenceId::from_bytes(id),
                    },
                    immunities: policy.immunities,
                });
            }
        }
        cancelled.sort_by_key(|actor| actor.placement_identity());
        cancelled.dedup();
        targets.sort_by_key(|t| t.actor.placement_identity());
        targets.dedup_by_key(|t| t.actor.placement_identity());
        let receipts = if targets.is_empty() {
            Vec::new()
        } else {
            match fence {
                Some(fence) => vitals.apply_source_appearance_batch(
                    runtime,
                    fence,
                    stamp,
                    proposal.issuer,
                    &source.conditions,
                    &targets,
                ),
                None => vitals.apply_source_appearance_batch_current(
                    runtime,
                    stamp,
                    proposal.issuer,
                    &source.conditions,
                    &targets,
                ),
            }
            .ok_or(AttackError::MissingVitals)?
        };
        let outcomes = targets
            .iter()
            .map(|t| {
                (
                    t.actor,
                    Ok(SpellTargetOutcome {
                        damage: None,
                        mana: None,
                        condition_only_applied: receipts
                            .iter()
                            .any(|receipt| receipt.actor == t.actor && receipt.applied),
                    }),
                )
            })
            .chain(cancelled.into_iter().map(|actor| {
                (
                    actor,
                    Ok(SpellTargetOutcome {
                        damage: None,
                        mana: None,
                        condition_only_applied: false,
                    }),
                )
            }))
            .collect();
        Ok(SpellOutcome {
            delayed_cast: None,
            source_variant: None,
            presentation: source
                .presentation
                .as_ref()
                .map(|details| SourcePresentationEvent {
                    issuer: proposal.issuer,
                    ability: source.ability.clone(),
                    occurrence: proposal.occurrence.id().as_str().into(),
                    content_digest: source.content_digest,
                    stamp,
                    tiles: shown,
                    source: details.clone(),
                    qualification: "SOURCE_APPEARANCE_EXISTING_NATIVE_OWNERS_CURRENT_ARTIFACT",
                }),
            requested: 0,
            source_critical: None,
            armor_only_attack1_approximation: false,
            targets: outcomes,
        })
    }

    // Keep apply_target ABI explicit: current runtime owner, independent fence/stamp, exact actor/session/source and occurrence/policy facts are separate admission inputs.
    #[allow(clippy::too_many_arguments)]
    pub fn apply_target(
        &self,
        runtime: &mut ChannelRuntimeV1,
        vitals: &mut dyn PlayerLethalVitals,
        source: &SpellSource,
        proposal: &ProfileAbilityProposal,
        reader: &mut dyn SpellWorldReader,
        stamp: RuntimeWorkStamp,
        now: SemanticTimeMicros,
        forced: Option<(ExactActorRef, GameSessionId)>,
        fence: &ScopeRuntimeFence,
    ) -> Result<SpellOutcome, AttackError> {
        self.apply_target_anchored(
            runtime, vitals, source, proposal, reader, stamp, now, forced, fence, None,
        )
    }
    #[allow(clippy::too_many_arguments)]
    pub fn apply_target_anchored(
        &self,
        runtime: &mut ChannelRuntimeV1,
        vitals: &mut dyn PlayerLethalVitals,
        source: &SpellSource,
        proposal: &ProfileAbilityProposal,
        reader: &mut dyn SpellWorldReader,
        stamp: RuntimeWorkStamp,
        now: SemanticTimeMicros,
        forced: Option<(ExactActorRef, GameSessionId)>,
        fence: &ScopeRuntimeFence,
        anchor: Option<&SourcePositionAnchor>,
    ) -> Result<SpellOutcome, AttackError> {
        let prepared = self.prepare_target_anchored(
            runtime, source, proposal, reader, stamp, forced, now, anchor,
        )?;
        self.commit_prepared(
            runtime,
            vitals,
            source,
            proposal,
            prepared,
            now,
            Some(fence),
            stamp,
        )
    }
    #[allow(clippy::too_many_arguments)]
    pub fn apply_target_current(
        &self,
        runtime: &mut ChannelRuntimeV1,
        vitals: &mut dyn PlayerLethalVitals,
        source: &SpellSource,
        proposal: &ProfileAbilityProposal,
        reader: &mut dyn SpellWorldReader,
        stamp: RuntimeWorkStamp,
        now: SemanticTimeMicros,
        forced: Option<(ExactActorRef, GameSessionId)>,
        anchor: Option<&SourcePositionAnchor>,
    ) -> Result<SpellOutcome, AttackError> {
        let fence = runtime.owner_fence().map_err(|_| AttackError::StaleOwner)?;
        if !fence.accepts_stamp(stamp) {
            return Err(AttackError::StaleOwner);
        }
        if runtime.content_pin().server_artifact_digest() != source.content_digest {
            return Err(AttackError::ContentChanged);
        }
        if !runtime.matches_live_creature_identity(proposal.issuer, source.creature_key.as_bytes())
        {
            return Err(AttackError::StaleIssuer);
        }
        let prepared = self.prepare_target_anchored(
            runtime, source, proposal, reader, stamp, forced, now, anchor,
        )?;
        self.commit_prepared(
            runtime, vitals, source, proposal, prepared, now, None, stamp,
        )
    }
    // Current time is part of Hazard critical preflight alongside source, actor and policy facts.
    #[allow(clippy::too_many_arguments)]
    pub fn prepare_target(
        &self,
        runtime: &ChannelRuntimeV1,
        source: &SpellSource,
        proposal: &ProfileAbilityProposal,
        reader: &mut dyn SpellWorldReader,
        stamp: RuntimeWorkStamp,
        forced: Option<(ExactActorRef, GameSessionId)>,
        now: SemanticTimeMicros,
    ) -> Result<PreparedPlayerCast, AttackError> {
        self.prepare_target_anchored(runtime, source, proposal, reader, stamp, forced, now, None)
    }
    #[allow(clippy::too_many_arguments)]
    pub fn prepare_target_anchored(
        &self,
        runtime: &ChannelRuntimeV1,
        source: &SpellSource,
        proposal: &ProfileAbilityProposal,
        reader: &mut dyn SpellWorldReader,
        stamp: RuntimeWorkStamp,
        forced: Option<(ExactActorRef, GameSessionId)>,
        now: SemanticTimeMicros,
        anchor: Option<&SourcePositionAnchor>,
    ) -> Result<PreparedPlayerCast, AttackError> {
        let from = runtime
            .read_actor_position(proposal.issuer)
            .map_err(|_| AttackError::StaleIssuer)?;
        let to = runtime
            .read_actor_position(proposal.target)
            .map_err(|_| AttackError::StaleTarget)?;
        let captured = anchor
            .map(|anchor| anchor.current_position(runtime, source, proposal))
            .transpose()?;
        let fp = if source.uses_captured_directional_position() {
            from.position()
        } else {
            captured.unwrap_or(from.position())
        };
        let tp = captured.unwrap_or(to.position());
        if from.context() != to.context() || fp.floor != tp.floor {
            return Err(AttackError::OutOfRange);
        }
        let dx = i64::from(tp.x) - i64::from(fp.x);
        let dy = i64::from(tp.y) - i64::from(fp.y);
        if forced.is_none() && source.range != 0 && dx.abs().max(dy.abs()) > i64::from(source.range)
        {
            return Err(AttackError::OutOfRange);
        }
        let players = match forced {
            Some(player) => vec![player],
            None => reader
                .current_players(runtime, stamp)
                .ok_or(AttackError::MissingCombatFacts)?,
        };
        if players.len() > 64 {
            return Err(AttackError::LedgerFull);
        }
        let mut unique = std::collections::BTreeSet::new();
        if players
            .iter()
            .any(|(a, _)| !unique.insert(a.placement_identity()))
        {
            return Err(AttackError::InvalidPlan);
        }
        let facing = if source.area.is_some() && source.needs_direction {
            Some(
                reader
                    .current_facing(runtime, proposal.issuer, stamp)
                    .ok_or(AttackError::MissingCombatFacts)?,
            )
        } else {
            None
        };
        let tiles = source.target_tiles(fp, tp, facing)?;
        let mut presentation_tiles = Vec::new();
        let mut admitted = Vec::new();
        for (x, y, _) in tiles {
            match reader.tile_allowed(runtime, proposal.issuer, x, y, fp.floor, stamp) {
                None => return Err(AttackError::MissingCombatFacts),
                Some(false) => continue,
                Some(true) => {}
            }
            presentation_tiles.push((x, y, fp.floor));
            for (target, session) in &players {
                if source.area.is_none() && *target != proposal.target {
                    continue;
                }
                let pos = runtime
                    .read_actor_position(*target)
                    .map_err(|_| AttackError::StaleTarget)?;
                if pos.context() != from.context()
                    || pos.position().floor != fp.floor
                    || pos.position().x != x
                    || pos.position().y != y
                {
                    continue;
                }
                let ctrl = runtime
                    .player_control_facts(*target, *session)
                    .map_err(|_| AttackError::StaleTarget)?;
                if ctrl.control_loss.is_some() {
                    return Err(AttackError::StaleTarget);
                }
                let facts = reader
                    .combat(
                        runtime,
                        proposal.issuer,
                        *target,
                        *session,
                        source.element.as_deref(),
                        stamp,
                    )
                    .ok_or(AttackError::MissingCombatFacts)?;
                let a = facts.attack;
                if a.issuer != proposal.issuer
                    || a.target != *target
                    || a.session != *session
                    || a.revision == 0
                    || facts.multiplier_ppm > 10_000_000
                {
                    return Err(AttackError::InvalidPlan);
                }
                // Crystal 201189f combat.cpp:1626-1658,1980-1984 does not
                // reapply target-acquisition visibility to area or chain recipients.
                // A forced windup target alone is not a chain-recipient grant.
                let chain_recipient = forced.is_some() && source.chain.is_some();
                if (!a.visible
                    && source.area.is_none()
                    && !chain_recipient
                    && !source.dispel_invisible)
                    || a.issuer_pz
                    || a.target_pz
                    || a.issuer_protected
                    || a.target_protected
                {
                    continue;
                }
                if !source.conditions.is_empty() && facts.condition_policy.is_none() {
                    return Err(AttackError::MissingCombatFacts);
                }
                admitted.push((*target, *session, facts));
            }
        }
        admitted.sort_by_key(|(a, _, _)| a.placement_identity());
        admitted.dedup_by_key(|(a, _, _)| a.placement_identity());
        let root = GameplayDecisionRoot::from_bytes(source.content_digest);
        let digest = Sha256::new()
            .chain_update(b"oteryn:creature-damage-spell:v1")
            .chain_update(proposal.occurrence.id().as_str().as_bytes())
            .finalize();
        let mut id = [0; 16];
        id.copy_from_slice(&digest[..16]);
        let id = DecisionOccurrenceId::from_bytes(id);
        let draw = deterministic_decision_u64(&root, id, "damage_draw", source.entry_index as u64)
            .map_err(|_| AttackError::InvalidPlan)?;
        let requested =
            match reader.source_damage_draw(source.minimum, source.maximum, draw, None)? {
                Some(amount) => amount,
                None => u32::try_from(oteryn_gameplay_domain::domain::uniform_draw::uniform_draw(
                    draw,
                    i64::from(source.minimum),
                    i64::from(source.maximum),
                ))
                .map_err(|_| AttackError::InvalidPlan)?,
            };
        let critical_roll = source_overpower_roll(source, proposal)?;
        let spell_critical = source
            .critical
            .map(|policy| {
                policy
                    .draw(&root, id, source.entry_index as u64)
                    .map_err(|_| AttackError::InvalidPlan)
            })
            .transpose()?;
        let scale = |amount: u32| {
            // Resolve source critical damage before the encounter and wave multipliers.
            let amount =
                spell_critical.map_or(u64::from(amount), |event| event.apply_damage(amount));
            runtime
                .encounter_source_damage(proposal.issuer, amount, critical_roll)
                .map_err(|_| AttackError::NumericOverflow)
        };
        let (requested, soulpit_critical) = scale(requested)?;
        let requested = u32::try_from(requested).map_err(|_| AttackError::NumericOverflow)?;
        let source_critical = if runtime
            .soulpit_variant(proposal.issuer)
            .and_then(|tag| tag.boss)
            .is_some_and(|boss| {
                boss.ability == oteryn_gameplay_domain::domain::soulpit::BossAbility::Overpower
            }) {
            Some(crate::source_critical_baseline::SourceCriticalEvent {
                critical: soulpit_critical,
                bonus_basis_points: 2500,
                qualification: "Crystal201189f.Soulpit.Overpower",
            })
        } else {
            spell_critical
        };
        // Preflight every source/policy/geometry before the first HP mutation. HP commits are
        // independent per target, not a durable all-target transaction. Partial receipts retained.
        let mut prepared = Vec::new();
        for (target, session, facts) in admitted {
            let child = format!(
                "{}:target:{}",
                proposal.occurrence.id().as_str(),
                hex(&target.placement_identity())
            );
            let digest = Sha256::new()
                .chain_update(b"oteryn:creature-damage-spell-target:v1")
                .chain_update(child.as_bytes())
                .finalize();
            let mut child_id = [0; 16];
            child_id.copy_from_slice(&digest[..16]);
            let child_id = DecisionOccurrenceId::from_bytes(child_id);
            let armor = if source.armor {
                let (lo, hi) =
                    crate::creature_auto_attack::canonical_armor_bounds(facts.attack.armor)?;
                if lo == hi {
                    lo
                } else {
                    let d = deterministic_decision_u64(
                        &root,
                        child_id,
                        "armor_draw",
                        source.entry_index as u64,
                    )
                    .map_err(|_| AttackError::InvalidPlan)?;
                    u32::try_from(oteryn_gameplay_domain::domain::uniform_draw::uniform_draw(
                        d,
                        i64::from(lo),
                        i64::from(hi),
                    ))
                    .map_err(|_| AttackError::NumericOverflow)?
                }
            } else {
                0
            };
            let target_draw = deterministic_decision_u64(
                &root,
                child_id,
                "source_target_damage",
                source.entry_index as u64,
            )
            .map_err(|_| AttackError::InvalidPlan)?;
            let requested = match reader.source_damage_draw(
                source.minimum,
                source.maximum,
                target_draw,
                Some(target),
            )? {
                Some(amount) => {
                    u32::try_from(scale(amount)?.0).map_err(|_| AttackError::NumericOverflow)?
                }
                None => requested,
            };
            let reference_multiplier = monster_reference_level_damage_multiplier(
                source.reference_level,
                &source.reference_level_overrides,
                runtime
                    .read_actor_position(proposal.issuer)
                    .map_err(|_| AttackError::StaleIssuer)?
                    .position(),
                &facts.attack,
            );
            let requested_for_player = u32::try_from(
                u64::from(requested) * u64::from(reference_multiplier)
                    / u64::from(DAMAGE_MULTIPLIER_SCALE),
            )
            .map_err(|_| AttackError::NumericOverflow)?;
            let requested_for_player = reader
                .source_combat_component_damage(
                    runtime,
                    proposal.issuer,
                    target,
                    requested_for_player,
                    now.get(),
                    stamp,
                )
                .ok_or(AttackError::MissingCombatFacts)?;
            let hazard_draw = if source.element.as_deref() == Some("mana_drain") {
                0
            } else {
                (deterministic_decision_u64(
                    &root,
                    child_id,
                    "hazard_critical",
                    source.entry_index as u64,
                )
                .map_err(|_| AttackError::InvalidPlan)?
                    % 1_000_000) as u32
            };
            let prepared_hit = prepare_native_creature_player_hit(
                runtime,
                &facts,
                requested_for_player,
                armor,
                source.armor,
                source.element.as_deref(),
                hazard_draw,
                source_critical.is_some_and(|event| event.critical),
                now,
            )?;
            let blocked = prepared_hit.blocked;
            let hazard = prepared_hit.hazard;
            prepared
                .try_reserve(1)
                .map_err(|_| AttackError::LedgerFull)?;
            prepared.push(PreparedPlayerTarget {
                target,
                session,
                facts,
                amount: hazard.amount,
                base_damage: requested_for_player,
                dodge: None,
                blocked,
                hazard_critical: hazard.critical,
                child_id,
                occurrence: child,
            });
        }
        let presentation=source.presentation.as_ref().map(|details|SourcePresentationEvent{issuer:proposal.issuer,ability:source.ability.clone(),occurrence:proposal.occurrence.id().as_str().into(),content_digest:source.content_digest,stamp,tiles:presentation_tiles,source:details.clone(),qualification:if source.source_none_correction{"SOURCE_COMBAT_NONE_NO_HP_CORRECTION;NATIVE_PRESENTATION_PRODUCER_NETWORK_PENDING"}else{"NATIVE_PRESENTATION_PRODUCER_NETWORK_PENDING"}});
        let mut result = SpellOutcome {
            delayed_cast: None,
            source_variant: None,
            presentation,
            requested,
            source_critical,
            armor_only_attack1_approximation: source.armor,
            targets: Vec::new(),
        };
        result
            .targets
            .try_reserve(prepared.len())
            .map_err(|_| AttackError::LedgerFull)?;
        Ok(PreparedPlayerCast {
            result,
            targets: prepared,
        })
    }
    // Keep commit_prepared ABI explicit: current runtime owner, independent fence/stamp, exact actor/session/source and occurrence/policy facts are separate admission inputs.
    #[allow(clippy::too_many_arguments)]
    fn commit_prepared(
        &self,
        runtime: &mut ChannelRuntimeV1,
        vitals: &mut dyn PlayerLethalVitals,
        source: &SpellSource,
        proposal: &ProfileAbilityProposal,
        prepared: PreparedPlayerCast,
        now: SemanticTimeMicros,
        fence: Option<&ScopeRuntimeFence>,
        stamp: RuntimeWorkStamp,
    ) -> Result<SpellOutcome, AttackError> {
        let root = GameplayDecisionRoot::from_bytes(source.content_digest);
        let mut result = prepared.result;
        for PreparedPlayerTarget {
            target,
            session,
            facts,
            amount,
            base_damage,
            dodge,
            blocked,
            hazard_critical,
            child_id,
            occurrence,
        } in prepared.targets
        {
            // CHARM4-INCOMING-EFFECT-ORDER-V1: cancellation precedes every
            // mutation, reflection and attached effect. The source owner retains
            // this actual no-effect outcome, so retry cannot select a new result.
            if dodge.unwrap_or_else(|| {
                vitals.dodge_source_attack(runtime, proposal.issuer, target, session, &occurrence)
            }) {
                result.targets.push((
                    target,
                    Ok(SpellTargetOutcome {
                        damage: None,
                        mana: None,
                        condition_only_applied: false,
                    }),
                ));
                continue;
            }
            if (blocked || amount == 0)
                && source.element.as_deref() != Some("mana_drain")
                && !vitals.reflect_equipment_damage(
                    runtime,
                    proposal.issuer,
                    target,
                    session,
                    source.element.as_deref(),
                    amount,
                    format!("spell:{:?}:{}", source.list, source.entry_index).as_bytes(),
                    now,
                )
            {
                return Err(AttackError::MissingVitals);
            }
            if blocked {
                result.targets.push((
                    target,
                    Ok(SpellTargetOutcome {
                        damage: None,
                        mana: None,
                        condition_only_applied: false,
                    }),
                ));
                continue;
            }
            if source.dispel_invisible {
                let applied = match fence {
                    Some(fence) => vitals.remove_attack_invisibility(
                        runtime,
                        target,
                        session,
                        proposal.issuer,
                        now.get(),
                        fence,
                        stamp,
                    ),
                    None => vitals.remove_attack_invisibility_current(
                        runtime,
                        target,
                        session,
                        proposal.issuer,
                        now.get(),
                        stamp,
                    ),
                };
                result.targets.push((
                    target,
                    applied
                        .then_some(SpellTargetOutcome {
                            damage: None,
                            mana: None,
                            condition_only_applied: true,
                        })
                        .ok_or(AttackError::MissingVitals),
                ));
                continue;
            }
            if amount == 0 {
                let applied = if source.conditions.is_empty() {
                    Ok(SpellTargetOutcome {
                        damage: None,
                        mana: None,
                        condition_only_applied: false,
                    })
                } else {
                    let policy = facts
                        .condition_policy
                        .as_ref()
                        .ok_or(AttackError::MissingCombatFacts)?;
                    let af = ApplicationFacts {
                        now: now.get(),
                        base_speed: policy.base_speed,
                        mana_shield_capacity: 0,
                        target_reentry_protected: facts.attack.target_protected,
                        source_reentry_protected: facts.attack.issuer_protected,
                        target_is_player: true,
                        decision_root: &root,
                        occurrence: child_id,
                    };
                    let applied = match fence {
                        Some(fence) => vitals.apply_attack_conditions(
                            runtime,
                            target,
                            session,
                            &occurrence,
                            proposal.issuer,
                            &source.conditions,
                            &af,
                            &policy.immunities,
                            fence,
                            stamp,
                        ),
                        None => vitals.apply_attack_conditions_current(
                            runtime,
                            target,
                            session,
                            &occurrence,
                            proposal.issuer,
                            &source.conditions,
                            &af,
                            &policy.immunities,
                            stamp,
                        ),
                    };
                    applied
                        .then_some(SpellTargetOutcome {
                            damage: None,
                            mana: None,
                            condition_only_applied: true,
                        })
                        .ok_or(AttackError::MissingVitals)
                };
                result.targets.push((target, applied));
                continue;
            }
            if source.element.as_deref() == Some("mana_drain") {
                let outcome = vitals
                    .apply_source_mana_drain(
                        runtime,
                        proposal.issuer,
                        target,
                        session,
                        amount,
                        &occurrence,
                        now,
                    )
                    .map(|mana| SpellTargetOutcome {
                        damage: None,
                        mana: Some(mana),
                        condition_only_applied: false,
                    })
                    .ok_or(AttackError::MissingVitals);
                result.targets.push((target, outcome));
                continue;
            }
            let receipt = if source.conditions.is_empty() {
                vitals.apply_source_incoming_hit(
                    runtime,
                    proposal.issuer,
                    target,
                    session,
                    amount,
                    base_damage,
                    None,
                    crate::player_lethal::PlayerHitKind::from_element(source.element.as_deref()),
                    &occurrence,
                    now,
                    None,
                    Some(crate::player_lethal::SourceHitEquipment {
                        native_bite: false,
                        magnitude: amount,
                        element: source.element.as_deref(),
                        stream: format!("spell:{:?}:{}", source.list, source.entry_index)
                            .as_bytes(),
                    }),
                )
            } else {
                let policy = facts
                    .condition_policy
                    .as_ref()
                    .ok_or(AttackError::MissingCombatFacts)?;
                let af = ApplicationFacts {
                    now: now.get(),
                    base_speed: policy.base_speed,
                    mana_shield_capacity: 0,
                    target_reentry_protected: facts.attack.target_protected,
                    source_reentry_protected: facts.attack.issuer_protected,
                    target_is_player: true,
                    decision_root: &root,
                    occurrence: child_id,
                };
                vitals.apply_source_incoming_hit(
                    runtime,
                    proposal.issuer,
                    target,
                    session,
                    amount,
                    base_damage,
                    None,
                    crate::player_lethal::PlayerHitKind::from_element(source.element.as_deref()),
                    &occurrence,
                    now,
                    Some(crate::player_lethal::SourceHitConditions {
                        definitions: &source.conditions,
                        facts: &af,
                        immunities: &policy.immunities,
                        fence,
                        stamp,
                    }),
                    Some(crate::player_lethal::SourceHitEquipment {
                        native_bite: false,
                        magnitude: amount,
                        element: source.element.as_deref(),
                        stream: format!("spell:{:?}:{}", source.list, source.entry_index)
                            .as_bytes(),
                    }),
                )
            };
            if hazard_critical && receipt.is_some() {
                runtime
                    .record_hazard_critical(target, session, now.get())
                    .map_err(|_| AttackError::StaleTarget)?;
            }
            // A missing target vital is reported per target; do not throw away earlier real receipts.
            result.targets.push((
                target,
                receipt
                    .map(|damage| SpellTargetOutcome {
                        damage: Some(damage),
                        mana: None,
                        condition_only_applied: false,
                    })
                    .ok_or(AttackError::MissingVitals),
            ));
        }
        Ok(result)
    }
}
pub fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

const DEFENSE_VARIANT_SOURCE_BODY: &str = r##"[{"data":{"kind":"Ability","profile":{"details":{"kind":"Spell","needs_direction":false,"needs_target":false,"range_tiles":0,"variants":[{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-1","revision":"definition-r1"},{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-2","revision":"definition-r1"},{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-3","revision":"definition-r1"},{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-4","revision":"definition-r1"},{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-5","revision":"definition-r1"},{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-6","revision":"definition-r1"},{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-7","revision":"definition-r1"},{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-8","revision":"definition-r1"},{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-9","revision":"definition-r1"},{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-10","revision":"definition-r1"},{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-11","revision":"definition-r1"},{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-12","revision":"definition-r1"},{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-13","revision":"definition-r1"},{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-14","revision":"definition-r1"},{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-15","revision":"definition-r1"},{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-16","revision":"definition-r1"},{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-17","revision":"definition-r1"},{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-18","revision":"definition-r1"},{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-19","revision":"definition-r1"},{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-20","revision":"definition-r1"},{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-21","revision":"definition-r1"},{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-22","revision":"definition-r1"},{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-23","revision":"definition-r1"},{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-24","revision":"definition-r1"},{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-25","revision":"definition-r1"},{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-26","revision":"definition-r1"},{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-27","revision":"definition-r1"},{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-28","revision":"definition-r1"},{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-29","revision":"definition-r1"},{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-30","revision":"definition-r1"},{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-31","revision":"definition-r1"}]}}},"target":{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2","revision":"definition-r1"}},{"data":{"kind":"Ability","profile":{"details":{"area":{"north":["...xxx...","..xxxxx..",".xxxxxxx.","xxxxxxxxx","xxxxCxxxx","xxxxxxxxx",".xxxxxxx.","..xxxxx..","...xxx..."],"shape":"Matrix"},"effects":[{"effect":{"key":"oteryn:effect.spell.shock_head_skill_reducer_2.variant-1.effect-condition-1","operation":{"condition":{"attribute_modifiers":[{"attribute":"stat_magicpoints","mode":"PercentOfBase","value":20}],"condition_type":"attributes","lifetime":"FixedDuration"},"duration_ms":6000,"operation":"Condition"},"presentation":{"impact_asset_binding":"canary.appearance:effect/magic_red"}},"kind":"Inline"}],"kind":"Spell","needs_direction":false,"needs_target":false,"range_tiles":0}}},"target":{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-1","revision":"definition-r1"}},{"data":{"kind":"Ability","profile":{"details":{"area":{"north":["...xxx...","..xxxxx..",".xxxxxxx.","xxxxxxxxx","xxxxCxxxx","xxxxxxxxx",".xxxxxxx.","..xxxxx..","...xxx..."],"shape":"Matrix"},"effects":[{"effect":{"key":"oteryn:effect.spell.shock_head_skill_reducer_2.variant-10.effect-condition-1","operation":{"condition":{"attribute_modifiers":[{"attribute":"stat_magicpoints","mode":"PercentOfBase","value":29}],"condition_type":"attributes","lifetime":"FixedDuration"},"duration_ms":6000,"operation":"Condition"},"presentation":{"impact_asset_binding":"canary.appearance:effect/magic_red"}},"kind":"Inline"}],"kind":"Spell","needs_direction":false,"needs_target":false,"range_tiles":0}}},"target":{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-10","revision":"definition-r1"}},{"data":{"kind":"Ability","profile":{"details":{"area":{"north":["...xxx...","..xxxxx..",".xxxxxxx.","xxxxxxxxx","xxxxCxxxx","xxxxxxxxx",".xxxxxxx.","..xxxxx..","...xxx..."],"shape":"Matrix"},"effects":[{"effect":{"key":"oteryn:effect.spell.shock_head_skill_reducer_2.variant-11.effect-condition-1","operation":{"condition":{"attribute_modifiers":[{"attribute":"stat_magicpoints","mode":"PercentOfBase","value":30}],"condition_type":"attributes","lifetime":"FixedDuration"},"duration_ms":6000,"operation":"Condition"},"presentation":{"impact_asset_binding":"canary.appearance:effect/magic_red"}},"kind":"Inline"}],"kind":"Spell","needs_direction":false,"needs_target":false,"range_tiles":0}}},"target":{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-11","revision":"definition-r1"}},{"data":{"kind":"Ability","profile":{"details":{"area":{"north":["...xxx...","..xxxxx..",".xxxxxxx.","xxxxxxxxx","xxxxCxxxx","xxxxxxxxx",".xxxxxxx.","..xxxxx..","...xxx..."],"shape":"Matrix"},"effects":[{"effect":{"key":"oteryn:effect.spell.shock_head_skill_reducer_2.variant-12.effect-condition-1","operation":{"condition":{"attribute_modifiers":[{"attribute":"stat_magicpoints","mode":"PercentOfBase","value":31}],"condition_type":"attributes","lifetime":"FixedDuration"},"duration_ms":6000,"operation":"Condition"},"presentation":{"impact_asset_binding":"canary.appearance:effect/magic_red"}},"kind":"Inline"}],"kind":"Spell","needs_direction":false,"needs_target":false,"range_tiles":0}}},"target":{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-12","revision":"definition-r1"}},{"data":{"kind":"Ability","profile":{"details":{"area":{"north":["...xxx...","..xxxxx..",".xxxxxxx.","xxxxxxxxx","xxxxCxxxx","xxxxxxxxx",".xxxxxxx.","..xxxxx..","...xxx..."],"shape":"Matrix"},"effects":[{"effect":{"key":"oteryn:effect.spell.shock_head_skill_reducer_2.variant-13.effect-condition-1","operation":{"condition":{"attribute_modifiers":[{"attribute":"stat_magicpoints","mode":"PercentOfBase","value":32}],"condition_type":"attributes","lifetime":"FixedDuration"},"duration_ms":6000,"operation":"Condition"},"presentation":{"impact_asset_binding":"canary.appearance:effect/magic_red"}},"kind":"Inline"}],"kind":"Spell","needs_direction":false,"needs_target":false,"range_tiles":0}}},"target":{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-13","revision":"definition-r1"}},{"data":{"kind":"Ability","profile":{"details":{"area":{"north":["...xxx...","..xxxxx..",".xxxxxxx.","xxxxxxxxx","xxxxCxxxx","xxxxxxxxx",".xxxxxxx.","..xxxxx..","...xxx..."],"shape":"Matrix"},"effects":[{"effect":{"key":"oteryn:effect.spell.shock_head_skill_reducer_2.variant-14.effect-condition-1","operation":{"condition":{"attribute_modifiers":[{"attribute":"stat_magicpoints","mode":"PercentOfBase","value":33}],"condition_type":"attributes","lifetime":"FixedDuration"},"duration_ms":6000,"operation":"Condition"},"presentation":{"impact_asset_binding":"canary.appearance:effect/magic_red"}},"kind":"Inline"}],"kind":"Spell","needs_direction":false,"needs_target":false,"range_tiles":0}}},"target":{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-14","revision":"definition-r1"}},{"data":{"kind":"Ability","profile":{"details":{"area":{"north":["...xxx...","..xxxxx..",".xxxxxxx.","xxxxxxxxx","xxxxCxxxx","xxxxxxxxx",".xxxxxxx.","..xxxxx..","...xxx..."],"shape":"Matrix"},"effects":[{"effect":{"key":"oteryn:effect.spell.shock_head_skill_reducer_2.variant-15.effect-condition-1","operation":{"condition":{"attribute_modifiers":[{"attribute":"stat_magicpoints","mode":"PercentOfBase","value":34}],"condition_type":"attributes","lifetime":"FixedDuration"},"duration_ms":6000,"operation":"Condition"},"presentation":{"impact_asset_binding":"canary.appearance:effect/magic_red"}},"kind":"Inline"}],"kind":"Spell","needs_direction":false,"needs_target":false,"range_tiles":0}}},"target":{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-15","revision":"definition-r1"}},{"data":{"kind":"Ability","profile":{"details":{"area":{"north":["...xxx...","..xxxxx..",".xxxxxxx.","xxxxxxxxx","xxxxCxxxx","xxxxxxxxx",".xxxxxxx.","..xxxxx..","...xxx..."],"shape":"Matrix"},"effects":[{"effect":{"key":"oteryn:effect.spell.shock_head_skill_reducer_2.variant-16.effect-condition-1","operation":{"condition":{"attribute_modifiers":[{"attribute":"stat_magicpoints","mode":"PercentOfBase","value":35}],"condition_type":"attributes","lifetime":"FixedDuration"},"duration_ms":6000,"operation":"Condition"},"presentation":{"impact_asset_binding":"canary.appearance:effect/magic_red"}},"kind":"Inline"}],"kind":"Spell","needs_direction":false,"needs_target":false,"range_tiles":0}}},"target":{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-16","revision":"definition-r1"}},{"data":{"kind":"Ability","profile":{"details":{"area":{"north":["...xxx...","..xxxxx..",".xxxxxxx.","xxxxxxxxx","xxxxCxxxx","xxxxxxxxx",".xxxxxxx.","..xxxxx..","...xxx..."],"shape":"Matrix"},"effects":[{"effect":{"key":"oteryn:effect.spell.shock_head_skill_reducer_2.variant-17.effect-condition-1","operation":{"condition":{"attribute_modifiers":[{"attribute":"stat_magicpoints","mode":"PercentOfBase","value":36}],"condition_type":"attributes","lifetime":"FixedDuration"},"duration_ms":6000,"operation":"Condition"},"presentation":{"impact_asset_binding":"canary.appearance:effect/magic_red"}},"kind":"Inline"}],"kind":"Spell","needs_direction":false,"needs_target":false,"range_tiles":0}}},"target":{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-17","revision":"definition-r1"}},{"data":{"kind":"Ability","profile":{"details":{"area":{"north":["...xxx...","..xxxxx..",".xxxxxxx.","xxxxxxxxx","xxxxCxxxx","xxxxxxxxx",".xxxxxxx.","..xxxxx..","...xxx..."],"shape":"Matrix"},"effects":[{"effect":{"key":"oteryn:effect.spell.shock_head_skill_reducer_2.variant-18.effect-condition-1","operation":{"condition":{"attribute_modifiers":[{"attribute":"stat_magicpoints","mode":"PercentOfBase","value":37}],"condition_type":"attributes","lifetime":"FixedDuration"},"duration_ms":6000,"operation":"Condition"},"presentation":{"impact_asset_binding":"canary.appearance:effect/magic_red"}},"kind":"Inline"}],"kind":"Spell","needs_direction":false,"needs_target":false,"range_tiles":0}}},"target":{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-18","revision":"definition-r1"}},{"data":{"kind":"Ability","profile":{"details":{"area":{"north":["...xxx...","..xxxxx..",".xxxxxxx.","xxxxxxxxx","xxxxCxxxx","xxxxxxxxx",".xxxxxxx.","..xxxxx..","...xxx..."],"shape":"Matrix"},"effects":[{"effect":{"key":"oteryn:effect.spell.shock_head_skill_reducer_2.variant-19.effect-condition-1","operation":{"condition":{"attribute_modifiers":[{"attribute":"stat_magicpoints","mode":"PercentOfBase","value":38}],"condition_type":"attributes","lifetime":"FixedDuration"},"duration_ms":6000,"operation":"Condition"},"presentation":{"impact_asset_binding":"canary.appearance:effect/magic_red"}},"kind":"Inline"}],"kind":"Spell","needs_direction":false,"needs_target":false,"range_tiles":0}}},"target":{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-19","revision":"definition-r1"}},{"data":{"kind":"Ability","profile":{"details":{"area":{"north":["...xxx...","..xxxxx..",".xxxxxxx.","xxxxxxxxx","xxxxCxxxx","xxxxxxxxx",".xxxxxxx.","..xxxxx..","...xxx..."],"shape":"Matrix"},"effects":[{"effect":{"key":"oteryn:effect.spell.shock_head_skill_reducer_2.variant-2.effect-condition-1","operation":{"condition":{"attribute_modifiers":[{"attribute":"stat_magicpoints","mode":"PercentOfBase","value":21}],"condition_type":"attributes","lifetime":"FixedDuration"},"duration_ms":6000,"operation":"Condition"},"presentation":{"impact_asset_binding":"canary.appearance:effect/magic_red"}},"kind":"Inline"}],"kind":"Spell","needs_direction":false,"needs_target":false,"range_tiles":0}}},"target":{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-2","revision":"definition-r1"}},{"data":{"kind":"Ability","profile":{"details":{"area":{"north":["...xxx...","..xxxxx..",".xxxxxxx.","xxxxxxxxx","xxxxCxxxx","xxxxxxxxx",".xxxxxxx.","..xxxxx..","...xxx..."],"shape":"Matrix"},"effects":[{"effect":{"key":"oteryn:effect.spell.shock_head_skill_reducer_2.variant-20.effect-condition-1","operation":{"condition":{"attribute_modifiers":[{"attribute":"stat_magicpoints","mode":"PercentOfBase","value":39}],"condition_type":"attributes","lifetime":"FixedDuration"},"duration_ms":6000,"operation":"Condition"},"presentation":{"impact_asset_binding":"canary.appearance:effect/magic_red"}},"kind":"Inline"}],"kind":"Spell","needs_direction":false,"needs_target":false,"range_tiles":0}}},"target":{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-20","revision":"definition-r1"}},{"data":{"kind":"Ability","profile":{"details":{"area":{"north":["...xxx...","..xxxxx..",".xxxxxxx.","xxxxxxxxx","xxxxCxxxx","xxxxxxxxx",".xxxxxxx.","..xxxxx..","...xxx..."],"shape":"Matrix"},"effects":[{"effect":{"key":"oteryn:effect.spell.shock_head_skill_reducer_2.variant-21.effect-condition-1","operation":{"condition":{"attribute_modifiers":[{"attribute":"stat_magicpoints","mode":"PercentOfBase","value":40}],"condition_type":"attributes","lifetime":"FixedDuration"},"duration_ms":6000,"operation":"Condition"},"presentation":{"impact_asset_binding":"canary.appearance:effect/magic_red"}},"kind":"Inline"}],"kind":"Spell","needs_direction":false,"needs_target":false,"range_tiles":0}}},"target":{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-21","revision":"definition-r1"}},{"data":{"kind":"Ability","profile":{"details":{"area":{"north":["...xxx...","..xxxxx..",".xxxxxxx.","xxxxxxxxx","xxxxCxxxx","xxxxxxxxx",".xxxxxxx.","..xxxxx..","...xxx..."],"shape":"Matrix"},"effects":[{"effect":{"key":"oteryn:effect.spell.shock_head_skill_reducer_2.variant-22.effect-condition-1","operation":{"condition":{"attribute_modifiers":[{"attribute":"stat_magicpoints","mode":"PercentOfBase","value":41}],"condition_type":"attributes","lifetime":"FixedDuration"},"duration_ms":6000,"operation":"Condition"},"presentation":{"impact_asset_binding":"canary.appearance:effect/magic_red"}},"kind":"Inline"}],"kind":"Spell","needs_direction":false,"needs_target":false,"range_tiles":0}}},"target":{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-22","revision":"definition-r1"}},{"data":{"kind":"Ability","profile":{"details":{"area":{"north":["...xxx...","..xxxxx..",".xxxxxxx.","xxxxxxxxx","xxxxCxxxx","xxxxxxxxx",".xxxxxxx.","..xxxxx..","...xxx..."],"shape":"Matrix"},"effects":[{"effect":{"key":"oteryn:effect.spell.shock_head_skill_reducer_2.variant-23.effect-condition-1","operation":{"condition":{"attribute_modifiers":[{"attribute":"stat_magicpoints","mode":"PercentOfBase","value":42}],"condition_type":"attributes","lifetime":"FixedDuration"},"duration_ms":6000,"operation":"Condition"},"presentation":{"impact_asset_binding":"canary.appearance:effect/magic_red"}},"kind":"Inline"}],"kind":"Spell","needs_direction":false,"needs_target":false,"range_tiles":0}}},"target":{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-23","revision":"definition-r1"}},{"data":{"kind":"Ability","profile":{"details":{"area":{"north":["...xxx...","..xxxxx..",".xxxxxxx.","xxxxxxxxx","xxxxCxxxx","xxxxxxxxx",".xxxxxxx.","..xxxxx..","...xxx..."],"shape":"Matrix"},"effects":[{"effect":{"key":"oteryn:effect.spell.shock_head_skill_reducer_2.variant-24.effect-condition-1","operation":{"condition":{"attribute_modifiers":[{"attribute":"stat_magicpoints","mode":"PercentOfBase","value":43}],"condition_type":"attributes","lifetime":"FixedDuration"},"duration_ms":6000,"operation":"Condition"},"presentation":{"impact_asset_binding":"canary.appearance:effect/magic_red"}},"kind":"Inline"}],"kind":"Spell","needs_direction":false,"needs_target":false,"range_tiles":0}}},"target":{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-24","revision":"definition-r1"}},{"data":{"kind":"Ability","profile":{"details":{"area":{"north":["...xxx...","..xxxxx..",".xxxxxxx.","xxxxxxxxx","xxxxCxxxx","xxxxxxxxx",".xxxxxxx.","..xxxxx..","...xxx..."],"shape":"Matrix"},"effects":[{"effect":{"key":"oteryn:effect.spell.shock_head_skill_reducer_2.variant-25.effect-condition-1","operation":{"condition":{"attribute_modifiers":[{"attribute":"stat_magicpoints","mode":"PercentOfBase","value":44}],"condition_type":"attributes","lifetime":"FixedDuration"},"duration_ms":6000,"operation":"Condition"},"presentation":{"impact_asset_binding":"canary.appearance:effect/magic_red"}},"kind":"Inline"}],"kind":"Spell","needs_direction":false,"needs_target":false,"range_tiles":0}}},"target":{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-25","revision":"definition-r1"}},{"data":{"kind":"Ability","profile":{"details":{"area":{"north":["...xxx...","..xxxxx..",".xxxxxxx.","xxxxxxxxx","xxxxCxxxx","xxxxxxxxx",".xxxxxxx.","..xxxxx..","...xxx..."],"shape":"Matrix"},"effects":[{"effect":{"key":"oteryn:effect.spell.shock_head_skill_reducer_2.variant-26.effect-condition-1","operation":{"condition":{"attribute_modifiers":[{"attribute":"stat_magicpoints","mode":"PercentOfBase","value":45}],"condition_type":"attributes","lifetime":"FixedDuration"},"duration_ms":6000,"operation":"Condition"},"presentation":{"impact_asset_binding":"canary.appearance:effect/magic_red"}},"kind":"Inline"}],"kind":"Spell","needs_direction":false,"needs_target":false,"range_tiles":0}}},"target":{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-26","revision":"definition-r1"}},{"data":{"kind":"Ability","profile":{"details":{"area":{"north":["...xxx...","..xxxxx..",".xxxxxxx.","xxxxxxxxx","xxxxCxxxx","xxxxxxxxx",".xxxxxxx.","..xxxxx..","...xxx..."],"shape":"Matrix"},"effects":[{"effect":{"key":"oteryn:effect.spell.shock_head_skill_reducer_2.variant-27.effect-condition-1","operation":{"condition":{"attribute_modifiers":[{"attribute":"stat_magicpoints","mode":"PercentOfBase","value":46}],"condition_type":"attributes","lifetime":"FixedDuration"},"duration_ms":6000,"operation":"Condition"},"presentation":{"impact_asset_binding":"canary.appearance:effect/magic_red"}},"kind":"Inline"}],"kind":"Spell","needs_direction":false,"needs_target":false,"range_tiles":0}}},"target":{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-27","revision":"definition-r1"}},{"data":{"kind":"Ability","profile":{"details":{"area":{"north":["...xxx...","..xxxxx..",".xxxxxxx.","xxxxxxxxx","xxxxCxxxx","xxxxxxxxx",".xxxxxxx.","..xxxxx..","...xxx..."],"shape":"Matrix"},"effects":[{"effect":{"key":"oteryn:effect.spell.shock_head_skill_reducer_2.variant-28.effect-condition-1","operation":{"condition":{"attribute_modifiers":[{"attribute":"stat_magicpoints","mode":"PercentOfBase","value":47}],"condition_type":"attributes","lifetime":"FixedDuration"},"duration_ms":6000,"operation":"Condition"},"presentation":{"impact_asset_binding":"canary.appearance:effect/magic_red"}},"kind":"Inline"}],"kind":"Spell","needs_direction":false,"needs_target":false,"range_tiles":0}}},"target":{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-28","revision":"definition-r1"}},{"data":{"kind":"Ability","profile":{"details":{"area":{"north":["...xxx...","..xxxxx..",".xxxxxxx.","xxxxxxxxx","xxxxCxxxx","xxxxxxxxx",".xxxxxxx.","..xxxxx..","...xxx..."],"shape":"Matrix"},"effects":[{"effect":{"key":"oteryn:effect.spell.shock_head_skill_reducer_2.variant-29.effect-condition-1","operation":{"condition":{"attribute_modifiers":[{"attribute":"stat_magicpoints","mode":"PercentOfBase","value":48}],"condition_type":"attributes","lifetime":"FixedDuration"},"duration_ms":6000,"operation":"Condition"},"presentation":{"impact_asset_binding":"canary.appearance:effect/magic_red"}},"kind":"Inline"}],"kind":"Spell","needs_direction":false,"needs_target":false,"range_tiles":0}}},"target":{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-29","revision":"definition-r1"}},{"data":{"kind":"Ability","profile":{"details":{"area":{"north":["...xxx...","..xxxxx..",".xxxxxxx.","xxxxxxxxx","xxxxCxxxx","xxxxxxxxx",".xxxxxxx.","..xxxxx..","...xxx..."],"shape":"Matrix"},"effects":[{"effect":{"key":"oteryn:effect.spell.shock_head_skill_reducer_2.variant-3.effect-condition-1","operation":{"condition":{"attribute_modifiers":[{"attribute":"stat_magicpoints","mode":"PercentOfBase","value":22}],"condition_type":"attributes","lifetime":"FixedDuration"},"duration_ms":6000,"operation":"Condition"},"presentation":{"impact_asset_binding":"canary.appearance:effect/magic_red"}},"kind":"Inline"}],"kind":"Spell","needs_direction":false,"needs_target":false,"range_tiles":0}}},"target":{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-3","revision":"definition-r1"}},{"data":{"kind":"Ability","profile":{"details":{"area":{"north":["...xxx...","..xxxxx..",".xxxxxxx.","xxxxxxxxx","xxxxCxxxx","xxxxxxxxx",".xxxxxxx.","..xxxxx..","...xxx..."],"shape":"Matrix"},"effects":[{"effect":{"key":"oteryn:effect.spell.shock_head_skill_reducer_2.variant-30.effect-condition-1","operation":{"condition":{"attribute_modifiers":[{"attribute":"stat_magicpoints","mode":"PercentOfBase","value":49}],"condition_type":"attributes","lifetime":"FixedDuration"},"duration_ms":6000,"operation":"Condition"},"presentation":{"impact_asset_binding":"canary.appearance:effect/magic_red"}},"kind":"Inline"}],"kind":"Spell","needs_direction":false,"needs_target":false,"range_tiles":0}}},"target":{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-30","revision":"definition-r1"}},{"data":{"kind":"Ability","profile":{"details":{"area":{"north":["...xxx...","..xxxxx..",".xxxxxxx.","xxxxxxxxx","xxxxCxxxx","xxxxxxxxx",".xxxxxxx.","..xxxxx..","...xxx..."],"shape":"Matrix"},"effects":[{"effect":{"key":"oteryn:effect.spell.shock_head_skill_reducer_2.variant-31.effect-condition-1","operation":{"condition":{"attribute_modifiers":[{"attribute":"stat_magicpoints","mode":"PercentOfBase","value":50}],"condition_type":"attributes","lifetime":"FixedDuration"},"duration_ms":6000,"operation":"Condition"},"presentation":{"impact_asset_binding":"canary.appearance:effect/magic_red"}},"kind":"Inline"}],"kind":"Spell","needs_direction":false,"needs_target":false,"range_tiles":0}}},"target":{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-31","revision":"definition-r1"}},{"data":{"kind":"Ability","profile":{"details":{"area":{"north":["...xxx...","..xxxxx..",".xxxxxxx.","xxxxxxxxx","xxxxCxxxx","xxxxxxxxx",".xxxxxxx.","..xxxxx..","...xxx..."],"shape":"Matrix"},"effects":[{"effect":{"key":"oteryn:effect.spell.shock_head_skill_reducer_2.variant-4.effect-condition-1","operation":{"condition":{"attribute_modifiers":[{"attribute":"stat_magicpoints","mode":"PercentOfBase","value":23}],"condition_type":"attributes","lifetime":"FixedDuration"},"duration_ms":6000,"operation":"Condition"},"presentation":{"impact_asset_binding":"canary.appearance:effect/magic_red"}},"kind":"Inline"}],"kind":"Spell","needs_direction":false,"needs_target":false,"range_tiles":0}}},"target":{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-4","revision":"definition-r1"}},{"data":{"kind":"Ability","profile":{"details":{"area":{"north":["...xxx...","..xxxxx..",".xxxxxxx.","xxxxxxxxx","xxxxCxxxx","xxxxxxxxx",".xxxxxxx.","..xxxxx..","...xxx..."],"shape":"Matrix"},"effects":[{"effect":{"key":"oteryn:effect.spell.shock_head_skill_reducer_2.variant-5.effect-condition-1","operation":{"condition":{"attribute_modifiers":[{"attribute":"stat_magicpoints","mode":"PercentOfBase","value":24}],"condition_type":"attributes","lifetime":"FixedDuration"},"duration_ms":6000,"operation":"Condition"},"presentation":{"impact_asset_binding":"canary.appearance:effect/magic_red"}},"kind":"Inline"}],"kind":"Spell","needs_direction":false,"needs_target":false,"range_tiles":0}}},"target":{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-5","revision":"definition-r1"}},{"data":{"kind":"Ability","profile":{"details":{"area":{"north":["...xxx...","..xxxxx..",".xxxxxxx.","xxxxxxxxx","xxxxCxxxx","xxxxxxxxx",".xxxxxxx.","..xxxxx..","...xxx..."],"shape":"Matrix"},"effects":[{"effect":{"key":"oteryn:effect.spell.shock_head_skill_reducer_2.variant-6.effect-condition-1","operation":{"condition":{"attribute_modifiers":[{"attribute":"stat_magicpoints","mode":"PercentOfBase","value":25}],"condition_type":"attributes","lifetime":"FixedDuration"},"duration_ms":6000,"operation":"Condition"},"presentation":{"impact_asset_binding":"canary.appearance:effect/magic_red"}},"kind":"Inline"}],"kind":"Spell","needs_direction":false,"needs_target":false,"range_tiles":0}}},"target":{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-6","revision":"definition-r1"}},{"data":{"kind":"Ability","profile":{"details":{"area":{"north":["...xxx...","..xxxxx..",".xxxxxxx.","xxxxxxxxx","xxxxCxxxx","xxxxxxxxx",".xxxxxxx.","..xxxxx..","...xxx..."],"shape":"Matrix"},"effects":[{"effect":{"key":"oteryn:effect.spell.shock_head_skill_reducer_2.variant-7.effect-condition-1","operation":{"condition":{"attribute_modifiers":[{"attribute":"stat_magicpoints","mode":"PercentOfBase","value":26}],"condition_type":"attributes","lifetime":"FixedDuration"},"duration_ms":6000,"operation":"Condition"},"presentation":{"impact_asset_binding":"canary.appearance:effect/magic_red"}},"kind":"Inline"}],"kind":"Spell","needs_direction":false,"needs_target":false,"range_tiles":0}}},"target":{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-7","revision":"definition-r1"}},{"data":{"kind":"Ability","profile":{"details":{"area":{"north":["...xxx...","..xxxxx..",".xxxxxxx.","xxxxxxxxx","xxxxCxxxx","xxxxxxxxx",".xxxxxxx.","..xxxxx..","...xxx..."],"shape":"Matrix"},"effects":[{"effect":{"key":"oteryn:effect.spell.shock_head_skill_reducer_2.variant-8.effect-condition-1","operation":{"condition":{"attribute_modifiers":[{"attribute":"stat_magicpoints","mode":"PercentOfBase","value":27}],"condition_type":"attributes","lifetime":"FixedDuration"},"duration_ms":6000,"operation":"Condition"},"presentation":{"impact_asset_binding":"canary.appearance:effect/magic_red"}},"kind":"Inline"}],"kind":"Spell","needs_direction":false,"needs_target":false,"range_tiles":0}}},"target":{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-8","revision":"definition-r1"}},{"data":{"kind":"Ability","profile":{"details":{"area":{"north":["...xxx...","..xxxxx..",".xxxxxxx.","xxxxxxxxx","xxxxCxxxx","xxxxxxxxx",".xxxxxxx.","..xxxxx..","...xxx..."],"shape":"Matrix"},"effects":[{"effect":{"key":"oteryn:effect.spell.shock_head_skill_reducer_2.variant-9.effect-condition-1","operation":{"condition":{"attribute_modifiers":[{"attribute":"stat_magicpoints","mode":"PercentOfBase","value":28}],"condition_type":"attributes","lifetime":"FixedDuration"},"duration_ms":6000,"operation":"Condition"},"presentation":{"impact_asset_binding":"canary.appearance:effect/magic_red"}},"kind":"Inline"}],"kind":"Spell","needs_direction":false,"needs_target":false,"range_tiles":0}}},"target":{"family":"Ability","key":"oteryn:ability.spell.shock_head_skill_reducer_2.variant-9","revision":"definition-r1"}}]"##;

pub type WindupCastResults = Result<Vec<(Ref, Result<SpellOutcome, AttackError>)>, AttackError>;

fn source_overpower_roll(
    source: &SpellSource,
    proposal: &ProfileAbilityProposal,
) -> Result<u8, AttackError> {
    let root = GameplayDecisionRoot::from_bytes(source.content_digest);
    let digest = Sha256::new()
        .chain_update(b"oteryn:creature-damage-spell:v1")
        .chain_update(proposal.occurrence.id().as_str().as_bytes())
        .finalize();
    let mut id = [0; 16];
    id.copy_from_slice(&digest[..16]);
    let draw = deterministic_decision_u64(
        &root,
        DecisionOccurrenceId::from_bytes(id),
        "soulpit_overpower",
        source.entry_index as u64,
    )
    .map_err(|_| AttackError::InvalidPlan)?;
    Ok(oteryn_gameplay_domain::domain::uniform_draw::uniform_draw(draw, 1, 100) as u8)
}

#[cfg(test)]
mod dark_torturer_tests {
    use super::{ConditionValues, Data, SpellSource};
    use crate::content::native_gameplay::CreatureProfilesDocument;
    use oteryn_gameplay_domain::domain::condition::attributes::CombatSkill;

    #[test]
    fn dark_torturer_cone_rolls_every_documented_shielding_value()
    -> Result<(), Box<dyn std::error::Error>> {
        let input = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../content/creatures/definitions/spell-native-profiles.json"
        ))?;
        let profiles: CreatureProfilesDocument = serde_json::from_slice(&input)?;
        let creature = profiles
            .records
            .iter()
            .find(|record| record.profile.target.key == "oteryn:creature.dark_torturer")
            .ok_or("Dark Torturer profile")?;
        let Some(Data::Behavior(behavior)) =
            creature.behavior.as_ref().map(|profile| &profile.data)
        else {
            return Err("Dark Torturer behaviour".into());
        };
        let entry = behavior
            .attacks
            .iter()
            .position(|attack| {
                attack.ability.key == "oteryn:ability.spell.dark_torturer_skill_reducer"
            })
            .ok_or("Dark Torturer cone schedule")?;
        let definitions = creature
            .attack_definitions
            .as_ref()
            .ok_or("Dark Torturer attack definitions")?;
        let source = SpellSource::from_native(
            &creature.profile.target,
            entry,
            &definitions.records,
            &definitions.profiles,
            [0; 32],
        )
        .map_err(|error| format!("{error:?}"))?;

        assert_eq!(source.variants.len(), (5..=40).count());
        for (variant, remaining) in source.variants.iter().zip(5..=40) {
            let variant = variant.as_ref().map_err(|error| format!("{error:?}"))?;
            let [condition] = variant.conditions.as_slice() else {
                return Err("one condition per cone variant".into());
            };
            let ConditionValues::SourceAttributes {
                modifiers,
                duration_ms,
            } = condition.values()
            else {
                return Err("shielding attribute condition".into());
            };
            assert_eq!(
                modifiers.combat_skill(CombatSkill::Shield, 100),
                Some(remaining)
            );
            assert_eq!(duration_ms, 4_000);
        }
        Ok(())
    }
}
