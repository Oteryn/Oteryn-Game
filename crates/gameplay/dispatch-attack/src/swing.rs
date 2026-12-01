use crate::ability::{
    AbilityIntent, AbilityOccurrence, CommitGroup, Effect, EffectPlan, ProposalSource, RevisionSet,
};
use crate::combat_attack::{AttackConstants, TargetFacts, TargetRefusal};
use crate::content::{LogicalCell, QualifiedNativeEntryRoom, native_gameplay::NativeGameplayState};
use crate::durability::character_equipment::EquippedItem;
use crate::foundation::{
    ChannelRuntimeV1, CommandRef, ExactActorRef, GameSessionId, MovementLocalPosition,
};
use crate::movement::interest::{VisibilityPosition, VisibilitySettings};
use crate::spell::combat_execution::actor_atom;
use oteryn_protocol_oteryn::attack::AttackIntentDisposition;
use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, SemanticTimeMicros,
};

pub use oteryn_gameplay_combat_rules::resolution::{SwingWeapon, WEAPON_REFRESH_MICROS};

// Crystal soul_war_mechanics.lua:1091-1098: the event scales each
// post-mitigation component before Game's Wheel additions, including zero.
pub fn cruelty_health_component(component: i64, drain: Option<u64>) -> Option<i64> {
    let Some(drain) = drain else {
        return Some(component);
    };
    let scaled = component as f64 * (1.0 - drain as f64 / 100.0).max(0.0);
    (scaled.is_finite() && scaled >= 0.0 && scaled < i64::MAX as f64).then(|| scaled.trunc() as i64)
}

/// The swing weapon of equipped hands, resolved by the pure Combat Rules owner.
pub fn swing_weapon(content: &NativeGameplayState, items: &[EquippedItem]) -> Option<SwingWeapon> {
    oteryn_gameplay_combat_rules::resolution::swing_weapon(content, |slot| {
        items.iter().find(|item| item.slot == slot).map(|item| {
            (
                item.definition.production_key.as_str(),
                item.definition.revision_ref.as_str(),
            )
        })
    })
}

pub use oteryn_gameplay_combat_rules::dispatch_target::in_protection_zone as in_protection_zone_rule;

pub fn in_protection_zone(
    room: &QualifiedNativeEntryRoom,
    position: MovementLocalPosition,
) -> Option<bool> {
    in_protection_zone_rule(
        room,
        LogicalCell {
            x: position.x,
            y: position.y,
            z: i32::from(position.floor),
        },
    )
}

/// Whether an attacker at `from` sees `to` under the reference view. A source world's native
/// floor sees as the Tibia floor of its negation (`VisibilityPosition`).
pub fn sees(from: MovementLocalPosition, to: MovementLocalPosition) -> bool {
    match (
        VisibilityPosition::new(from.x, from.y, from.floor),
        VisibilityPosition::new(to.x, to.y, to.floor),
    ) {
        (Ok(observer), Ok(seen)) => VisibilitySettings::REFERENCE.can_see(observer, seen),
        _ => false,
    }
}

pub use oteryn_gameplay_combat_rules::dispatch_target::chase_path_tile as chase_path_tile_rule;

/// CHASE-1: whether a player chase may path over `cell` (CREATURE-AI-0 §5.3 with RANGED-0 §8). It
/// is a Walkable cell of the Movement owner's cells, no closed door blocks it, and it is no
/// teleport, protection-zone or floor-change tile: a chase never changes floors. Unknown tile
/// facts refuse, except on the accepted entry room without a tile document, whose Movement owner
/// admits a step on terrain and doors alone.
pub fn chase_path_tile(
    cells: &crate::content::NativeEntryMovementCells,
    blocking: &dyn crate::map::floor::CellBlocker,
    cell: MovementLocalPosition,
) -> bool {
    let target = LogicalCell {
        x: cell.x,
        y: cell.y,
        z: i32::from(cell.floor),
    };
    chase_path_tile_rule(
        cells,
        target,
        crate::movement::source_floor_change::is_source_profile(cells),
    ) && !blocking.blocks(target)
        && !crate::map::floor::is_teleport(cells, target)
}

pub use oteryn_gameplay_combat_rules::charm_hook::run_charm_hook;

/// Translate the runtime swing identity into plain deterministic rule inputs.
pub fn swing_occurrence(
    attacker: ExactActorRef,
    lineage: CommandRef,
    ordinal: u16,
    tag: &[u8],
) -> DecisionOccurrenceId {
    oteryn_gameplay_combat_rules::resolution::swing_occurrence(
        attacker.placement_identity(),
        (
            *lineage.game_session_id().as_bytes(),
            lineage.command_id().get(),
        ),
        ordinal,
        tag,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn swing_draw(
    root: &GameplayDecisionRoot,
    attacker: ExactActorRef,
    lineage: CommandRef,
    ordinal: u16,
    tag: &[u8],
    key: &str,
    minimum: i64,
    maximum: i64,
) -> Option<i64> {
    oteryn_gameplay_combat_rules::resolution::swing_draw(
        root,
        attacker.placement_identity(),
        (
            *lineage.game_session_id().as_bytes(),
            lineage.command_id().get(),
        ),
        ordinal,
        tag,
        key,
        minimum,
        maximum,
    )
}

pub fn creature_mitigated(
    root: &GameplayDecisionRoot,
    constants: &AttackConstants,
    (attacker, lineage, ordinal): (ExactActorRef, CommandRef, u16),
    damage: i64,
    defence: Option<(u32, u32)>,
    armor: u32,
) -> Option<(i64, oteryn_gameplay_progression::hit_training::HitBlock)> {
    oteryn_gameplay_combat_rules::resolution::swing_mitigated_with_block(
        root,
        constants,
        attacker.placement_identity(),
        (
            *lineage.game_session_id().as_bytes(),
            lineage.command_id().get(),
        ),
        ordinal,
        damage,
        defence,
        armor,
    )
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The swing as one Ability plan: a client-proposed damage effect on the held target,
/// committed atomically by the Channel owner under the swing's identity. The target atom is the
/// creature slot's `target_identity` (its definition key), which the owner commit compares.
pub fn swing_plan(
    attacker: ExactActorRef,
    lineage: CommandRef,
    ordinal: u16,
    magnitude: i64,
    content_digest: &[u8; 32],
    target_identity: &str,
    formula: &str,
) -> Option<EffectPlan> {
    let issuer = actor_atom(attacker);
    let target_atom = target_identity.to_owned();
    let occurrence = swing_ability_occurrence(attacker, lineage, ordinal, content_digest, formula)?;
    let proposal = AbilityIntent::resolve(
        ProposalSource::Client,
        &issuer,
        &[&target_atom],
        &[&target_atom],
    )
    .ok()?;
    let effect = Effect::damage(&target_atom, magnitude).ok()?;
    let group = CommitGroup::atomic("channel-owner", occurrence.id().as_str()).ok()?;
    EffectPlan::immediate(occurrence, proposal, vec![effect], Vec::new(), group).ok()
}

pub fn swing_ability_occurrence(
    attacker: ExactActorRef,
    lineage: CommandRef,
    ordinal: u16,
    content_digest: &[u8; 32],
    formula: &str,
) -> Option<AbilityOccurrence> {
    let occurrence_id = format!(
        "auto-attack:{}:{}:{}:{ordinal}",
        hex(&attacker.placement_identity()),
        hex(lineage.game_session_id().as_bytes()),
        lineage.command_id().get(),
    );
    let revisions = RevisionSet::new(
        "ruleset:attack-v1",
        &format!("content:{}", hex(content_digest)),
        "world:attack-v1",
        formula,
        "simulation:v1",
    )
    .ok()?;
    AbilityOccurrence::new(&occurrence_id, revisions).ok()
}

/// Why an `ATTACK_TARGET` intent was refused before any owner state changed.
pub fn refusal_disposition(refusal: TargetRefusal) -> AttackIntentDisposition {
    match refusal {
        TargetRefusal::NotVisible | TargetRefusal::Dead => {
            AttackIntentDisposition::TargetNotVisible
        }
        TargetRefusal::NotAttackableKind => AttackIntentDisposition::TargetNotACreature,
        TargetRefusal::TargetInProtectionZone | TargetRefusal::AttackerInProtectionZone => {
            AttackIntentDisposition::ProtectionZone
        }
        TargetRefusal::ReentryProtected | TargetRefusal::TargetReentryProtected => {
            AttackIntentDisposition::ReentryProtected
        }
    }
}

/// The §3/§4 facts of `target` for `attacker` at `now`. `None` when the attacker's own facts
/// cannot be read; the caller fails closed.
pub fn target_facts(
    runtime: &ChannelRuntimeV1,
    room: &QualifiedNativeEntryRoom,
    attacker: ExactActorRef,
    session: GameSessionId,
    target: ExactActorRef,
    now: SemanticTimeMicros,
) -> Option<TargetFacts> {
    let attacker_snapshot = runtime.read_actor_position(attacker).ok()?;
    let from = attacker_snapshot.position();
    let attacker_in_protection_zone = in_protection_zone(room, from)?;
    let attacker_reentry_protected = runtime
        .current_player_reentry_protection(attacker, session, now.get())
        .ok()?;
    let absent = TargetFacts {
        present_and_visible: false,
        attackable_kind: false,
        alive: false,
        same_floor: false,
        distance: u32::MAX,
        attacker_in_protection_zone,
        target_in_protection_zone: false,
        attacker_reentry_protected,
        target_reentry_protected: false,
    };
    if runtime
        .visible_entities()
        .players
        .iter()
        .any(|p| p.actor == target)
        && target != attacker
    {
        let to = runtime.read_actor_position(target).ok()?.position();
        return Some(TargetFacts {
            present_and_visible: sees(from, to),
            attackable_kind: true,
            alive: true,
            same_floor: to.floor == from.floor,
            distance: from.x.abs_diff(to.x).max(from.y.abs_diff(to.y)),
            attacker_in_protection_zone,
            target_in_protection_zone: in_protection_zone(room, to)?,
            attacker_reentry_protected: false,
            target_reentry_protected: false,
        });
    }
    if runtime.is_tibiadrome(attacker) != runtime.is_tibiadrome(target) {
        return Some(absent);
    }
    if !runtime.contains_live_creature(target) {
        return Some(absent);
    }
    let Ok(target_snapshot) = runtime.read_actor_position(target) else {
        return Some(absent);
    };
    let to = target_snapshot.position();
    let visible = target_snapshot.context() == attacker_snapshot.context() && sees(from, to);
    let (attackable_kind, alive) = match runtime.companion_snapshot(target) {
        Ok(snapshot) => (
            snapshot.state.master.is_none() && !snapshot.state.policy.is_familiar,
            snapshot.health > 0,
        ),
        Err(_) => (true, false),
    };
    let dx = (i64::from(to.x) - i64::from(from.x)).unsigned_abs();
    let dy = (i64::from(to.y) - i64::from(from.y)).unsigned_abs();
    Some(TargetFacts {
        present_and_visible: visible,
        attackable_kind,
        alive,
        same_floor: to.floor == from.floor,
        distance: u32::try_from(dx.max(dy)).unwrap_or(u32::MAX),
        attacker_in_protection_zone,
        target_in_protection_zone: in_protection_zone(room, to)?,
        attacker_reentry_protected,
        target_reentry_protected: false,
    })
}

/// CHASE-1: where the chase of `actor` towards `target` runs from and to, while it may run: the
/// target alive, visible and on the attacker's floor, and, like the swing (ATTACK-0 §4), neither
/// side in a protection zone and no re-entry protection on the attacker. It never walks the
/// player out of a protection zone, nor toward a creature that became a companion.
pub fn chase_ends(
    runtime: &ChannelRuntimeV1,
    room: &QualifiedNativeEntryRoom,
    actor: ExactActorRef,
    session: GameSessionId,
    target: ExactActorRef,
    now: SemanticTimeMicros,
) -> Option<(MovementLocalPosition, MovementLocalPosition)> {
    let from = runtime.read_actor_position(actor).ok()?.position();
    let to = runtime.read_actor_position(target).ok()?.position();
    let facts = target_facts(runtime, room, actor, session, target, now)?;
    let runs = facts.present_and_visible
        && facts.attackable_kind
        && facts.alive
        && facts.same_floor
        && !facts.attacker_reentry_protected
        && !facts.attacker_in_protection_zone
        && !facts.target_in_protection_zone;
    runs.then_some((from, to))
}

/// SPELL-TARGET-1: a held target inside the spell range but outside the reference window is
/// out of sight (`TargetIllegal` in ordinary combat).
#[cfg(test)]
mod sees_tests {
    use super::*;

    #[test]
    fn every_target_refusal_has_its_wire_disposition() {
        use AttackIntentDisposition as D;
        for (refusal, disposition) in [
            (TargetRefusal::NotVisible, D::TargetNotVisible),
            (TargetRefusal::Dead, D::TargetNotVisible),
            (TargetRefusal::NotAttackableKind, D::TargetNotACreature),
            (TargetRefusal::TargetInProtectionZone, D::ProtectionZone),
            (TargetRefusal::AttackerInProtectionZone, D::ProtectionZone),
            (TargetRefusal::ReentryProtected, D::ReentryProtected),
            (TargetRefusal::TargetReentryProtected, D::ReentryProtected),
        ] {
            assert_eq!(refusal_disposition(refusal), disposition, "{refusal:?}");
        }
    }
    /// ATTACK-2 (VIS-1): a source world's native floor sees as the Tibia floor of its negation:
    /// Thalom's surface -7 sees -6 and -5 above it, never the underground -8.
    #[test]
    fn a_source_world_floor_sees_as_the_tibia_floor_of_its_negation() {
        let at = |x, y, floor| MovementLocalPosition { x, y, floor };
        assert!(sees(at(2, 11, -7), at(1, 11, -7)));
        assert!(sees(at(0, 0, -7), at(9, 6, -7)));
        assert!(
            !sees(at(0, 0, -7), at(-9, 0, -7)),
            "outside the 18 x 14 view"
        );
        assert!(sees(at(2, 11, -7), at(2, 11, -6)), "a surface floor above");
        assert!(
            sees(at(2, 11, -7), at(1, 10, -5)),
            "two surface floors above"
        );
        assert!(!sees(at(2, 11, -7), at(2, 11, -8)), "underground below");
        assert!(
            sees(at(2, 11, -8), at(2, 11, -6)),
            "underground sees two up"
        );
        assert!(
            sees(at(2, 11, -8), at(2, 11, -10)),
            "underground sees two down"
        );
        assert!(
            !sees(at(2, 11, -8), at(2, 11, -5)),
            "three up is out of reach"
        );
        // Native floors match the Tibia floors of their negation, shift included.
        assert_eq!(
            sees(at(5, 5, -7), at(4, 4, -6)),
            sees(at(5, 5, 7), at(4, 4, 6))
        );
        assert!(!sees(at(0, 0, -16), at(0, 0, -16)), "off the 16 floors");
        // Visibility floors keep the reference rules, other floors included.
        assert!(sees(at(0, 0, 7), at(1, 0, 7)));
        assert!(sees(at(5, 5, 7), at(4, 4, 6)));
    }

    fn at(x: i32, y: i32) -> MovementLocalPosition {
        MovementLocalPosition { x, y, floor: 7 }
    }

    #[test]
    fn reference_window_bounds_the_held_target() {
        let caster = at(100, 100);
        assert!(sees(caster, at(108, 107)));
        assert!(sees(caster, at(92, 94)));
        assert!(!sees(caster, at(100, 108)), "dy +8 is outside the window");
        assert!(!sees(caster, at(100, 93)), "dy -7 is outside the window");
        assert!(!sees(caster, at(110, 100)), "dx +10 is outside the window");
        assert!(!sees(caster, at(91, 100)), "dx -9 is outside the window");
    }
}

/// ATTACK-2: the swing weapon of the production Item policies, and the creature's block,
/// defence and armor (`player.cpp:405-464`, `creature.cpp:958-990`).
#[cfg(test)]
#[allow(clippy::expect_used)]
mod weapon_tests {
    use super::*;
    use crate::durability::item_mint::TypedDefinitionRef;
    use oteryn_gameplay_combat_rules::resolution::MeleeSkill;

    fn item(slot: u8, tibia_id: u32) -> EquippedItem {
        EquippedItem {
            tier: 0,
            slot,
            item_instance_id: [slot; 16],
            definition: TypedDefinitionRef {
                family: "Item".into(),
                production_key: format!("oteryn:item.tibia.i{tibia_id}"),
                revision_ref: "definition-r1".into(),
            },
            quantity: 1,
            state_revision: 1,
        }
    }

    /// The production generation's Item policies, loaded once for every case.
    fn production() -> crate::content::ContentActivationController {
        let world = crate::foundation::WorldId::decode(&uuid(1)).expect("world id");
        crate::content::native_gameplay::test_support::activated_with_loot_tables(world, None).0
    }

    fn weapon_of(
        controller: &crate::content::ContentActivationController,
        items: &[(u8, u32)],
    ) -> Option<SwingWeapon> {
        let content = controller
            .active()
            .and_then(|active| active.native_gameplay())
            .expect("the production generation");
        let items: Vec<_> = items
            .iter()
            .map(|(slot, tibia_id)| item(*slot, *tibia_id))
            .collect();
        swing_weapon(content, &items)
    }

    #[test]
    fn a_held_melee_weapon_swings_with_its_attack_and_anything_else_with_fists() {
        let production = production();
        let weapon_of = |items: &[(u8, u32)]| weapon_of(&production, items);
        // Sword (3264, attack 14), mace (3286, club, attack 16), wooden shield (3412),
        // spear (3277, distance), arrow (3447, ammunition), wand of darkness (25760).
        // The staff (3289) is a Monk fist weapon with attack 22 since the Monk Vocation
        // Update (MONKFIX-1); before that it was a club weapon with attack 10, which is why
        // the club cases below use the mace.
        assert_eq!(weapon_of(&[]), Some(SwingWeapon::Fists));
        assert_eq!(
            weapon_of(&[(5, 3264)]),
            Some(SwingWeapon::Melee {
                attack: 14,
                elemental: None,
                skill: MeleeSkill::Sword
            })
        );
        assert_eq!(
            weapon_of(&[(6, 3286)]),
            Some(SwingWeapon::Melee {
                attack: 16,
                elemental: None,
                skill: MeleeSkill::Club
            })
        );
        assert_eq!(
            weapon_of(&[(6, 3289)]),
            Some(SwingWeapon::Melee {
                attack: 22,
                elemental: None,
                skill: MeleeSkill::Fist
            })
        );
        assert_eq!(
            weapon_of(&[(6, 3412), (5, 3264)]),
            Some(SwingWeapon::Melee {
                attack: 14,
                elemental: None,
                skill: MeleeSkill::Sword
            }),
            "a shield is skipped for the other hand"
        );
        assert_eq!(
            weapon_of(&[(6, 3286), (5, 3264)]),
            Some(SwingWeapon::Melee {
                attack: 16,
                elemental: None,
                skill: MeleeSkill::Club
            }),
            "the left hand is read first"
        );
        assert_eq!(weapon_of(&[(6, 3412)]), Some(SwingWeapon::Fists));
        assert_eq!(weapon_of(&[(5, 3277)]), Some(SwingWeapon::Fists));
        assert_eq!(weapon_of(&[(5, 25760)]), Some(SwingWeapon::Fists));
        assert_eq!(
            weapon_of(&[(6, 3059), (5, 3074)]),
            Some(SwingWeapon::Fists),
            "the starter spellbook must let the main-hand wand reach ranged resolution"
        );
        assert_eq!(
            weapon_of(&[(6, 3447), (5, 3264)]),
            Some(SwingWeapon::Melee {
                attack: 14,
                elemental: None,
                skill: MeleeSkill::Sword
            }),
            "ammunition is skipped"
        );
        assert_eq!(
            weapon_of(&[(10, 3264)]),
            Some(SwingWeapon::Fists),
            "only the hands are read"
        );
        // A hand item without Known weapon facts or policy fails closed: poison field (105)
        // has `weapon: UNKNOWN`; 1 names no policy.
        assert_eq!(weapon_of(&[(5, 105)]), None);
        assert_eq!(weapon_of(&[(6, 1)]), None);
    }

    fn uuid(tag: u8) -> [u8; 16] {
        [1, 0, 0, 0, 0, 1, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, tag]
    }
}
