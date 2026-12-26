//! RANGED-ATTACK-1: ranged facts and costs of the existing auto-attack owner.

use crate::combat_attack::AttackConstants;
use crate::durability::spell_items_abi::{SourceCasterOrigin, SpellItemOperation};
use crate::durability::spell_owner_commit::{SpellCommitWindow, SpellLanePermit};
use crate::foundation::CommandRef;
use crate::gameplay_transport::attack::ranged::from_memory::DecidedShot;
use oteryn_gameplay_dispatch_core::gameplay_transport::attack::ChannelAttackStates;
use oteryn_gameplay_progression::hit_training::HitBlock;
pub mod from_memory;

use crate::content::native_gameplay::NativeGameplayState;
use crate::content::{
    ProjectV2RangedElement as Element, ProjectV2RangedWeapon, QualifiedNativeEntryRoom,
    ReferenceItemField, ReferenceWeaponType,
};
use crate::durability::character_equipment::{EquipmentSnapshot, EquippedItem};
use crate::durability::item_transfer::CurrentCharacterItemFence;
use crate::durability::spell_item_transaction as items;
use crate::durability::spell_items_abi::SpellItemTransactionRequest;
use crate::foundation::{ChannelRuntimeV1, MovementLocalPosition, MovementPositionSnapshot};
use crate::foundation::{ExactActorRef, GameSessionId};
use crate::gameplay_transport::actor_spell::native_combat_cast;
use crate::gameplay_transport::pvp_live::PreparedPvpTarget;
use crate::spell::cast::PlayerSpellState;
use oteryn_gameplay_dispatch_core::gameplay_transport::actor_spell::ChannelSpellStates;
use oteryn_gameplay_dispatch_core::gameplay_transport::attack::drain::SelectedSwing;
use oteryn_gameplay_dispatch_core::gameplay_transport::attack::ranged::{
    Consumption, ScriptedArrow,
};
pub(crate) use oteryn_gameplay_dispatch_core::gameplay_transport::attack::ranged::{
    RangedDamage, RangedLoadout,
};
use oteryn_gameplay_dispatch_core::gameplay_transport::attack::{ActorAttack, target_facts};
use oteryn_gameplay_durability::durability::native_world_read::{
    NativeWorldReadError, PreparedProjectileMap,
};
use oteryn_simulation_determinism::{
    DecisionOccurrenceId, GameplayDecisionRoot, SemanticTimeMicros,
};
use sha2::{Digest, Sha256};
use std::sync::Arc;

#[derive(Debug, Clone)]
pub enum ShotImpact {
    Ordinary,
    Refused,
    Area(Vec<ExactActorRef>),
}

#[derive(Debug, Clone)]
pub struct PendingShot {
    pub actor: ExactActorRef,
    pub session: GameSessionId,
    pub fence: CurrentCharacterItemFence,
    pub before: PlayerSpellState,
    pub paid: PlayerSpellState,
    pub request: SpellItemTransactionRequest,
    pub impact: ShotImpact,
    /// The shooter's claim of [`ChannelAttackStates::claim_shot`] while the shot is being paid.
    pub in_flight: Option<Arc<()>>,
}

impl PendingShot {
    /// A shot that consumes no item has no durable payment.
    pub fn is_free(&self) -> bool {
        self.request.operations.is_empty()
    }
}

// Crystal weapons.cpp selects among the center and its eight neighbours.
pub const MISS_OFFSETS: [(i32, i32); 9] = [
    (-1, -1),
    (0, -1),
    (1, -1),
    (-1, 0),
    (0, 0),
    (1, 0),
    (-1, 1),
    (0, 1),
    (1, 1),
];

pub fn missile_can_land(tile: Option<(native_combat_cast::TileFlags, bool)>) -> bool {
    tile.is_some_and(|(flags, immovable)| flags.present && !immovable)
}

pub fn area_candidates(
    entry: &ActorAttack,
    runtime: &ChannelRuntimeV1,
    room: &QualifiedNativeEntryRoom,
    center: MovementLocalPosition,
    radius: u32,
    now: SemanticTimeMicros,
) -> Vec<(ExactActorRef, MovementLocalPosition)> {
    let visible = runtime.visible_entities_near(center, u16::try_from(radius).unwrap_or(u16::MAX));
    visible
        .creatures
        .iter()
        .chain(visible.players.iter())
        .filter_map(|row| {
            let actor = row.actor;
            let at = runtime.read_actor_position(actor).ok()?.position();
            if actor == entry.actor
                || at.floor != center.floor
                || center.x.abs_diff(at.x).max(center.y.abs_diff(at.y)) > radius
            {
                return None;
            }
            let facts = target_facts(runtime, room, entry.actor, entry.session, actor, now).ok()?;
            (facts.present_and_visible
                && facts.attackable_kind
                && facts.alive
                && !facts.attacker_in_protection_zone
                && !facts.target_in_protection_zone
                && !facts.attacker_reentry_protected
                && !facts.target_reentry_protected)
                .then_some((actor, at))
        })
        .collect()
}

// The miss tile may move by one cell. Prepare native health metadata for
// every possible blast target before the combat owner takes the real swing.
pub fn possible_area_targets(
    entry: &ActorAttack,
    selected: &SelectedSwing,
    runtime: &ChannelRuntimeV1,
    room: &QualifiedNativeEntryRoom,
    now: SemanticTimeMicros,
) -> Vec<ExactActorRef> {
    let Some(arrow) = selected
        .weapon
        .ranged
        .as_ref()
        .and_then(|ranged| ranged.scripted_arrow())
        .filter(|arrow| arrow.is_area())
    else {
        return Vec::new();
    };
    let Ok(center) = runtime.read_actor_position(selected.target) else {
        return Vec::new();
    };
    area_candidates(
        entry,
        runtime,
        room,
        center.position(),
        arrow.radius() + 1,
        now,
    )
    .into_iter()
    .map(|(actor, _)| actor)
    .collect()
}

pub fn poison_definition() -> Option<crate::foundation::ConditionDefinition> {
    use crate::foundation::ConditionDefinition;
    use crate::foundation::DotElement;
    use oteryn_gameplay_foundation::foundation::condition::DamageSchedule;
    use oteryn_gameplay_foundation::foundation::condition::DamageSegment;

    // Crystal poison_arrow.lua:7–12. The first tick is delayed by the full interval.
    ConditionDefinition::new_damage_schedule(
        crate::gameplay_transport::pvp_live::POISON_ARROW_CONDITION,
        1,
        DotElement::Poison,
        DamageSchedule::Fixed {
            delayed: true,
            segments: [(4, 3), (9, 2), (20, 1)]
                .map(|(count, amount)| DamageSegment {
                    count,
                    amount,
                    interval_ms: 4_000,
                })
                .into(),
        },
    )
}

pub fn apply_creature_poison(
    runtime: &mut ChannelRuntimeV1,
    target: ExactActorRef,
    source: ExactActorRef,
    root: &GameplayDecisionRoot,
    occurrence: DecisionOccurrenceId,
    now: SemanticTimeMicros,
) {
    let (Ok(before), Some(definition)) = (runtime.companion_snapshot(target), poison_definition())
    else {
        return;
    };
    let facts = crate::foundation::ApplicationFacts {
        now: now.get(),
        base_speed: 0,
        mana_shield_capacity: 0,
        target_reentry_protected: false,
        source_reentry_protected: false,
        target_is_player: false,
        decision_root: root,
        occurrence,
    };
    let mut next = before.state.clone();
    if next
        .conditions
        .apply(
            &definition,
            Some(source),
            crate::foundation::ConditionSourceKind::Player,
            &next.policy.condition_immunities,
            &facts,
        )
        .is_ok()
    {
        let _ = runtime.compare_companion_state(&before, next);
    }
}

pub fn loadout(
    content: &NativeGameplayState,
    equipment: &EquipmentSnapshot,
    quiver_entries: &[EquippedItem],
    level: u32,
) -> Option<Option<Arc<RangedLoadout>>> {
    for slot in [6, 5] {
        let Some(weapon) = equipment.items.iter().find(|item| item.slot == slot) else {
            continue;
        };
        let policy = content.item_policy(
            &weapon.definition.production_key,
            &weapon.definition.revision_ref,
        )?;
        if let Some(profile) = &policy.record().authoring.ranged {
            let (range, damage, projectile, projectile_min_level) = match profile {
                ProjectV2RangedWeapon::Distance {
                    attack,
                    range_cells,
                    hit_chance,
                    ammunition,
                    ..
                } => {
                    // Extra quiver precedes Shield, then legacy direct-slot ammunition.
                    let candidates: Vec<_> = quiver_entries
                        .iter()
                        .map(|item| (item, true))
                        .chain(
                            equipment
                                .items
                                .iter()
                                .filter(|i| i.slot == 10)
                                .map(|item| (item, false)),
                        )
                        .filter_map(|(item, in_quiver)| {
                            use crate::content::ReferenceItemField::Conflict;
                            use crate::content::ReferenceItemField::Known;
                            use crate::content::ReferenceItemField::NotApplicable;
                            use crate::content::ReferenceItemField::Unknown;
                            let policy = content.item_policy(
                                &item.definition.production_key,
                                &item.definition.revision_ref,
                            )?;
                            let record = policy.record();
                            let profile = record.authoring.ranged.as_ref()?;
                            let ProjectV2RangedWeapon::Ammunition {
                                ammunition: kind, ..
                            } = profile
                            else {
                                return None;
                            };
                            let minimum = if in_quiver {
                                match &record.semantics.use_requirements {
                                    Known(requirements) => match requirements.min_level {
                                        Known(minimum) => minimum,
                                        Unknown | NotApplicable => 0,
                                        Conflict => return None,
                                    },
                                    Unknown | NotApplicable => 0,
                                    Conflict => return None,
                                }
                            } else {
                                0
                            };
                            (level >= u32::from(minimum)).then_some(
                                oteryn_gameplay_items::quick_loot::Ammunition {
                                    key: (item, profile, minimum),
                                    kind,
                                    quantity: item.quantity,
                                },
                            )
                        })
                        .collect();
                    let ammo = oteryn_gameplay_items::quick_loot::select_quiver_ammunition(
                        &ammunition,
                        &candidates,
                    )
                    .map(|ammo| ammo.key);
                    let (ammo_attack, chance, cap, element, elemental_attack) = match ammo {
                        Some((
                            _,
                            ProjectV2RangedWeapon::Ammunition {
                                attack,
                                hit_chance,
                                max_hit_chance,
                                element,
                                elemental_attack,
                                ..
                            },
                            _,
                        )) => (
                            *attack,
                            *hit_chance,
                            *max_hit_chance,
                            *element,
                            *elemental_attack,
                        ),
                        _ => (0, 0, 0, Element::Physical, 0),
                    };
                    (
                        *range_cells,
                        RangedDamage::Distance {
                            attack: u32::from(ammo_attack),
                            launcher_attack: u32::from(*attack),
                            elemental_attack: u32::from(elemental_attack),
                            element,
                            chance,
                            cap,
                            launcher_bonus: *hit_chance,
                        },
                        ammo.map(|(item, _, _)| item.clone()),
                        ammo.map_or(0, |(_, _, minimum)| minimum),
                    )
                }
                ProjectV2RangedWeapon::Throwing {
                    attack,
                    range_cells,
                    hit_chance,
                    max_hit_chance,
                    element,
                    elemental_attack,
                } => (
                    *range_cells,
                    RangedDamage::Distance {
                        attack: u32::from(*attack),
                        launcher_attack: 0,
                        elemental_attack: u32::from(*elemental_attack),
                        element: *element,
                        chance: *hit_chance,
                        cap: *max_hit_chance,
                        launcher_bonus: 0,
                    },
                    Some(weapon.clone()),
                    0,
                ),
                ProjectV2RangedWeapon::Wand(magic) | ProjectV2RangedWeapon::Rod(magic) => (
                    // TibiaWiki (fandom) `range` 4 and Crystal items.xml supply the Eldritch
                    // wands' attack ranges; the pinned Canary entries omit this field.
                    match weapon.definition.production_key.as_str() {
                        "oteryn:item.tibia.i36668" | "oteryn:item.tibia.i36669" => 4,
                        _ => magic.range_cells,
                    },
                    RangedDamage::Magic {
                        min: magic.damage_min,
                        max: magic.damage_max,
                        element: magic.element,
                        mana: magic.mana_per_shot,
                    },
                    None,
                    0,
                ),
                ProjectV2RangedWeapon::Ammunition { .. } => continue,
            };
            return Some(Some(Arc::new(RangedLoadout {
                equipment: equipment.clone(),
                weapon: weapon.clone(),
                projectile,
                projectile_min_level,
                ammunition_selection_level: (!quiver_entries.is_empty()
                    && matches!(profile, ProjectV2RangedWeapon::Distance { .. }))
                .then_some(level),
                range,
                consumption: match profile {
                    ProjectV2RangedWeapon::Distance { .. } => Consumption::Always,
                    ProjectV2RangedWeapon::Throwing { .. } => {
                        throwing_consumption(&weapon.definition.production_key)?
                    }
                    _ => Consumption::Never,
                },
                damage,
            })));
        }
        let ReferenceItemField::Known(semantics) = &policy.record().semantics.weapon else {
            if policy.record().semantics.weapon == ReferenceItemField::NotApplicable {
                continue;
            }
            return None;
        };
        match semantics.weapon_type {
            ReferenceItemField::Known(
                ReferenceWeaponType::Shield
                | ReferenceWeaponType::Spellbook
                | ReferenceWeaponType::Ammunition,
            ) => continue,
            // Missing ranged authoring cannot silently turn a weapon into a fist attack.
            ReferenceItemField::Known(
                ReferenceWeaponType::Distance | ReferenceWeaponType::Wand,
            ) => return None,
            _ => return Some(None),
        }
    }
    Some(None)
}

/// Pinned Canary items.xml nested weapon registration. At 47dfd51 these items use
/// WEAPONACTION_NONE and break in the hand; none registers WEAPONACTION_MOVE.
/// Viper star overrides its XML registration in weapons/scripts/viper_star.lua:33.
pub fn throwing_consumption(key: &str) -> Option<Consumption> {
    Some(match key {
        "oteryn:item.tibia.i2992" => Consumption::Always,
        "oteryn:item.tibia.i1781"
        | "oteryn:item.tibia.i3277"
        | "oteryn:item.tibia.i7378"
        | "oteryn:item.tibia.i17110" => Consumption::Break(3),
        "oteryn:item.tibia.i3287" => Consumption::Break(10),
        "oteryn:item.tibia.i3298" => Consumption::Break(7),
        "oteryn:item.tibia.i3347" => Consumption::Break(6),
        "oteryn:item.tibia.i7366" => Consumption::Break(9),
        "oteryn:item.tibia.i7367" => Consumption::Break(1),
        "oteryn:item.tibia.i7368" => Consumption::Break(33),
        "oteryn:item.tibia.i21158" => Consumption::Break(2),
        "oteryn:item.tibia.i25735" => Consumption::Break(40),
        // Crystal 201189f8 items.xml:49172 registers the Royal Star as a missile.
        "oteryn:item.tibia.i25759" => Consumption::Break(30),
        "oteryn:item.tibia.i22870" | "oteryn:item.tibia.i40535" => Consumption::Never,
        _ => return None,
    })
}

pub fn cost_binding(
    before: &crate::spell::cast::PlayerSpellState,
    after: &crate::spell::cast::PlayerSpellState,
) -> crate::durability::spell_items_abi::CastCostBinding {
    use sha2::Digest;
    use sha2::Sha256;
    let digest = |state: &crate::spell::cast::PlayerSpellState| -> [u8; 32] {
        Sha256::new()
            .chain_update(b"oteryn:ranged-cost:v1")
            .chain_update(state.revision().to_be_bytes())
            .chain_update(format!("{:?}", state.vitals()))
            .finalize()
            .into()
    };
    let a = before.vitals();
    let b = after.vitals();
    crate::durability::spell_items_abi::CastCostBinding {
        vitals_revision_before: before.revision(),
        vitals_revision_after: after.revision(),
        mana_before: a.mana,
        mana_after: b.mana,
        soul_before: a.soul,
        soul_after: b.soul,
        cooldowns_before: before.source_cooldown_deadlines(),
        cooldowns_after: after.source_cooldown_deadlines(),
        caster_digest_before: digest(before),
        caster_digest_after: digest(after),
    }
}

/// The answer of one shot payment.
pub enum ShotPayment {
    Paid,
    /// Proven uncommitted: nothing was paid.
    Refused,
    /// The payment may be durable. The lane resolves it.
    Unknown,
}

#[cfg(any(test, feature = "test-support"))]
pub struct ShotReadPause {
    pub session: GameSessionId,
    pub entered: tokio::sync::oneshot::Sender<()>,
    pub resume: tokio::sync::oneshot::Receiver<()>,
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    pub static PAUSE_SHOT_READ: std::cell::RefCell<Option<ShotReadPause>> = const { std::cell::RefCell::new(None) };
    pub static PAUSE_SHOT_PAYMENT: std::cell::RefCell<Option<ShotReadPause>> = const { std::cell::RefCell::new(None) };
    pub static LOSE_SHOT_ACK: std::cell::Cell<Option<GameSessionId>> = const { std::cell::Cell::new(None) };
}

#[cfg(any(test, feature = "test-support"))]
pub fn lose_shot_ack_for(session: GameSessionId) {
    LOSE_SHOT_ACK.with(|fault| fault.set(Some(session)));
}

#[cfg(any(test, feature = "test-support"))]
pub fn pause_shot_read_for(
    session: GameSessionId,
    entered: tokio::sync::oneshot::Sender<()>,
    resume: tokio::sync::oneshot::Receiver<()>,
) {
    PAUSE_SHOT_READ.with(|pause| {
        *pause.borrow_mut() = Some(ShotReadPause {
            session,
            entered,
            resume,
        });
    });
}

/// Holds the payment of the session's next shot before its transaction starts.
#[cfg(any(test, feature = "test-support"))]
pub fn pause_shot_payment_for(
    session: GameSessionId,
    entered: tokio::sync::oneshot::Sender<()>,
    resume: tokio::sync::oneshot::Receiver<()>,
) {
    PAUSE_SHOT_PAYMENT.with(|pause| {
        *pause.borrow_mut() = Some(ShotReadPause {
            session,
            entered,
            resume,
        });
    });
}

pub fn park(attempt: PendingShot) -> Box<dyn std::any::Any + Send> {
    Box::new(native_combat_cast::UnresolvedSpellCommit::Ranged(Box::new(
        attempt,
    )))
}

/// Whether `actor` still controls its Character in the session, connection, lease and Channel
/// ownership of `fence`. A pending write fence on the actor refuses it as well.
pub fn shooter_holds(
    runtime: &ChannelRuntimeV1,
    states: &ChannelSpellStates,
    actor: ExactActorRef,
    session: GameSessionId,
    fence: CurrentCharacterItemFence,
) -> bool {
    fence.game_session_id == session
        && states.current_cooldown_transport(actor, session, fence.connection_generation.get())
        && runtime.binding().runtime_scope() == fence.runtime_scope
        && runtime.binding().scope_generation() == fence.scope_ownership_generation
        && runtime
            .bound_attacker_lease(actor, session)
            .is_ok_and(|lease| {
                lease.character_id().as_bytes() == fence.character_id.as_bytes()
                    && lease.generation() == fence.character_lease_generation
            })
}

/// The players one staged shot may hit. They are captured with the shot under the runtime and
/// spell-state guards; their PvP legality is read without a guard.
pub struct ShotPlayers {
    /// The player the shot aims at. Its refusal costs nothing; another one leaves the blast.
    pub aimed: Option<ExactActorRef>,
    pub prepared: Vec<(ExactActorRef, PreparedPvpTarget)>,
}

impl ShotPlayers {
    /// `None` when the aimed player may not be attacked now.
    #[allow(clippy::too_many_arguments)]
    pub fn capture(
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        objects: &crate::world_runtime::LocalObjectRuntime,
        room: &QualifiedNativeEntryRoom,
        entry: &ActorAttack,
        selected: &SelectedSwing,
        staged: &StagedShot,
        now: SemanticTimeMicros,
    ) -> Option<Self> {
        let aimed = (!runtime.contains_live_creature(selected.target)).then_some(selected.target);
        let mut prepared = Vec::new();
        let others = staged
            .candidates
            .iter()
            .map(|(actor, _)| *actor)
            .filter(|actor| Some(*actor) != aimed && !runtime.contains_live_creature(*actor));
        for actor in aimed.into_iter().chain(others) {
            let player = (!states.player_hidden_from(runtime, entry.actor, actor, now))
                .then(|| {
                    PreparedPvpTarget::capture(
                        runtime,
                        states,
                        room,
                        objects,
                        (entry.actor, entry.session),
                        actor,
                    )
                })
                .flatten();
            match player {
                Some(player) => prepared.push((actor, player)),
                None if aimed == Some(actor) => return None,
                None => {}
            }
        }
        Some(Self { aimed, prepared })
    }

    /// Rechecks the read players under the guards. `false` when the aimed player changed; any
    /// other changed or refused player leaves the blast.
    #[allow(clippy::too_many_arguments)]
    pub fn recheck(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        objects: &crate::world_runtime::LocalObjectRuntime,
        room: &QualifiedNativeEntryRoom,
        equipment: &crate::gameplay_transport::attack::drain::PvpEquipment,
        now: SemanticTimeMicros,
        attempt: &mut PendingShot,
    ) -> bool {
        let shooter = attempt.actor;
        let current = |target: ExactActorRef| {
            self.prepared.iter().any(|(actor, player)| {
                *actor == target
                    && player.current_for(runtime, states, room, objects)
                    && !states.player_hidden_from(runtime, shooter, target, now)
                    && equipment
                        .get(&target.placement_identity())
                        .is_none_or(|read| read.matches_runtime(runtime, target))
            })
        };
        if let ShotImpact::Area(targets) = &mut attempt.impact {
            targets.retain(|target| runtime.contains_live_creature(*target) || current(*target));
        }
        self.aimed.is_none_or(current)
    }
}

pub struct StagedShot {
    pub map: PreparedProjectileMap,
    pub from: MovementPositionSnapshot,
    pub to: MovementPositionSnapshot,
    pub before: PlayerSpellState,
    pub paid: PlayerSpellState,
    pub area: Option<(ScriptedArrow, bool)>,
    pub candidates: Vec<(ExactActorRef, MovementLocalPosition)>,
    pub projectile: Option<EquippedItem>,
    /// The Ground in memory when the shot was staged.
    pub facts: Option<Arc<crate::durability::monster_turn_facts::MonsterTurnFacts>>,
}

impl StagedShot {
    #[allow(
        clippy::too_many_arguments,
        reason = "revalidates the shot against each current owner"
    )]
    pub fn current_for(
        &self,
        runtime: &ChannelRuntimeV1,
        states: &ChannelSpellStates,
        objects: &crate::world_runtime::LocalObjectRuntime,
        room: &QualifiedNativeEntryRoom,
        entry: &ActorAttack,
        selected: &SelectedSwing,
        fence: CurrentCharacterItemFence,
    ) -> bool {
        self.map.current_for(room, runtime, objects)
            && entry.weapon.as_ref().is_some_and(|weapon| {
                weapon.matches_level(Some(self.before.character_facts().level))
            })
            && selected.swing.lineage.game_session_id() == entry.session
            && shooter_holds(runtime, states, entry.actor, entry.session, fence)
            && states
                .get(runtime, entry.actor, entry.session)
                .is_some_and(|state| {
                    state.revision() == self.before.revision()
                        && state.vitals() == self.before.vitals()
                        && state.character_facts().level == self.before.character_facts().level
                })
            && runtime.read_actor_position(entry.actor) == Ok(self.from)
            && runtime.read_actor_position(selected.target) == Ok(self.to)
            && self.area.is_none_or(|(arrow, _)| {
                self.candidates
                    == area_candidates(
                        entry,
                        runtime,
                        room,
                        self.to.position(),
                        arrow.radius() + 1,
                        selected.swing.at,
                    )
            })
    }

    pub async fn stored_tile(
        &self,
        tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
        authority: &items::SpellItemAuthority,
        room: &QualifiedNativeEntryRoom,
        position: MovementLocalPosition,
    ) -> Result<Option<(native_combat_cast::TileFlags, bool)>, crate::durability::DurabilityError>
    {
        use crate::content::SpellTileLookupError;
        use crate::durability::DurabilityError;
        use oteryn_gameplay_spell_rules::dispatch_plans::geometry::TileFlags;

        let cells = room.movement_cells();
        let cell = crate::content::LogicalCell {
            x: position.x,
            y: position.y,
            z: i32::from(position.floor),
        };
        if matches!(
            cells.spell_tiles().lookup(cells.scope(), cell),
            Err(SpellTileLookupError::Absent)
        ) {
            return Ok(Some((native_combat_cast::OUTSIDE_MAP, false)));
        }
        match self.map.read_tile(tx, authority, room, position).await {
            Ok(Some((tile, actual))) => Ok(Some((
                TileFlags {
                    projectile: tile.flags().block_projectile
                        || actual.items.iter().any(|i| i.blocks_projectile),
                    solid: tile.flags().block_solid
                        || actual.items.iter().any(|i| i.blocks_movement),
                    floor_change: tile.flags().floor_change,
                    protection: tile.flags().protection_zone,
                    present: tile.ground_present(),
                },
                tile.flags().immovable_block_solid,
            ))),
            Ok(None)
            | Err(
                NativeWorldReadError::MissingTileMetadata
                | NativeWorldReadError::MissingDynamicProjectileFlags,
            ) => Ok(None),
            Err(_) => Err(DurabilityError::Unavailable),
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub fn train_distance(
    states: &mut ChannelSpellStates,
    runtime: &ChannelRuntimeV1,
    content: &NativeGameplayState,
    entry: &ActorAttack,
    hit: Option<oteryn_gameplay_progression::hit_training::HitBlock>,
    now: SemanticTimeMicros,
    trained: &mut crate::gameplay_transport::attack::skill_training::TrainingDue,
) {
    crate::gameplay_transport::attack::skill_training::train_hit(
        states,
        runtime,
        content.training_formula(),
        entry.actor,
        entry.session,
        oteryn_gameplay_progression::hit_training::SkillFamily::Distance,
        now.get(),
        |hits| hits.distance_shot(hit),
        trained,
    );
}

pub fn immune(
    ranged: &RangedLoadout,
    policy: &crate::content::creature_policy::CompiledCreaturePolicy,
    offence: &oteryn_gameplay_combat_rules::resolution::equipped_offence::EquippedOffence,
) -> bool {
    let (physical, elemental, element) = ranged
        .split(100)
        .and_then(|(p, s, e)| offence.convert_physical(p, s, e))
        .unwrap_or((0, 0, Element::Physical));
    (physical == 0 || policy.damage_immunities.iter().any(|key| key == "physical"))
        && (elemental == 0
            || policy
                .damage_immunities
                .iter()
                .any(|key| key == element_key(element)))
}

pub fn element_key(element: Element) -> &'static str {
    match element {
        Element::Physical => "physical",
        Element::Death => "death",
        Element::Earth => "earth",
        Element::Energy => "energy",
        Element::Fire => "fire",
        Element::Ice => "ice",
    }
}

pub struct CreatureShot {
    pub parts: [i64; 2],
    pub blocks: (Option<HitBlock>, HitBlock),
}

pub fn creature_damage(
    ranged: &RangedLoadout,
    policy: &crate::content::creature_policy::CompiledCreaturePolicy,
    (physical, elemental, element): (i64, i64, Element),
    (root, constants, actor, lineage, ordinal): (
        &GameplayDecisionRoot,
        &AttackConstants,
        ExactActorRef,
        CommandRef,
        u16,
    ),
    wheel: Option<(&crate::spell::cast::PlayerSpellState, u64)>,
) -> Option<CreatureShot> {
    use oteryn_gameplay_combat_rules::resolution::creature_damage_response_with_reduction;
    use oteryn_gameplay_combat_rules::resolution::swing_mitigated_with_block;
    let bow = wheel.is_some_and(|(state, now)| {
        state
            .wheel_effects_at(now)
            .is_some_and(|effects| effects.active_unique_perks.contains("ballistic_mastery"))
            && state.wheel_equipment().and_then(|hands| hands.ammunition())
                == Some(crate::content::ReferenceAmmoType::Arrow)
    });
    let is_immune = |element| policy.damage_immunities.iter().any(|key| key == element);
    let after_armor = |damage: i64| -> Option<(i64, HitBlock)> {
        swing_mitigated_with_block(
            root,
            constants,
            actor.placement_identity(),
            (
                *lineage.game_session_id().as_bytes(),
                lineage.command_id().get(),
            ),
            ordinal,
            damage,
            None,
            policy.armor?,
        )
    };
    // Crystal `blockHit` with BLOCKARMOR: a storm arrow's only primary meets armor
    // whatever its element.
    if ranged.storm_element().is_some() {
        let key = element_key(element);
        let (landed, block) = if is_immune(key) {
            (0, HitBlock::Immunity)
        } else {
            let (landed, block) = after_armor(elemental)?;
            (
                creature_damage_response_with_reduction(policy, landed, key, 0)?,
                block,
            )
        };
        return Some(CreatureShot {
            parts: [0, landed],
            blocks: (None, block),
        });
    }
    let (physical, primary_block) = if matches!(ranged.damage, RangedDamage::Magic { .. }) {
        (0, HitBlock::Unblocked)
    } else if is_immune("physical") {
        (0, HitBlock::Immunity)
    } else {
        let (physical, block) = after_armor(physical)?;
        (
            creature_damage_response_with_reduction(
                policy,
                physical,
                "physical",
                if bow { 2 } else { 0 },
            )?,
            block,
        )
    };
    let key = element_key(element);
    let elemental = creature_damage_response_with_reduction(
        policy,
        elemental,
        key,
        if bow && key == "physical" { 2 } else { 0 },
    )?;
    let training = if element == Element::Physical {
        (None, primary_block)
    } else {
        (
            Some(primary_block),
            if is_immune(key) {
                HitBlock::Immunity
            } else {
                HitBlock::Unblocked
            },
        )
    };
    Some(CreatureShot {
        parts: [physical, elemental],
        blocks: training,
    })
}

// Distance weapons keep their elemental contribution in the secondary slot;
// wands/rods and elemental storm arrows store their ONLY primary in the elemental slot.
pub fn native_health_primary_components(
    elemental_primary: bool,
    [physical, elemental]: [i64; 2],
    observation: Option<&crate::foundation::NativeHealthChangeObservation>,
) -> Option<[i64; 2]> {
    let Some(observation) = observation else {
        return Some([physical, elemental]);
    };
    let primary = |value: i64| {
        observation
            .primary(value.checked_neg()?)
            .ok()?
            .checked_neg()
    };
    if elemental_primary {
        Some([physical, primary(elemental)?])
    } else {
        Some([primary(physical)?, elemental])
    }
}

/// Whether two reads hold the same equipment. The character revision also moves with writes that
/// change no item, such as an experience award.
pub fn same_equipment(actual: &EquipmentSnapshot, read: &EquipmentSnapshot) -> bool {
    actual.character == read.character
        && actual.content_digest == read.content_digest
        && actual.revision == read.revision
        && actual.combat_mode == read.combat_mode
        && actual.items == read.items
}

/// Whether no cell between two positions can block a shot.
pub fn sight_is_free(from: MovementLocalPosition, to: MovementLocalPosition) -> bool {
    oteryn_gameplay_durability::durability::native_world_read::source_sight_steps(from, to)
        .is_ok_and(|cells| cells.iter().all(|(_, exempt)| *exempt))
}

/// The ammunition one shot takes from the shooter.
pub fn spent_ammunition(
    request: &SpellItemTransactionRequest,
) -> Option<crate::durability::spell_items_abi::DurableInventoryConsumption> {
    request
        .operations
        .iter()
        .find_map(|operation| match operation {
            SpellItemOperation::ConsumeInventory(spent) => Some(spent.clone()),
            _ => None,
        })
}

/// One decided shot with its cost, ready to be paid.
pub fn pending_shot(
    content: &NativeGameplayState,
    (actor, session): (ExactActorRef, GameSessionId),
    selected: &SelectedSwing,
    staged: &StagedShot,
    fence: CurrentCharacterItemFence,
    (operations, impact): DecidedShot,
) -> Option<PendingShot> {
    Some(PendingShot {
        actor,
        session,
        fence,
        request: SpellItemTransactionRequest {
            swing_ordinal: Some(selected.ordinal),
            command: selected.swing.lineage,
            spell: selected.weapon.ranged.as_ref()?.weapon.definition.clone(),
            catalog_digest: content.source_digest(),
            transaction_id: crate::operator_files::uuid_v7().ok()?,
            event_id: crate::operator_files::uuid_v7().ok()?,
            cost: cost_binding(&staged.before, &staged.paid),
            caster_origin: Some(SourceCasterOrigin {
                actor,
                character_lease_generation: fence.character_lease_generation,
            }),
            operations,
            companion: None,
            direct_companion: None,
        },
        before: staged.before.clone(),
        paid: staged.paid.clone(),
        impact,
        in_flight: None,
    })
}

/// Opens the commit window of a claimed shot. From here the attempt owns the claim.
pub fn open_shot_window(
    permit: &mut SpellLanePermit,
    mut attempt: PendingShot,
    claim: Arc<()>,
) -> SpellCommitWindow<'_, PendingShot> {
    attempt.in_flight = Some(claim);
    permit.open_commit_window(attempt, park)
}

/// Installs the cost of a shot that consumes no item, in the owner turn that rechecked it.
pub fn install_free_shot(
    runtime: &ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    attempt: PendingShot,
) -> Option<ShotImpact> {
    states
        .commit(runtime, attempt.actor, attempt.session, attempt.paid)
        .then_some(attempt.impact)
}

/// Installs the durable cost of a shot and ends its claim. The shooter's state may have moved
/// while the payment ran, so a changed state takes the same cost as its own successor. A dead or
/// absent shooter has nothing left to settle.
pub fn settle_shot_cost(
    runtime: &ChannelRuntimeV1,
    states: &mut ChannelSpellStates,
    attack: &mut ChannelAttackStates,
    mut attempt: PendingShot,
    now: SemanticTimeMicros,
) {
    drop(attempt.in_flight.take());
    let (actor, session) = (attempt.actor, attempt.session);
    states
        .analyser
        .supplies(actor, session, &attempt.request.operations);
    let (before, paid) = (&attempt.before, &attempt.paid);
    let next = states.get(runtime, actor, session).and_then(|current| {
        if current.revision() == before.revision() && current.vitals() == before.vitals() {
            Some(paid.clone())
        } else {
            let mana = before.vitals().mana.saturating_sub(paid.vitals().mana);
            current.after_weapon_shot(mana, now.get())
        }
    });
    if let Some(next) = next {
        states.commit(runtime, actor, session, next);
    }
    // The ammunition changed: a weapon read that raced the payment must not be stored either.
    attack.forget_weapon(actor, session);
}
