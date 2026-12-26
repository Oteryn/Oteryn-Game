//! Mirror of `gameplay_transport::attack::drain` in `oteryn-gameplay-dispatch`.

use crate::ability::creature_bite::CreatureBiteVitals;
use crate::combat_attack::{AttackConstants, SwingPoll, player_fist_formula, player_melee_formula};
use crate::content::QualifiedNativeEntryRoom;
use crate::content::native_gameplay::NativeGameplayState;
use crate::foundation::GameSessionId;
use crate::foundation::{ChannelRuntimeV1, CommandRef, ExactActorRef, MovementLocalPosition};
use crate::gameplay_transport::attack::skill_training::{
    TrainingDue, swing_block, swing_family, train_hit,
};
use crate::gameplay_transport::attack::swing_ability_occurrence;
use crate::gameplay_transport::attack::{equipped_offence, ranged, swing_occurrence};
use crate::gameplay_transport::host::{CombatHost, CombatOwner};
use crate::gameplay_transport::pvp_live::StagedPvpEquipment;
use crate::spell::cast::SwingSkills;
use crate::spell::combat_execution::actor_atom;
use crate::spell::formula::FormulaInputs;
use crate::world_runtime::LocalObjectRuntime;
use oteryn_gameplay_combat_rules::attack::formulas::player_monk_formula;
use oteryn_gameplay_combat_rules::elite_bounty;
use oteryn_gameplay_combat_rules::resolution::equipped_offence::EquippedOffence;
use oteryn_gameplay_combat_rules::resolution::{SwingWeapon, swing_mitigated};
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::attack::drain::SelectedSwing;
use oteryn_gameplay_dispatch_core::gameplay_transport::attack::drain::{CompanionHit, PvpSwing};
use oteryn_gameplay_dispatch_core::gameplay_transport::attack::entries::SwingCaller;
use oteryn_gameplay_dispatch_core::gameplay_transport::attack::equipped_offence::HitModifiers;
use oteryn_gameplay_dispatch_core::gameplay_transport::attack::player_block::PvpBlock;
use oteryn_gameplay_dispatch_core::gameplay_transport::attack::shared_experience::aggressive_monster;
use oteryn_gameplay_dispatch_core::gameplay_transport::attack::{
    ActorAttack, ChannelAttackStates, WeaponFacts, creature_blow, in_protection_zone,
    pacified_applied_since, swing_draw, target_facts,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::node_metrics::RuntimeGuard;
use oteryn_gameplay_items::equipment_effects::apply_protection;
use oteryn_gameplay_progression::hit_training::HitBlock;
use oteryn_gameplay_social_rules::shared_experience::SharedExperienceActivity;
use oteryn_simulation_determinism::{GameplayDecisionRoot, SemanticTimeMicros};
use std::collections::BTreeMap;
use std::sync::Arc;
use tokio::time::Instant;
pub mod melee_damage;
pub mod swing_skip;

pub type PvpEquipment = BTreeMap<[u8; 16], StagedPvpEquipment>;

// Inspect a clone: a missing source name read must not consume the real swing
// deadline/ordinal or draw any RNG. Cleave uses its existing exact target selector.
#[allow(clippy::result_unit_err)]
pub fn native_health_swing_targets(
    entry: &ActorAttack,
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    room: &QualifiedNativeEntryRoom,
    digest: [u8; 32],
    now: SemanticTimeMicros,
    constants: &AttackConstants,
) -> Result<Vec<ExactActorRef>, ()> {
    let mut targets = swing_candidate_targets(entry, runtime, states, room, digest, now, constants);
    targets.retain(|target| runtime.contains_live_creature(*target));
    let mut required = Vec::new();
    for target in targets {
        if runtime.companion_snapshot(target).is_err() {
            let key = std::str::from_utf8(
                runtime
                    .current_live_creature_identity(target)
                    .map_err(|_| ())?,
            )
            .map_err(|_| ())?;
            if crate::content::native_monster_callbacks::requires_native_health_event(key) {
                return Err(());
            }
            continue;
        }
        if runtime.native_health_event(target).map_err(|_| ())?.is_some_and(|event| {
            event.kind() == crate::content::native_monster_callbacks::NativeHealthEventKind::HealthForgotten
        }) && !required.contains(&target) {
            required.push(target);
        }
    }
    Ok(required)
}

pub fn swing_candidate_targets(
    entry: &ActorAttack,
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    room: &QualifiedNativeEntryRoom,
    digest: [u8; 32],
    now: SemanticTimeMicros,
    constants: &AttackConstants,
) -> Vec<ExactActorRef> {
    // A held swing that is not yet due selects nothing; skip the clone and preview.
    if entry
        .state
        .next_due(constants.attack_interval_micros())
        .is_some_and(|due| now < due)
    {
        return Vec::new();
    }
    let mut preview = entry.clone();
    let Some(selected) = select_swing(&mut preview, runtime, states, room, digest, now, constants)
    else {
        return Vec::new();
    };
    let mut targets = equipped_offence::cleave_targets(&preview, &selected, runtime, room, now);
    targets.extend(ranged::possible_area_targets(
        &preview, &selected, runtime, room, now,
    ));
    targets.push(selected.target);
    targets
}

/// Identify the exact held target and command that require Soul War caster DATA.
pub fn soul_war_swing_source(
    entry: &ActorAttack,
    runtime: &ChannelRuntimeV1,
    content: &NativeGameplayState,
    now: SemanticTimeMicros,
    constants: &AttackConstants,
) -> Option<(ExactActorRef, CommandRef)> {
    let (target, lineage) = entry.state.held_target_lineage()?;
    if entry
        .state
        .next_due(constants.attack_interval_micros())
        .is_some_and(|due| due > now)
        || !content.qualifies_soul_war_callbacks(runtime.content_pin().server_artifact_digest())
        || runtime
            .player_control_facts(entry.actor, entry.session)
            .ok()?
            .control_loss
            .is_some()
    {
        return None;
    }
    let snapshot = runtime.companion_snapshot(target).ok()?;
    content.policies().soul_war_health_policy(
        &snapshot.state.policy.definition_key,
        &snapshot.state.policy.definition_revision,
    )?;
    Some((target, lineage))
}

#[allow(clippy::result_unit_err)]
pub fn observe_native_attack_health(
    runtime: &ChannelRuntimeV1,
    names: Option<
        &oteryn_gameplay_dispatch_core::gameplay_transport::source_names::NativeHealthNamesData,
    >,
    target: ExactActorRef,
) -> Result<Option<crate::foundation::NativeHealthChangeObservation>, ()> {
    match names {
        Some(names) => names.observe(runtime, target),
        None => match runtime.observe_native_health_change(
            target,
            &|_: crate::foundation::ExactActorRef,
              _: crate::foundation::MovementPositionSnapshot| None,
        ) {
            Ok(None) => Ok(None),
            Ok(Some(_)) | Err(_) => Err(()),
        },
    }
}

#[cfg(any(test, feature = "test-support"))]
tokio::task_local! {
    pub static CLEAR_RANGED_TARGET_AFTER_PAYMENT: GameSessionId;
}

pub type AttackOwners<'a> = (
    RuntimeGuard<'a, ChannelRuntimeV1>,
    tokio::sync::MutexGuard<'a, ChannelSpellStates>,
    tokio::sync::MutexGuard<'a, LocalObjectRuntime>,
    tokio::sync::MutexGuard<'a, ChannelAttackStates>,
);

pub fn apply_wheel_leech(
    offence: &mut oteryn_gameplay_combat_rules::resolution::equipped_offence::EquippedOffence,
    wheel: &oteryn_gameplay_progression::wheel_effects::WheelRuntimeEffects,
) {
    offence.life_leech = offence
        .life_leech
        .saturating_add(u16::try_from(wheel.life_leech_hundredths_percent).unwrap_or(u16::MAX));
    offence.mana_leech = offence
        .mana_leech
        .saturating_add(u16::try_from(wheel.mana_leech_hundredths_percent).unwrap_or(u16::MAX));
}

pub fn battle_instinct_for_actor(
    runtime: &ChannelRuntimeV1,
    actor: ExactActorRef,
) -> Option<oteryn_gameplay_progression::wheel_effects::BattleInstinctBonuses> {
    let adjacent = crate::spell::cast::wheel_adjacent_monsters(runtime, actor)?;
    let data = oteryn_gameplay_progression::wheel_gem_data::WheelGemData::embedded().ok()?;
    oteryn_gameplay_progression::wheel_effects::battle_instinct_bonuses(data.wheel(), adjacent)
}

/// What the turn under the Channel guards decided about one queued PvP impact.
pub enum PvpLanding<'a> {
    /// The impact ended without a write, or stalls its attacker (`false`) for this turn.
    Done(bool),
    Swing(Box<LandingPvpSwing<'a>>),
}

/// A staged and reserved impact, and what its visuals and training need after the write.
pub struct LandingPvpSwing<'a> {
    pub staged: crate::gameplay_transport::pvp_live::PendingPvpHit,
    pub write: crate::gameplay_transport::pvp_live::PvpSwingWrite<'a>,
    pub magnitude: i64,
    pub block: Option<PvpBlock>,
    pub perfect_shot: bool,
}

/// Whether the attacker's creature may still hit `hit`'s target: it is the attacker's, stands
/// within its reach of the target and outside a protection zone.
pub fn companion_reaches(
    runtime: &ChannelRuntimeV1,
    room: &QualifiedNativeEntryRoom,
    companion: CompanionHit,
    hit: &PvpSwing,
) -> bool {
    let owned = runtime
        .companion_snapshot(companion.creature)
        .is_ok_and(|snapshot| {
            snapshot
                .state
                .master
                .is_some_and(|master| (master.actor, master.session) == (hit.actor, hit.session))
        });
    let (Ok(from), Ok(to)) = (
        runtime.read_actor_position(companion.creature),
        runtime.read_actor_position(hit.target),
    ) else {
        return false;
    };
    let same_place = from.context() == to.context();
    let (from, to) = (from.position(), to.position());
    owned
        && same_place
        && from.floor == to.floor
        && companion_range(companion.spell, from, to)
        && in_protection_zone(room, from) == Some(false)
}

/// Whether `from` and `to` on one floor are within a melee hit or within `spell`'s range.
pub fn companion_range(
    spell: Option<creature_blow::SpellBlow>,
    from: MovementLocalPosition,
    to: MovementLocalPosition,
) -> bool {
    let within = match spell {
        None => 1,
        Some(spell) if spell.range == 0 => {
            return crate::ai_think::companion::companion_sees(from, to);
        }
        Some(spell) => u32::from(spell.range),
    };
    from.x.abs_diff(to.x).max(from.y.abs_diff(to.y)) <= within
}

pub fn hit_element(hit: &PvpSwing) -> oteryn_protocol_oteryn::damage_element::DamageElement {
    match hit
        .companion
        .and_then(|companion| companion.spell)
        .and_then(|spell| spell.kind)
    {
        Some(kind) => oteryn_gameplay_dispatch_core::gameplay_transport::analyser::element(kind),
        None => swing_element(&hit.weapon),
    }
}

/// The element of a swing's primary damage: a wand, rod or storm arrow deals its own.
pub fn swing_element(
    weapon: &WeaponFacts,
) -> oteryn_protocol_oteryn::damage_element::DamageElement {
    weapon.ranged.as_ref().map_or(
        oteryn_protocol_oteryn::damage_element::DamageElement::Physical,
        |ranged| ranged.primary_element(),
    )
}

pub fn clear_refused_pvp_target(attack: &mut ChannelAttackStates, hit: &PvpSwing) {
    if !hit.extension
        && attack
            .party_attack_state(hit.actor, hit.session)
            .and_then(|state| state.held_target_lineage())
            == Some((hit.target, hit.lineage))
        && let Some(index) = attack.index(hit.actor, hit.session)
    {
        attack.entries[index].finish_primary();
    }
}

pub fn finish_pvp_block(
    runtime: &ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    attack: &mut ChannelAttackStates,
    content: &NativeGameplayState,
    (target, block, now): (ExactActorRef, Option<PvpBlock>, SemanticTimeMicros),
    trained: &mut TrainingDue,
) {
    if let Some(block) = block
        && let Some((session, shield)) = attack.commit_pvp_block(runtime, target, block)
    {
        train_hit(
            states,
            runtime,
            content.training_formula(),
            target,
            session,
            oteryn_gameplay_progression::hit_training::SkillFamily::Shielding,
            now.get(),
            |hits| hits.block_hit(shield),
            trained,
        );
    }
}

pub fn finish_pvp_swing(
    states: &mut ChannelSpellStates,
    runtime: &ChannelRuntimeV1,
    content: &NativeGameplayState,
    hit: &PvpSwing,
    magnitude: i64,
    now: SemanticTimeMicros,
    trained: &mut TrainingDue,
) {
    if !hit.extension {
        publish_hit_sound(states, runtime, content, hit.actor, &hit.weapon);
    }
    train_pvp_swing(states, runtime, content, hit, magnitude, now, trained);
}

/// The attacker of `hit` trains its weapon skill by what the target's defence and armor left.
pub fn train_pvp_swing(
    states: &mut ChannelSpellStates,
    runtime: &ChannelRuntimeV1,
    content: &NativeGameplayState,
    hit: &PvpSwing,
    magnitude: i64,
    now: SemanticTimeMicros,
    trained: &mut TrainingDue,
) {
    let block = swing_block(magnitude);
    if !hit.train {
        return;
    }
    if let Some(ranged) = &hit.weapon.ranged {
        if matches!(ranged.damage, ranged::RangedDamage::Distance { .. }) {
            train_hit(
                states,
                runtime,
                content.training_formula(),
                hit.actor,
                hit.session,
                oteryn_gameplay_progression::hit_training::SkillFamily::Distance,
                now.get(),
                |hits| hits.distance_shot(Some(block)),
                trained,
            );
        }
        return;
    }
    train_hit(
        states,
        runtime,
        content.training_formula(),
        hit.actor,
        hit.session,
        swing_family(hit.weapon.weapon),
        now.get(),
        |hits| hits.melee_hit(block),
        trained,
    );
}

#[allow(clippy::too_many_arguments)]
pub fn train_swing(
    states: &mut ChannelSpellStates,
    runtime: &ChannelRuntimeV1,
    content: &NativeGameplayState,
    entry: &ActorAttack,
    weapon: &WeaponFacts,
    (previous, block): (Option<HitBlock>, HitBlock),
    now: SemanticTimeMicros,
    trained: &mut TrainingDue,
) {
    let distance = match weapon.ranged.as_ref().map(|ranged| ranged.damage) {
        Some(ranged::RangedDamage::Magic { .. }) => return,
        Some(ranged::RangedDamage::Distance { .. }) => true,
        None => false,
    };
    train_hit(
        states,
        runtime,
        content.training_formula(),
        entry.actor,
        entry.session,
        if distance {
            oteryn_gameplay_progression::hit_training::SkillFamily::Distance
        } else {
            swing_family(weapon.weapon)
        },
        now.get(),
        |hits| {
            if distance {
                if let Some(previous) = previous {
                    hits.distance_shot(Some(previous));
                }
                hits.distance_shot(Some(block))
            } else {
                if let Some(previous) = previous {
                    hits.melee_hit(previous);
                }
                hits.melee_hit(block)
            }
        },
        trained,
    );
}

pub fn select_swing(
    entry: &mut ActorAttack,
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    room: &QualifiedNativeEntryRoom,
    digest: [u8; 32],
    now: SemanticTimeMicros,
    constants: &AttackConstants,
) -> Option<SelectedSwing> {
    select_swing_result(entry, runtime, states, room, digest, now, constants).ok()
}

pub fn select_swing_result(
    entry: &mut ActorAttack,
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    room: &QualifiedNativeEntryRoom,
    digest: [u8; 32],
    now: SemanticTimeMicros,
    constants: &AttackConstants,
) -> Result<SelectedSwing, swing_skip::Reason> {
    use crate::gameplay_transport::attack::drain::swing_skip::Reason;
    let target = entry.state.target().ok_or(Reason::NoTarget)?;
    let player = states
        .get(runtime, entry.actor, entry.session)
        .ok_or(Reason::AttackerUnavailable)?;
    if !runtime.contains_live_creature(target)
        && states.player_hidden_from(runtime, entry.actor, target, now)
    {
        entry.clear_target();
        return Err(Reason::HiddenTarget);
    }
    if states.is_dead(entry.actor) {
        entry.clear_target();
        return Err(Reason::DeadAttacker);
    }
    // CONDITIONS-0 §3.5: applying `pacified` clears a running target.
    if pacified_applied_since(
        runtime,
        states,
        entry.actor,
        entry.session,
        entry.target_set_at,
    ) {
        entry.clear_target();
        return Err(Reason::Pacified);
    }
    // Canary Player::doAttacking pauses swings without dropping the held target or timer.
    if player
        .cooldowns
        .group_ready_at(oteryn_gameplay_spell_rules::cast::STAIRHOP_COOLDOWN_KEY)
        .is_some_and(|until| now < until)
    {
        return Err(Reason::StairhopCooldown);
    }
    // SPELL-LOCK-2 §1.3: while the attacker's own slot is reserved by a pending spell
    // batch, its swing defers to a later turn; the held target and swing clock stay.
    if states.has_pending_spell_commit(entry.actor, entry.session)
        || runtime.assert_actor_spell_unreserved(entry.actor).is_err()
    {
        return Err(Reason::SpellPending);
    }
    // ATTACK-2: a swing waits for a swing weapon read under this pin. Its age says nothing:
    // the caller forgot it when its equipment moved (`ActorAttack::settle_weapon`), and the
    // attacker's own connection reads the next one (`refresh_attack_weapon`).
    let weapon = entry
        .weapon
        .as_ref()
        .filter(|facts| {
            facts.content_digest == digest
                && facts.matches_level(Some(player.character_facts().level))
        })
        .cloned()
        .ok_or(Reason::WeaponUnavailable)?;
    let mut character_facts = player.character_facts();
    character_facts.magic_level = player
        .owned_effective_magic_level(now.get())
        .map_err(|_| Reason::SkillUnavailable)?;
    // MELEE-SKILL-1: the swing reads the attacker's live skill of the swung weapon (fist for
    // fists) and live shielding, before the swing is taken, so an unresolved skill takes none.
    let attack_index = if weapon.ranged.is_some() {
        4
    } else {
        match weapon.weapon {
            SwingWeapon::Fists => 0,
            SwingWeapon::Melee { skill, .. } => skill.index(),
        }
    };
    let mut skills = player
        .swing_skills(attack_index, now.get())
        .ok_or(Reason::SkillUnavailable)?
        .unwrap_or(SwingSkills {
            attack: constants.starting_skill,
            shielding: constants.starting_skill,
        });
    if attack_index == 4
        && player
            .wheel_effects_at(now.get())
            .is_some_and(|effects| effects.active_unique_perks.contains("positional_tactics"))
        && crate::spell::cast::wheel_adjacent_monsters(runtime, entry.actor)
            .ok_or(Reason::PositionUnavailable)?
            == 0
    {
        // Crystal player_wheel.cpp:3009-3017: the no-adjacent-monster branch adds 3 distance.
        skills.attack = skills
            .attack
            .checked_add(3)
            .ok_or(Reason::SkillUnavailable)?;
    }
    let mut facts = target_facts(runtime, room, entry.actor, entry.session, target, now)
        .map_err(|_| Reason::PositionUnavailable)?;
    // Held-target loss is settled by the actual owner before the swing is selected.
    if let Some(ranged) = &weapon.ranged
        && facts.present_and_visible
        && facts.attackable_kind
        && facts.alive
    {
        if character_facts.level < u32::from(ranged.projectile_min_level) {
            return Err(Reason::ProjectileLevel);
        }
        ranged
            .ready(
                facts.distance,
                facts.present_and_visible,
                player.vitals().mana,
            )
            .map_err(Reason::Ranged)?;
        // Range was checked with the qualified launcher range. All other target gates and
        // the timer remain the existing attack owner's rules.
        facts.distance = facts.distance.min(1);
    }
    let swing = match entry
        .state
        .poll_swing(now, constants.attack_interval_micros(), &facts)
    {
        SwingPoll::Swing(swing) => swing,
        SwingPoll::Cleared(reason) => {
            entry.target_ref = None;
            return Err(Reason::Cleared(reason));
        }
        SwingPoll::NoTarget => return Err(Reason::NoTarget),
        SwingPoll::Waiting(reason) => return Err(Reason::Waiting(reason)),
        SwingPoll::NotDue { .. } => return Err(Reason::Cooldown),
    };
    // The ordinal advances on every swing, a zero draw included, so every swing has its
    // own RNG occurrence; the lineage ends at the last ordinal.
    let ordinal = entry.next_ordinal;
    match ordinal.checked_add(1) {
        Some(next) => entry.next_ordinal = next,
        None => entry.clear_target(),
    }
    Ok(SelectedSwing {
        target,
        character_facts,
        skills,
        weapon,
        swing,
        ordinal,
    })
}

pub fn player_melee_after_defence(
    damage: i64,
    protection: impl IntoIterator<Item = crate::content::ReferenceRationalPercent>,
    armor: impl FnOnce(i64) -> Option<i64>,
) -> Option<i64> {
    let protected = protection.into_iter().try_fold(damage, |damage, percent| {
        percent.validate().ok()?;
        let denominator = 100 * i128::from(percent.denominator);
        let reduction = i128::from(percent.numerator).clamp(-denominator, denominator);
        let remaining = i128::from(damage).checked_mul(denominator - reduction)? / denominator;
        i64::try_from(remaining).ok()
    })?;
    armor(protected)
}

pub fn melee_swing_formula(
    constants: &AttackConstants,
    vocation: crate::spell::Vocation,
    weapon: SwingWeapon,
) -> (crate::spell::formula::Formula, u32, &'static str) {
    let (mut formula, revision) = if matches!(
        vocation,
        crate::spell::Vocation::Monk | crate::spell::Vocation::ExaltedMonk
    ) {
        (player_monk_formula(constants), "formula:player-monk")
    } else {
        match weapon {
            SwingWeapon::Fists => (player_fist_formula(constants), "formula:player-fist"),
            SwingWeapon::Melee { .. } => (player_melee_formula(constants), "formula:player-melee"),
        }
    };
    if matches!(
        weapon,
        SwingWeapon::Melee {
            attack: 0,
            elemental: Some(_),
            ..
        }
    ) {
        formula.minimum = crate::spell::formula::Expression::Const(0.0);
    }
    (formula, weapon.attack(constants.fist.attack), revision)
}

pub struct SwingDamageContext<'a> {
    pub root: &'a GameplayDecisionRoot,
    pub offence: &'a EquippedOffence,
    pub pure_elemental_with_attack_points: bool,
    pub area: bool,
}

pub fn draw_swing_damage(
    entry: &mut ActorAttack,
    runtime: &ChannelRuntimeV1,
    selected: &SelectedSwing,
    constants: &AttackConstants,
    context: SwingDamageContext<'_>,
) -> Option<(i64, &'static str)> {
    let SwingDamageContext {
        root,
        offence,
        pure_elemental_with_attack_points,
        area,
    } = context;
    let SelectedSwing {
        target,
        character_facts,
        skills,
        swing,
        ordinal,
        ..
    } = *selected;
    let creature = runtime.contains_live_creature(target);
    if selected.weapon.ranged.is_some() && creature {
        entry.record_fight(swing.at, constants);
    }
    let mut scripted = None;
    let (formula, attack_value, revision) = if let Some(ranged) = &selected.weapon.ranged {
        if !area {
            let from = runtime.read_actor_position(entry.actor).ok()?.position();
            let to = runtime.read_actor_position(target).ok()?.position();
            if !ranged.hits_target(entry, selected, from, to, root, offence)? {
                return Some((-1, "formula:player-distance"));
            }
        }
        scripted = ranged.scripted_arrow();
        ranged.formula()?
    } else {
        melee_swing_formula(constants, character_facts.vocation, selected.weapon.weapon)
    };
    let inputs = FormulaInputs {
        level: character_facts.level,
        magic_level: character_facts.magic_level,
        base_power: None,
        attack_skill: skills.attack,
        attack_value,
        attack_factor: AttackConstants::PLAYER_ATTACK_FACTOR,
        shielding_skill: skills.shielding,
        shield_defense: None,
    };
    if let Some(script) = scripted {
        return script.damage(
            &inputs,
            root,
            swing_occurrence(
                entry.actor,
                swing.lineage,
                ordinal,
                b"scripted-arrow-damage",
            ),
        );
    }
    let (mut minimum, mut maximum) = if let Some(ranged) = &selected.weapon.ranged {
        ranged.roll_bounds(&formula, &inputs, creature)?
    } else {
        formula.bounds(&inputs).ok()?
    };
    if pure_elemental_with_attack_points {
        minimum = i64::from(character_facts.level / 5);
        maximum = maximum.max(minimum);
    }
    let damage = swing_draw(
        root,
        entry.actor,
        swing.lineage,
        ordinal,
        b"damage-draw",
        "attack.damage",
        minimum,
        maximum,
    )?;
    if creature {
        entry.record_fight(swing.at, constants);
    }
    swing_lands(damage).then_some((damage, revision))
}

/// `Game::combatBlockHit`: a 0 swing still meets the target's defence and armor (it spends a
/// block and trains as a blocked hit), at a creature and, since PVP-DEFENCE-1, at a player.
pub const fn swing_lands(damage: i64) -> bool {
    damage >= 0
}

pub fn record_hit_activity(
    entry: &mut ActorAttack,
    runtime: &ChannelRuntimeV1,
    content: &NativeGameplayState,
    target: ExactActorRef,
    now: SemanticTimeMicros,
    result: &crate::foundation::OwnerDamageResult,
    activity_cells: &mut Vec<SharedExperienceActivity>,
) {
    if result.applied
        && result.health_after < result.health_before
        && aggressive_monster(runtime, content, target)
    {
        entry.record_shared_experience_activity(runtime, now);
        if let Some(cell) = entry.shared_experience_activity {
            if let Some(old) = activity_cells
                .iter_mut()
                .find(|old| old.character == cell.character)
            {
                *old = cell;
            } else {
                activity_cells.push(cell);
            }
        }
    }
}

pub fn scale_outgoing(value: i64, retained: i32) -> Option<i64> {
    value
        .checked_mul(i64::from(retained))
        .map(|value| value / 100)
        .filter(|value| *value >= 0)
}

pub fn pvp_swing_components(
    (physical, secondary, element): (i64, i64, crate::content::ProjectV2RangedElement),
    black: bool,
    retained: i32,
) -> Option<(i64, i64, crate::content::ProjectV2RangedElement)> {
    let scale = |value| {
        let half = oteryn_gameplay_combat_rules::pvp::pvp_damage(u32::try_from(value).ok()?, black);
        scale_outgoing(i64::from(half), retained)
    };
    Some((scale(physical)?, scale(secondary)?, element))
}

pub fn ranged_player_damage(
    ranged: &ranged::RangedLoadout,
    hit: &PvpSwing,
    (physical, elemental, element): (i64, i64, crate::content::ProjectV2RangedElement),
    constants: &AttackConstants,
    root: &GameplayDecisionRoot,
    armor: u32,
    protection: impl IntoIterator<Item = crate::content::ReferenceRationalPercent>,
) -> Option<crate::spell::cast::WheelAttackComponents> {
    use crate::content::ProjectV2RangedElement as Element;
    let physical = if physical > 0 {
        player_melee_after_defence(physical, protection, |protected| {
            swing_mitigated(
                root,
                constants,
                hit.actor.placement_identity(),
                (
                    *hit.lineage.game_session_id().as_bytes(),
                    hit.lineage.command_id().get(),
                ),
                hit.ordinal,
                protected,
                None,
                armor,
            )
        })?
    } else {
        0
    };
    let element = match element {
        Element::Physical => crate::player_lethal::PlayerHitKind::Physical,
        Element::Death => crate::player_lethal::PlayerHitKind::Death,
        Element::Earth => crate::player_lethal::PlayerHitKind::Earth,
        Element::Energy => crate::player_lethal::PlayerHitKind::Energy,
        Element::Fire => crate::player_lethal::PlayerHitKind::Fire,
        Element::Ice => crate::player_lethal::PlayerHitKind::Ice,
    };
    let physical = u32::try_from(physical).ok()?;
    // A storm arrow's elemental primary meets armor too (Crystal BLOCKARMOR).
    let elemental = if ranged.elemental_primary()
        && !matches!(ranged.damage, ranged::RangedDamage::Magic { .. })
    {
        swing_mitigated(
            root,
            constants,
            hit.actor.placement_identity(),
            (
                *hit.lineage.game_session_id().as_bytes(),
                hit.lineage.command_id().get(),
            ),
            hit.ordinal,
            elemental,
            None,
            armor,
        )?
    } else {
        elemental
    };
    let elemental = u32::try_from(elemental).ok()?;
    let components = if ranged.elemental_primary() {
        crate::spell::cast::WheelAttackComponents {
            primary: (elemental, element),
            secondary: (0, element),
        }
    } else {
        crate::spell::cast::WheelAttackComponents {
            primary: (physical, crate::player_lethal::PlayerHitKind::Physical),
            secondary: (elemental, element),
        }
    };
    Some(components)
}

/// Canary weapons.cpp:23-33, player.cpp:11959-12053 (99902524): weapon
/// sounds originate at the wielder; the hit cue precedes the attack cue.
pub fn publish_hit_sound(
    states: &mut ChannelSpellStates,
    runtime: &ChannelRuntimeV1,
    content: &NativeGameplayState,
    actor: ExactActorRef,
    weapon: &WeaponFacts,
) {
    let Ok(position) = runtime.read_actor_position(actor) else {
        return;
    };
    let (cue, secondary) = if let Some(ranged) = &weapon.ranged {
        use crate::content::ProjectV2RangedWeapon;
        use crate::content::ReferenceAmmoType;
        let Some(profile) = content
            .item_policy(
                &ranged.weapon.definition.production_key,
                &ranged.weapon.definition.revision_ref,
            )
            .and_then(|policy| policy.record().authoring.ranged.as_ref())
        else {
            return;
        };
        match profile {
            ProjectV2RangedWeapon::Distance {
                ammunition: ReferenceAmmoType::Arrow,
                ..
            } => (13, 6),
            ProjectV2RangedWeapon::Distance {
                ammunition: ReferenceAmmoType::Bolt,
                ..
            } => (14, 7),
            ProjectV2RangedWeapon::Wand(_) | ProjectV2RangedWeapon::Rod(_) => (17, 9),
            _ => (15, 8),
        }
    } else {
        let skill = match weapon.weapon {
            SwingWeapon::Fists => 0,
            SwingWeapon::Melee { skill, .. } => skill.index(),
        };
        (
            match skill {
                1 => 4,
                2 => 3,
                3 => 5,
                _ => 1,
            },
            0,
        )
    };
    if let Some(owner) = states.presentations.as_mut() {
        let _ = states.sounds.capture(owner, runtime);
    }
    states
        .sounds
        .record(runtime, actor, position.position(), cue, secondary);
}

// Native health callbacks change only primary; Cruelty scales each component
// before the shared Wheel owner. Keep both results through elemental conversion.
pub fn finish_melee_components(
    parts: [i64; 2],
    health_primary: impl FnOnce(i64) -> Option<i64>,
    cruelty_drain: Option<u64>,
    finish: impl FnOnce(i64, i64) -> Option<(i64, i64)>,
) -> Option<[i64; 2]> {
    let primary = crate::gameplay_transport::attack::cruelty_health_component(
        health_primary(parts[0])?,
        cruelty_drain,
    )?;
    let secondary =
        crate::gameplay_transport::attack::cruelty_health_component(parts[1], cruelty_drain)?;
    // A zero Cruelty result exits Game's HP path before Wheel can add damage.
    if cruelty_drain.is_some() && primary == 0 && secondary == 0 {
        return None;
    }
    let (primary, secondary) = finish(primary, secondary)?;
    Some([primary, secondary])
}

pub fn boost_attack_components(parts: [i64; 2], prey: u8, talisman: u16) -> [i64; 2] {
    parts.map(|part| crate::spell::magnitude_owner::boost_creature_damage(part, prey, talisman))
}

pub fn elite_attack_components(parts: [i64; 2], elite: bool) -> [i64; 2] {
    if elite {
        parts.map(elite_bounty::outgoing_component)
    } else {
        parts
    }
}

// Creature health is consumed in component order on a lethal hit.
pub fn reported_primary(primary: i64, committed: u32) -> u32 {
    u32::try_from(primary.clamp(0, i64::from(committed))).unwrap_or(0)
}

impl<H: CombatHost> CombatOwner<'_, '_, '_, '_, H> {
    /// One owner pass over every held target: at most one swing per attacker (`DEADLINE_STATE`
    /// catch-up), never a backlog. Fixtures drive their swings with it.
    #[cfg(any(test, feature = "test-support"))]
    pub async fn drain_auto_attacks(&self) {
        self.drain_auto_attacks_at_time(None, SwingCaller::Every)
            .await;
    }

    /// The combat tick of one connection. The first tick after a due time makes that swing for
    /// the whole Channel; a tick that finds none due makes no pass. The Bounty state of the own
    /// session stays as fresh as its tick while its copy is proven.
    pub async fn tick_auto_attacks(&self, actor: ExactActorRef, session: GameSessionId) {
        self.drain_auto_attacks_at_time(None, SwingCaller::Tick(session))
            .await;
        let attacks = {
            let attack = self.states.attack.lock().await;
            attack.index(actor, session).is_some_and(|index| {
                let entry = &attack.entries[index];
                entry.state.target().is_some() && entry.weapon.is_some()
            })
        };
        if attacks && self.states.owner_copies.note(session).proven() {
            self.root
                .with_periodic_lock_budget(self.swing_talisman(actor, session))
                .await;
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub async fn drain_auto_attacks_at(&self, now: SemanticTimeMicros) {
        self.drain_auto_attacks_at_time(Some(now), SwingCaller::Every)
            .await;
    }

    pub async fn drain_auto_attacks_at_time(
        &self,
        now: Option<SemanticTimeMicros>,
        caller: SwingCaller,
    ) {
        let mut starved = false;
        Box::pin(self.host.auto_attack_turn(now, caller, &mut starved)).await;
        if starved {
            // The combat tick runs in a player's connection, which answers nothing meanwhile.
            // The scope's owner waits for the write connection instead of this pass.
            let swings = Arc::clone(&self.states.attack.lock().await.starved);
            swings.report(now);
        }
    }

    /// Makes the swings that found the write connection busy, now with a place in its queue.
    /// The combat tick is background work and may take none, so on a busy channel its single
    /// attempt loses to the waiting owners every time and an arrow never leaves the bow. One
    /// owner per scope: a pass runs every attacker that is due. Runs until it is dropped.
    pub async fn run_starved_swings(&self) {
        let swings = Arc::clone(&self.states.attack.lock().await.starved);
        loop {
            let now = swings.reported().await;
            self.fire_starved_swings(now).await;
        }
    }

    /// The wait holds neither the lane nor a guard and is bounded by the command window. Swings
    /// that are still due after it are reported by the next combat tick.
    pub async fn fire_starved_swings(&self, now: Option<SemanticTimeMicros>) {
        use oteryn_gameplay_dispatch_core::gameplay_transport::COMMAND_HOLDER_WINDOW;
        use oteryn_gameplay_dispatch_core::gameplay_transport::HOLDER_RETRY_FLOOR;
        crate::durability::DurabilityRoot::with_holder_owner(Box::pin(async move {
            let deadline = Instant::now() + COMMAND_HOLDER_WINDOW;
            let Some(_place) = self.root.holder_waiter_by(deadline) else {
                return;
            };
            loop {
                let earliest = Instant::now() + HOLDER_RETRY_FLOOR;
                if !self.root.wait_holder_turn(earliest, deadline).await
                    || Instant::now() >= deadline
                {
                    return;
                }
                let mut starved = false;
                self.host
                    .auto_attack_turn(now, SwingCaller::Starved, &mut starved)
                    .await;
                if !starved {
                    return;
                }
            }
        }))
        .await;
    }
}

impl<H: CombatHost> CombatOwner<'_, '_, '_, '_, H> {
    /// PVP-DEFENCE-1 (`Creature::blockHit`, `Player::getDefense`): a PvP swing spends one of the
    /// target's blocks and meets the defence of what the target's hands hold, then the target's
    /// worn armor. A block trains the target's shielding (SKILL-TRAIN-1), and the attacker trains
    /// by what is left: a swing they stop commits nothing and trains as blocked.
    #[allow(clippy::too_many_arguments)]
    pub fn land_pvp_swing<'a>(
        &self,
        runtime: &mut ChannelRuntimeV1,
        states: &mut ChannelSpellStates,
        attack: &mut ChannelAttackStates,
        room: &QualifiedNativeEntryRoom,
        content: &NativeGameplayState,
        (root, digest, constants, now): (
            &GameplayDecisionRoot,
            &[u8; 32],
            &AttackConstants,
            SemanticTimeMicros,
        ),
        hit: &PvpSwing,
        trained: &mut TrainingDue,
        legality: Result<
            Option<crate::gameplay_transport::pvp_live::PvpSwingTarget<'a>>,
            crate::durability::DurabilityError,
        >,
    ) -> PvpLanding<'a> {
        if let Some((magnitude, health_loss, block)) = hit.committed_impact {
            // The reconciled receipt no longer carries the landing's Perfect Shot bonus.
            self.emit_pvp_swing_visuals(runtime, hit, magnitude, health_loss, false);
            finish_pvp_block(
                runtime,
                states,
                attack,
                content,
                (hit.target, block, now),
                trained,
            );
            self.spend_pvp_charge(hit);
            finish_pvp_swing(states, runtime, content, hit, magnitude, now, trained);
            return PvpLanding::Done(true);
        }
        if !attack.holds_swing(
            (runtime, states),
            hit.actor,
            hit.session,
            hit.primary,
            hit.lineage,
            hit.extension,
        ) || !self
            .states
            .player_trades
            .allows_combat_write(hit.session, [])
            || !self
                .states
                .player_trades
                .allows_combat_write(hit.target_session, [])
            || hit.weapon.content_digest != *digest
        {
            return PvpLanding::Done(true);
        }
        let reaches = match hit.companion {
            Some(companion) => companion_reaches(runtime, room, companion, hit),
            None => {
                hit.weapon.ranged.is_some()
                    || target_facts(runtime, room, hit.actor, hit.session, hit.target, now)
                        .is_ok_and(|facts| facts.same_floor && facts.distance <= 1)
            }
        };
        if !reaches {
            // No ammunition or mana was paid. Preserve the target for a later swing.
            return PvpLanding::Done(true);
        }
        let Some(target_session) = states
            .actors
            .iter()
            .find(|(actor, _, _)| *actor == hit.target)
            .map(|(_, session, _)| *session)
        else {
            clear_refused_pvp_target(attack, hit);
            return PvpLanding::Done(true);
        };
        if target_session != hit.target_session {
            return PvpLanding::Done(true);
        }
        let modes = attack.expert_modes(hit.actor, hit.session);
        let target_protection = match legality {
            Ok(Some(current)) => current,
            Ok(None) => {
                clear_refused_pvp_target(attack, hit);
                return PvpLanding::Done(true);
            }
            Err(_) => return PvpLanding::Done(false),
        };
        // Crystal combat.cpp:790-803 halves the damage of an attacking player; a summon's stays.
        let components = if hit.companion.is_some() {
            Some(hit.components)
        } else {
            pvp_swing_components(
                hit.components,
                target_protection.black,
                hit.outgoing_percent,
            )
        };
        let Some(components) = components else {
            return PvpLanding::Done(true);
        };
        let Some(occurrence) =
            swing_ability_occurrence(hit.actor, hit.lineage, hit.ordinal, digest, hit.revision)
        else {
            return PvpLanding::Done(true);
        };
        if (components.0 > 0 || components.1 > 0)
            && states
                .get(runtime, hit.target, target_session)
                .is_some_and(|target| {
                    crate::spell::actor_conditions::ruse_dodges(
                        runtime,
                        hit.target,
                        target,
                        occurrence.id().as_str().as_bytes(),
                        0,
                    )
                })
        {
            self.spend_pvp_charge(hit);
            finish_pvp_swing(states, runtime, content, hit, 0, now, trained);
            return PvpLanding::Done(true);
        }
        let ranged_damage = hit.weapon.ranged.as_ref().and_then(|ranged| {
            ranged_player_damage(
                ranged,
                hit,
                components,
                constants,
                root,
                states.target_armor(runtime, hit.target, target_session),
                states.target_physical_protection(runtime, hit.target, target_session),
            )
        });
        let (physical_raw, secondary_raw, converted_element) = components;
        // The physical primary meets a block even on a pure elemental swing.
        let spell = hit.companion.and_then(|companion| companion.spell);
        let block = if hit.weapon.ranged.is_some() || spell.is_some() {
            None
        } else {
            attack.preview_pvp_block(runtime, states, hit.target, target_session, now)
        };
        let defence = block.and_then(|block| block.bounds);
        let armor = states.target_armor(runtime, hit.target, target_session);
        let protection = states.target_physical_protection(runtime, hit.target, target_session);
        let Some(mitigated) = (if hit.weapon.ranged.is_some() {
            ranged_damage
                .as_ref()
                .and_then(|read| read.primary.0.checked_add(read.secondary.0))
                .map(i64::from)
        } else {
            let reduce = |damage, defence, armor| {
                swing_mitigated(
                    root,
                    constants,
                    hit.actor.placement_identity(),
                    (
                        *hit.lineage.game_session_id().as_bytes(),
                        hit.lineage.command_id().get(),
                    ),
                    hit.ordinal,
                    damage,
                    defence,
                    armor,
                )
            };
            // A spell of the attacker's creature meets the armour only where it says so.
            let physical = spell.is_none_or(|spell| {
                spell.kind == Some(crate::player_lethal::PlayerHitKind::Physical)
            });
            if !physical {
                Some(physical_raw)
            } else if spell.is_some_and(|spell| !spell.armor) {
                player_melee_after_defence(physical_raw, protection, Some)
            } else {
                reduce(physical_raw, defence, 0).and_then(|damage| {
                    player_melee_after_defence(damage, protection, |protected| {
                        reduce(protected, None, armor)
                    })
                })
            }
        }) else {
            return PvpLanding::Done(true);
        };
        let Some(perfect_damage) = crate::gameplay_transport::attack::perfect_shot::damage(
            runtime,
            (hit.actor, hit.target),
            hit.weapon.ranged.as_deref(),
            hit.extension,
            |dx, dy| {
                crate::gameplay_transport::attack::equipped_offence::attacker_offence(
                    states,
                    runtime,
                    hit.actor,
                    hit.session,
                )
                .perfect_damage(dx, dy)
            },
        ) else {
            return PvpLanding::Done(true);
        };
        let parts = if hit.weapon.ranged.is_some() {
            let Some(read) = &ranged_damage else {
                return PvpLanding::Done(true);
            };
            *read
        } else {
            let Ok(primary) = u32::try_from(mitigated) else {
                return PvpLanding::Done(true);
            };
            crate::spell::cast::WheelAttackComponents {
                primary: (
                    primary,
                    spell
                        .and_then(|spell| spell.kind)
                        .unwrap_or(crate::player_lethal::PlayerHitKind::Physical),
                ),
                secondary: (
                    u32::try_from(secondary_raw).unwrap_or(0),
                    match converted_element {
                        crate::content::ProjectV2RangedElement::Fire => {
                            crate::player_lethal::PlayerHitKind::Fire
                        }
                        crate::content::ProjectV2RangedElement::Earth => {
                            crate::player_lethal::PlayerHitKind::Earth
                        }
                        crate::content::ProjectV2RangedElement::Ice => {
                            crate::player_lethal::PlayerHitKind::Ice
                        }
                        crate::content::ProjectV2RangedElement::Energy => {
                            crate::player_lethal::PlayerHitKind::Energy
                        }
                        crate::content::ProjectV2RangedElement::Death => {
                            crate::player_lethal::PlayerHitKind::Death
                        }
                        crate::content::ProjectV2RangedElement::Physical => {
                            crate::player_lethal::PlayerHitKind::Physical
                        }
                    },
                ),
            }
        };
        let Some(attacker) = states.get(runtime, hit.actor, hit.session) else {
            return PvpLanding::Done(true);
        };
        let Some(target) = states.get(runtime, hit.target, target_session) else {
            return PvpLanding::Done(true);
        };
        let mut spends = std::collections::BTreeSet::new();
        let charges = target_protection.charges();
        let mut after_equipment = |magnitude: u32, kind: crate::player_lethal::PlayerHitKind| {
            use crate::content::ReferenceResistanceKind as Kind;
            use crate::player_lethal::PlayerHitKind;
            let magnitude = if let Some(charges) = &charges {
                charges.mitigate(&mut spends, magnitude, kind)?
            } else {
                magnitude
            };
            let kind = match kind {
                PlayerHitKind::Physical => Kind::Physical,
                PlayerHitKind::Death => Kind::Death,
                PlayerHitKind::Earth => Kind::Earth,
                PlayerHitKind::Energy => Kind::Energy,
                PlayerHitKind::Fire => Kind::Fire,
                PlayerHitKind::Ice => Kind::Ice,
                PlayerHitKind::Holy => Kind::Holy,
                _ => return None,
            };
            let sum = if kind != Kind::Physical {
                target.equipped_element_protection(kind)
            } else {
                None
            };
            let magnitude = match sum {
                Some(sum) => apply_protection(i64::from(magnitude), sum)?,
                None => i64::from(magnitude),
            };
            let magnitude = if hit.weapon.ranged.is_none() {
                crate::gameplay_transport::attack::monk_shrines::taken(
                    &self.states.quest_sessions,
                    target_session,
                    target.character_facts().vocation,
                    magnitude,
                )?
            } else {
                magnitude
            };
            u32::try_from(magnitude).ok()
        };
        let source = crate::spell::cast::WheelAttackActor {
            actor: hit.actor,
            session: hit.session,
            state: attacker,
        };
        let struck = crate::spell::cast::WheelAttackActor {
            actor: hit.target,
            session: target_session,
            state: target,
        };
        let damage = if hit.companion.is_some() {
            crate::spell::cast::PreparedWheelAttackHit::prepare_companion(
                runtime,
                source,
                struck,
                parts,
                now.get(),
                &mut after_equipment,
            )
        } else {
            crate::spell::cast::PreparedWheelAttackHit::prepare(
                runtime,
                source,
                struck,
                parts,
                perfect_damage,
                now.get(),
                &mut after_equipment,
            )
        };
        let Some(damage) = damage else {
            return PvpLanding::Done(true);
        };
        let magnitude = i64::from(damage.magnitude());
        if magnitude == 0 && spends.is_empty() {
            finish_pvp_block(
                runtime,
                states,
                attack,
                content,
                (hit.target, block, now),
                trained,
            );
            self.spend_pvp_charge(hit);
            finish_pvp_swing(states, runtime, content, hit, magnitude, now, trained);
            return PvpLanding::Done(true);
        }
        let atom = actor_atom(hit.target);
        let mut conditions = hit
            .conditions
            .iter()
            .filter(|_| magnitude > 0)
            .enumerate()
            .map(|(index, definition)| {
                let tag = [b"summon-condition:".as_slice(), &index.to_be_bytes()].concat();
                (
                    definition.clone(),
                    swing_occurrence(hit.actor, hit.lineage, hit.ordinal, &tag),
                )
            })
            .collect::<Vec<_>>();
        let poison = hit
            .weapon
            .ranged
            .as_ref()
            .filter(|_| magnitude > 0)
            .and_then(|r| r.scripted_arrow())
            .filter(|arrow| *arrow == oteryn_gameplay_dispatch_core::gameplay_transport::attack::ranged::ScriptedArrow::Poison)
            .and_then(|_| crate::gameplay_transport::attack::ranged::poison_definition())
            .map(|definition| {
                (
                    definition,
                    swing_occurrence(hit.actor, hit.lineage, hit.ordinal, b"poison-arrow"),
                )
            });
        conditions.extend(poison);
        let batch = crate::spell::combat_batch::OwnerCombatBatch {
            caster: hit.actor,
            attacker: hit.attacker,
            current_lease_generation: hit.generation,
            command: hit.lineage,
            occurrence: occurrence.into(),
            binding: b"oteryn:pvp-melee:v1".to_vec(),
            anchor: None,
            now_us: Some(now),
            now_ms: now.get() / 1000,
            effects: vec![crate::spell::combat_batch::OwnerCombatEffect {
                target: hit.target,
                sub_ordinal: 0,
                change: crate::spell::combat_batch::OwnerCombatChange::Damage {
                    target_atom: atom,
                    magnitude,
                },
            }],
            deferred: None,
        };
        let perfect_shot = perfect_damage != 0;
        let Some((staged, write)) = self.stage_pvp_swing(
            runtime,
            states,
            batch,
            hit.ordinal,
            modes,
            crate::gameplay_transport::pvp_live::PvpSwingProtection {
                target: target_protection,
                leech: hit.leech.as_ref(),
                spends,
                block,
            },
            damage,
            conditions,
            HitModifiers {
                perfect_shot,
                ..hit.modifiers
            },
        ) else {
            clear_refused_pvp_target(attack, hit);
            return PvpLanding::Done(true);
        };
        PvpLanding::Swing(Box::new(LandingPvpSwing {
            staged,
            write,
            magnitude,
            block,
            perfect_shot,
        }))
    }
}

impl<H: CombatHost> CombatOwner<'_, '_, '_, '_, H> {
    /// A committed PvP swing shows the HP it took to the attacker and the struck player,
    /// and its critical or fatal hit effect to every observer of the target tile.
    /// The weapon of the player pays for its own hit, not for one of its creature.
    pub fn spend_pvp_charge(&self, hit: &PvpSwing) {
        if hit.companion.is_none() && hit.weapon.ranged.is_none() {
            self.host.spend_weapon_charge(hit.session);
        }
    }

    pub fn emit_pvp_swing_visuals(
        &self,
        runtime: &mut ChannelRuntimeV1,
        hit: &PvpSwing,
        magnitude: i64,
        health_loss: Option<std::num::NonZeroU64>,
        perfect_shot: bool,
    ) {
        if magnitude <= 0 {
            return;
        }
        let Some(map) = self.host.bundle_map() else {
            return;
        };
        if let Some(applied) = health_loss
            && let Ok(stamp) = runtime.issue_owner_work()
            && let Some(cue) = crate::map::facts::CreatureVisualCue::player_swing_damage(
                runtime,
                stamp,
                hit.actor,
                hit.target,
                applied,
                hit_element(hit),
                perfect_shot,
            )
        {
            map.facts.emit_creature_visual(runtime, cue);
        }
        if let Some(effect) = hit.effect
            && let Ok(stamp) = runtime.issue_owner_work()
            && let Some(cue) = crate::map::facts::CreatureVisualCue::player_hit_effect(
                runtime, stamp, hit.actor, hit.target, effect,
            )
        {
            map.facts.emit_creature_visual(runtime, cue);
        }
    }
}
