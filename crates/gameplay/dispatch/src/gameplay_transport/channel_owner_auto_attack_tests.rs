//! ATTACK-1b (ATTACK-0 §3, §4, §9): the Channel owner's attack entries on a real
//! `ChannelRuntimeV1` with a native qualification rat, the two intent windows and the domain 10
//! continuity. The swing commit itself is tested in `runtime_actor_carrier::attacker_fence_tests`
//! and the swing-to-settlement composition in `tests/support/attack_kill_reward_postgres_cases.rs`.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

mod attack_chase_budget_tests;
mod attack_player_block_tests;
mod distance_accuracy_tests;
mod momentum_tests;
mod swing_claim_tests;

use super::*;
use crate::content::native_gameplay::{
    NativeGameplayInput, NativeGameplayMapProfile, PinnedGameplayBytes,
};
use crate::content::qualify_native_source_spell_world_with_gameplay;
use oteryn_protocol_oteryn::attack::ChaseMode;
use {
    crate::foundation::{ChannelId, ControlLossMark, NodeId, WorldId},
    oteryn_gameplay_content::content::{
        channel_content_pin::ChannelContentPin,
        creature_policy::{CompiledCreaturePolicies, CompiledCreaturePolicy, CreatureFlags},
    },
};

fn uuid(raw: u8) -> [u8; 16] {
    let mut bytes = [0; 16];
    bytes[6] = 0x70;
    bytes[8] = 0x80;
    bytes[15] = raw;
    bytes
}

fn at(micros: u64) -> SemanticTimeMicros {
    SemanticTimeMicros::from_micros(micros)
}

const T0: u64 = 10_000_000;

#[test]
fn helmet_momentum_shortens_eligible_cooldowns_only_on_an_in_fight_owner_tick() {
    use crate::gameplay_transport::actor_spell::ChannelSpellStates;
    use oteryn_gameplay_combat_rules::resolution::equipped_offence::EquippedOffence;

    let mut owner = owner();
    let (actor, session) = (owner.player, owner.session);
    let mut states = ChannelSpellStates::default();
    states.initialize(
        &owner.runtime,
        actor,
        session,
        super::super::actor_spell::tests::FACTS,
        (0, 0),
        at(T0),
    );
    let original = at(T0 + 1_024_000_000);
    let state = states.get_mut(&owner.runtime, actor, session).unwrap();
    state.install_equipped_offence(EquippedOffence {
        helmet_tier: 2,
        ..EquippedOffence::default()
    });
    state
        .cooldowns
        .spells
        .insert("fixture:spell".into(), original);
    for group in ["attack", "focus"] {
        state.cooldowns.groups.insert(group.into(), original);
    }

    for now in (T0..original.get()).step_by(2_000_000).map(at) {
        owner.attack.tick_momentum(
            &owner.runtime,
            &mut states,
            (actor, session),
            now,
            true,
            |_| Some(0),
        );
        let cooldowns = &states
            .get(&owner.runtime, actor, session)
            .unwrap()
            .cooldowns;
        assert_eq!(cooldowns.spell_ready_at("fixture:spell"), Some(original));
    }
    let mut activation = None;
    for now in (original.get()..original.get() + 1_024_000_000)
        .step_by(2_000_000)
        .map(at)
    {
        let deadline = now.checked_add(5_000_000).unwrap();
        let state = states.get_mut(&owner.runtime, actor, session).unwrap();
        state
            .cooldowns
            .spells
            .insert("fixture:spell".into(), deadline);
        for group in ["attack", "focus"] {
            state.cooldowns.groups.insert(group.into(), deadline);
        }
        super::super::pvp_live::lock_mut(&mut states, actor, session).on_pvp_hit(now);
        owner.attack.tick_momentum(
            &owner.runtime,
            &mut states,
            (actor, session),
            now,
            true,
            |_| Some(0),
        );
        let cooldowns = &states
            .get(&owner.runtime, actor, session)
            .unwrap()
            .cooldowns;
        assert_eq!(cooldowns.group_ready_at("attack"), Some(deadline));
        if cooldowns.spell_ready_at("fixture:spell") != Some(deadline) {
            let shortened = now.checked_add(3_000_000).unwrap();
            assert_eq!(cooldowns.spell_ready_at("fixture:spell"), Some(shortened));
            assert_eq!(cooldowns.group_ready_at("focus"), Some(shortened));
            activation = Some((now, shortened));
            break;
        }
    }
    let (now, shortened) = activation.expect("tier 2 Momentum must activate in combat");
    owner.attack.tick_momentum(
        &owner.runtime,
        &mut states,
        (actor, session),
        now,
        true,
        |_| Some(0),
    );
    let cooldowns = &states
        .get(&owner.runtime, actor, session)
        .unwrap()
        .cooldowns;
    assert_eq!(cooldowns.spell_ready_at("fixture:spell"), Some(shortened));
}

#[test]
fn helmet_momentum_owner_tick_includes_the_active_wheel_gem() -> Result<(), &'static str> {
    use crate::gameplay_transport::actor_spell::ChannelSpellStates;
    use oteryn_gameplay_combat_rules::resolution::equipped_offence::EquippedOffence;
    use oteryn_gameplay_progression::wheel_effects::WheelRuntimeEffects;

    let mut owner = owner();
    let (actor, session) = (owner.player, owner.session);
    let mut states = ChannelSpellStates::default();
    states
        .initialize(
            &owner.runtime,
            actor,
            session,
            crate::spell::cast::CharacterCastFacts {
                level: 500,
                ..super::super::actor_spell::tests::FACTS
            },
            (0, 0),
            at(T0),
        )
        .ok_or("caster initialization")?;

    let now = at(T0 + 2_000_000);
    let deadline = at(now.get() + 5_000_000);
    let state = states
        .get_mut(&owner.runtime, actor, session)
        .ok_or("caster")?;
    state.install_equipped_offence(EquippedOffence {
        helmet_tier: 2,
        ..EquippedOffence::default()
    });
    state
        .apply_owner_promotion_transition(true, true, Some(deadline.get()))
        .map_err(|_| "promoted premium caster")?;
    let mut wheel = WheelRuntimeEffects::default();
    wheel
        .sockets
        .gem_values_milli
        .insert(("momentum_chance".into(), String::new()), 330);
    state.install_wheel_effects(wheel);
    state
        .cooldowns
        .spells
        .insert("fixture:spell".into(), deadline);
    super::super::pvp_live::lock_mut(&mut states, actor, session).on_pvp_hit(at(T0));
    owner.attack.tick_momentum(
        &owner.runtime,
        &mut states,
        (actor, session),
        at(T0),
        true,
        |_| None,
    );
    // 4.2% falls between the tier-2 helmet's 4.05% and its 4.38% chance with the gem.
    owner.attack.tick_momentum(
        &owner.runtime,
        &mut states,
        (actor, session),
        now,
        true,
        |_| Some(4_200),
    );
    let state = states
        .get(&owner.runtime, actor, session)
        .ok_or("caster after tick")?;
    assert_eq!(
        state.cooldowns.spell_ready_at("fixture:spell"),
        Some(at(now.get() + 3_000_000))
    );
    Ok(())
}

fn rat_policy(digest: [u8; 32]) -> CompiledCreaturePolicies {
    CompiledCreaturePolicies::from_active_artifact(
        digest,
        vec![CompiledCreaturePolicy {
            definition_key: "fixture:rat".into(),
            definition_revision: "fixture:1".into(),
            display_name: "fixture Rat".into(),
            maximum_health: 20,
            forge_difficulty: None,
            base_speed: 110,
            outfit_look_type: 21,
            object_look_type: None,
            summonable: false,
            convinceable: false,
            mana_cost: None,
            is_familiar: false,
            condition_immunities: vec![],
            defense: Some(1),
            armor: Some(1),
            mitigation: None,
            resistances: vec![],
            damage_immunities: vec![],
            healing_from_damage: vec![],
            preferred_distance: Some(1),
            reward_boss: Some(false),
            blocked_by_nearby_players: false,
            flags: CreatureFlags {
                attackable: true,
                illusionable: false,
                health_hidden: false,
            },
        }],
    )
    .expect("qualified fixture table")
}

fn pinned(bytes: &[u8]) -> PinnedGameplayBytes {
    PinnedGameplayBytes {
        bytes: bytes.to_vec(),
        sha256: hex(&Sha256::digest(bytes)),
    }
}

/// The source-qualified Thalom spell world: its tiles carry the protection-zone flags.
/// Qualified once per test thread from constant inputs; the room is immutable and every
/// `Owner` builds its own runtime, sessions and attack state around a clone of it.
fn source_world() -> QualifiedNativeEntryRoom {
    thread_local! {
        static ROOM: QualifiedNativeEntryRoom = qualify_source_world();
    }
    ROOM.with(QualifiedNativeEntryRoom::clone)
}

fn qualify_source_world() -> QualifiedNativeEntryRoom {
    let input = NativeGameplayInput {
        cosmetics: NativeGameplayInput::unavailable_cosmetics(),
        native_map_profile: NativeGameplayMapProfile::AcceptedEntryR1,
        catalog: pinned(include_bytes!(
            "../../../../../tools/content-schema/spell-authoring/samples/executable-spell-catalog.json"
        )),
        source_selection: pinned(include_bytes!(
            "../../../../../tools/content-schema/spell-authoring/samples/executable-spell-source-selection.json"
        )),
        creature_profiles: pinned(include_bytes!(
            "../../../../../tools/content-schema/native-gameplay/creature_profiles.json"
        )),
        presentation_profiles: pinned(include_bytes!(
            "../../../../../tools/content-schema/native-gameplay/presentation_profiles.json"
        )),
        item_profiles: None,
        spell_appearances: None,
        build_training: None,
        familiar_config: None,
        familiar_defenses: None,
        wheel_profile: None,
        source_world: None,
        progression: None,
        item_keys: None,
        loot_tables: None,
    };
    qualify_native_source_spell_world_with_gameplay(
        WorldId::decode(&uuid(1)).unwrap(),
        &input,
        include_bytes!(
            "../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
        ),
    )
    .unwrap()
}

/// Thalom cells around the qualification spawn: (1,10) is in a protection zone, (1,11) and
/// (2,11) are not.
const OPEN_PLAYER: MovementLocalPosition = MovementLocalPosition {
    x: 2,
    y: 11,
    floor: -7,
};
const OPEN_RAT: MovementLocalPosition = MovementLocalPosition {
    x: 1,
    y: 11,
    floor: -7,
};
const PROTECTED: MovementLocalPosition = MovementLocalPosition {
    x: 1,
    y: 10,
    floor: -7,
};

/// The Thalom world with a player entering at `player_at` and a rat realized through the
/// qualification spawn path at `rat_at`.
struct Owner {
    room: QualifiedNativeEntryRoom,
    runtime: ChannelRuntimeV1,
    player: ExactActorRef,
    session: GameSessionId,
    rat: EntityRef,
    attack: ChannelAttackStates,
}

fn owner() -> Owner {
    owner_at(OPEN_PLAYER, OPEN_RAT)
}

fn owner_at(player_at: MovementLocalPosition, rat_at: MovementLocalPosition) -> Owner {
    owner_with_capacity(player_at, rat_at, 2)
}

fn owner_with_capacity(
    player_at: MovementLocalPosition,
    rat_at: MovementLocalPosition,
    capacity: usize,
) -> Owner {
    let room = source_world();
    let pin = ChannelContentPin::from_activation(
        room.movement_cells().scope().world_id,
        1,
        room.compiled().server_digest(),
        room.compiled().client_digest(),
        room.frame_binding().digest(),
        room.map_revision_digest(),
        (player_at.x, player_at.y, player_at.floor),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        room.movement_cells().scope().world_id,
        ChannelId::decode(&uuid(2)).unwrap(),
        NodeId::decode(&uuid(3)).unwrap(),
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        capacity,
        pin.clone(),
    )
    .unwrap();
    runtime
        .install_companion_policies(rat_policy(pin.server_artifact_digest()))
        .unwrap();
    let session = GameSessionId::decode(&uuid(4)).unwrap();
    let reservation = runtime.reserve_fresh_session(session).unwrap();
    let player = runtime.commit_fresh_session(reservation).unwrap();
    runtime.initialize_first_entry_position(player).unwrap();
    assert_eq!(
        runtime.read_actor_position(player).unwrap().position(),
        player_at
    );
    runtime
        .realize_native_qualification_spawn(pin, "fixture:rat", rat_at)
        .expect("the rat spawns through the qualification path");
    let creature = runtime
        .visible_entities()
        .creatures
        .first()
        .copied()
        .expect("the rat is visible");
    let rat = EntityRef {
        identity: creature.actor.placement_identity(),
        generation: creature.generation,
    };
    Owner {
        room,
        runtime,
        player,
        session,
        rat,
        attack: ChannelAttackStates::default(),
    }
}

impl Owner {
    fn target(
        &mut self,
        now: u64,
        target: Option<EntityRef>,
        command: u64,
    ) -> AttackIntentDisposition {
        self.attack.set_target(
            &self.runtime,
            Some(&self.room),
            self.player,
            self.session,
            at(now),
            target,
            command,
        )
    }

    fn held(&self) -> Option<EntityRef> {
        self.attack
            .combat_state(self.player, self.session, at(T0))
            .target
    }

    fn entry(&self) -> &ActorAttack {
        &self.attack.entries[self.attack.index(self.player, self.session).unwrap()]
    }
}

#[test]
fn a_shot_claim_admits_one_shot_per_actor_and_ends_with_its_attempt() {
    let mut owner = owner();
    let (player, rat) = (owner.player, {
        let visible = owner.runtime.visible_entities();
        visible.creatures.first().expect("the rat is visible").actor
    });
    assert!(!owner.attack.shot_in_flight(player));
    let claim = owner.attack.claim_shot(player).expect("the first shot");
    // The lane resolves a parked attempt through a clone of it.
    let parked = Arc::clone(&claim);
    assert!(owner.attack.claim_shot(player).is_none());
    assert!(
        owner.attack.claim_shot(rat).is_some(),
        "another actor is free"
    );
    drop(claim);
    assert!(owner.attack.shot_in_flight(player));
    assert!(owner.attack.claim_shot(player).is_none());
    drop(parked);
    assert!(!owner.attack.shot_in_flight(player));
    assert!(owner.attack.claim_shot(player).is_some());
}

#[test]
fn quiver_selection_expires_on_level_change_before_the_next_swing() {
    use crate::durability::character_equipment::EquipmentSnapshot;
    use crate::durability::item_mint::TypedDefinitionRef;

    let mut owner = owner();
    assert_eq!(
        owner.target(T0, Some(owner.rat), 1),
        AttackIntentDisposition::Ok
    );
    let world = owner.room.movement_cells().scope().world_id;
    let (controller, _) =
        crate::content::native_gameplay::test_support::activated_with_loot_tables(world, None);
    let content = controller.active().unwrap().native_gameplay().unwrap();
    let item = |slot, id| EquippedItem {
        wear: None,
        tier: 0,
        slot,
        item_instance_id: [slot; 16],
        definition: TypedDefinitionRef {
            family: "Item".into(),
            production_key: format!("oteryn:item.tibia.i{id}"),
            revision_ref: "definition-r1".into(),
        },
        quantity: 1,
        state_revision: 1,
    };
    let digest = content.source_digest();
    let equipment = EquipmentSnapshot {
        character: uuid(5),
        content_digest: digest,
        character_revision: 1,
        revision: 1,
        combat_mode: None,
        items: vec![item(5, 3350)],
    };
    let quiver = [item(10, 35901), item(6, 3447)];
    let ranged = ranged::loadout(content, &equipment, &quiver, 149)
        .unwrap()
        .unwrap();
    assert_eq!(ranged.projectile.as_ref(), Some(&quiver[1]));
    let copies = crate::gameplay_transport::owner_copy::OwnerCopies::default();
    let gear = copies.gear(owner.session).unwrap();
    let entry = owner
        .attack
        .entry(&owner.runtime, owner.player, owner.session)
        .unwrap();
    entry.weapon = Some(WeaponFacts {
        weapon: swing_weapon(content, &equipment.items).unwrap(),
        item_key: None,
        ranged: Some(ranged),
        content_digest: digest,
    });
    entry.weapon_source = Some(WeaponSource {
        gear,
        inputs: None,
        read_at: at(T0),
    });
    let mut due = |level| {
        owner.attack.weapon_read_due(
            owner.player,
            owner.session,
            &digest,
            Some(level),
            at(T0),
            &copies,
        )
    };
    assert!(due(149).is_none());
    assert!(due(150).is_some());
    let upgraded = ranged::loadout(content, &equipment, &quiver, 150)
        .unwrap()
        .unwrap();
    assert_eq!(upgraded.projectile.as_ref(), Some(&quiver[0]));
}

#[test]
fn diamond_arrow_takes_a_scripted_swing_below_and_at_level_150() {
    use super::super::actor_spell::{ChannelSpellStates, tests::FACTS};
    use crate::durability::character_equipment::EquipmentSnapshot;
    use crate::durability::item_mint::TypedDefinitionRef;

    let mut owner = owner();
    assert_eq!(
        owner.target(T0, Some(owner.rat), 1),
        AttackIntentDisposition::Ok
    );
    let world = owner.room.movement_cells().scope().world_id;
    let (controller, _) =
        crate::content::native_gameplay::test_support::activated_with_loot_tables(world, None);
    let content = controller.active().unwrap().native_gameplay().unwrap();
    let item = |slot, id| EquippedItem {
        wear: None,
        tier: 0,
        slot,
        item_instance_id: [slot; 16],
        definition: TypedDefinitionRef {
            family: "Item".into(),
            production_key: format!("oteryn:item.tibia.i{id}"),
            revision_ref: "definition-r1".into(),
        },
        quantity: 1,
        state_revision: 1,
    };
    let digest = content.source_digest();
    let equipment = EquipmentSnapshot {
        character: uuid(5),
        content_digest: digest,
        character_revision: 1,
        revision: 1,
        combat_mode: None,
        items: vec![item(5, 3350), item(10, 35901)],
    };
    let loadout = ranged::loadout(content, &equipment, &[], FACTS.level)
        .flatten()
        .unwrap();
    let entry = owner
        .attack
        .entry(&owner.runtime, owner.player, owner.session)
        .unwrap();
    entry.weapon = Some(WeaponFacts {
        weapon: swing_weapon(content, &equipment.items).unwrap(),
        item_key: Some(loadout.weapon.definition.production_key.clone()),
        ranged: Some(loadout),
        content_digest: digest,
    });
    let constants = AttackConstants::checked_in().unwrap();
    for (level, intervals_elapsed) in [(149, 0), (150, 1)] {
        let now = at(T0 + u64::from(intervals_elapsed) * constants.attack_interval_micros());
        let mut states = ChannelSpellStates::default();
        states
            .initialize(
                &owner.runtime,
                owner.player,
                owner.session,
                crate::spell::cast::CharacterCastFacts {
                    vocation: crate::spell::Vocation::Paladin,
                    level,
                    ..FACTS
                },
                (0, 0),
                now,
            )
            .unwrap();
        let selected = drain::select_swing(
            entry,
            &owner.runtime,
            &states,
            &owner.room,
            digest,
            now,
            constants,
        );
        assert_eq!(
            selected
                .and_then(|swing| swing.weapon.ranged)
                .and_then(|loadout| loadout.scripted_arrow()),
            Some(ranged::ScriptedArrow::Diamond),
            "Diamond Arrow scripted swing at level {level}"
        );
        assert_eq!(entry.next_ordinal, intervals_elapsed + 1);
        assert_eq!(entry.target_ref, Some(owner.rat));
    }
}

#[test]
fn a_visible_rat_is_held_and_a_new_target_starts_its_own_lineage_at_ordinal_zero() {
    let mut owner = owner();
    let rat = owner.rat;
    assert_eq!(owner.target(T0, Some(rat), 7), AttackIntentDisposition::Ok);
    assert_eq!(owner.held(), Some(rat));
    let entry = owner.entry();
    assert_eq!(entry.next_ordinal, 0);
    // Holding a target is not a fight: the deadline starts with the first swing or hit.
    assert!(
        !owner
            .attack
            .combat_state(owner.player, owner.session, at(T0))
            .in_fight
    );
    assert_eq!(
        owner
            .attack
            .in_fight_until(owner.player, owner.session, at(T0)),
        None
    );
    owner.attack.entries[0].next_ordinal = 3;
    assert_eq!(owner.target(T0, Some(rat), 8), AttackIntentDisposition::Ok);
    assert_eq!(
        owner.entry().next_ordinal,
        0,
        "a new lineage restarts the ordinal"
    );
    // `None` stops attacking.
    assert_eq!(owner.target(T0, None, 9), AttackIntentDisposition::Ok);
    assert_eq!(owner.held(), None);
}

#[test]
fn an_npc_in_view_is_refused_as_not_a_creature_and_keeps_the_held_target() {
    use crate::foundation::{MovementFacing, NpcPlacement, NpcPlacementTable, NpcPlacements};
    let mut owner = owner_with_capacity(OPEN_PLAYER, OPEN_RAT, 4);
    let rat = owner.rat;
    assert_eq!(owner.target(T0, Some(rat), 1), AttackIntentDisposition::Ok);
    let placement = |x: i32| NpcPlacement {
        floor: i8::try_from(OPEN_PLAYER.floor).unwrap(),
        y: u16::try_from(OPEN_PLAYER.y).unwrap(),
        x: u16::try_from(x).unwrap(),
        direction: MovementFacing::South,
    };
    let table = NpcPlacementTable {
        npcs: vec![NpcPlacements {
            key: "oteryn:npc.alice".into(),
            placements: vec![placement(OPEN_PLAYER.x + 1), placement(OPEN_PLAYER.x + 40)],
        }],
    };
    owner.runtime.place_npcs(&table, |_| true, true).unwrap();
    let npc_at = |owner: &Owner, x: i32| {
        let npcs = owner.runtime.visible_entities().npcs;
        let npc = npcs.iter().find(|npc| {
            let at = owner
                .runtime
                .read_movement_actor_position(npc.actor)
                .unwrap();
            at.position().x == x
        });
        let npc = npc.unwrap();
        EntityRef {
            identity: npc.actor.placement_identity(),
            generation: npc.generation,
        }
    };
    let near = npc_at(&owner, OPEN_PLAYER.x + 1);
    assert_eq!(
        owner.target(T0, Some(near), 2),
        AttackIntentDisposition::TargetNotACreature
    );
    let far = npc_at(&owner, OPEN_PLAYER.x + 40);
    assert_eq!(
        owner.target(T0, Some(far), 3),
        AttackIntentDisposition::TargetNotVisible,
        "an NPC out of view answers like an unknown entity"
    );
    assert_eq!(owner.held(), Some(rat));
}

#[test]
fn a_player_an_unknown_or_stale_entity_and_a_missing_room_are_refused_and_keep_the_held_target() {
    let mut owner = owner();
    let rat = owner.rat;
    assert_eq!(owner.target(T0, Some(rat), 1), AttackIntentDisposition::Ok);
    let player = owner
        .runtime
        .visible_entities()
        .players
        .first()
        .copied()
        .unwrap();
    let player_ref = EntityRef {
        identity: player.actor.placement_identity(),
        generation: player.generation,
    };
    // PvP is out of scope: a player target is refused, the attacker itself included.
    assert_eq!(
        owner.target(T0, Some(player_ref), 2),
        AttackIntentDisposition::TargetNotACreature
    );
    let stale = EntityRef {
        generation: rat.generation + 1,
        ..rat
    };
    assert_eq!(
        owner.target(T0, Some(stale), 3),
        AttackIntentDisposition::TargetNotVisible
    );
    let unknown = EntityRef {
        identity: [0xAB; 16],
        generation: 1,
    };
    assert_eq!(
        owner.target(T0, Some(unknown), 4),
        AttackIntentDisposition::TargetNotVisible
    );
    assert_eq!(
        owner.attack.set_target(
            &owner.runtime,
            None,
            owner.player,
            owner.session,
            at(T0),
            Some(rat),
            5,
        ),
        AttackIntentDisposition::Rejected
    );
    assert_eq!(
        owner.target(T0, Some(rat), 0),
        AttackIntentDisposition::Rejected,
        "command 0"
    );
    assert_eq!(
        owner.held(),
        Some(rat),
        "a refusal leaves the held target unchanged"
    );
}

#[test]
fn a_session_that_does_not_control_the_actor_is_rejected_and_holds_no_entry() {
    let mut owner = owner();
    let other = GameSessionId::decode(&uuid(9)).unwrap();
    assert_eq!(
        owner.attack.set_target(
            &owner.runtime,
            Some(&owner.room),
            owner.player,
            other,
            at(T0),
            Some(owner.rat),
            1,
        ),
        AttackIntentDisposition::Rejected
    );
    assert!(
        !owner
            .attack
            .set_modes(&owner.runtime, owner.player, other, FightModes::DEFAULT)
    );
    assert!(owner.attack.entries.is_empty());
}

#[test]
fn reentry_protection_refuses_a_target_for_four_seconds() {
    let mut owner = owner();
    owner
        .runtime
        .record_control_loss(
            owner.player,
            owner.session,
            ControlLossMark {
                epoch: 1,
                grace_deadline: 1,
            },
        )
        .unwrap();
    owner
        .runtime
        .restore_control_after_committed_reentry(owner.player, owner.session, 1, T0)
        .unwrap();
    let rat = owner.rat;
    assert_eq!(
        owner.target(T0 + 3_999_999, Some(rat), 1),
        AttackIntentDisposition::ReentryProtected
    );
    assert_eq!(owner.held(), None);
    assert_eq!(
        owner.target(T0 + 4_000_000, Some(rat), 2),
        AttackIntentDisposition::Ok
    );
}

#[test]
fn a_fresh_login_is_no_creature_target_for_crystal_login_protection() {
    // S15a: Crystal 201189f8 `loginProtectionPeriod = 10 * 1000` (`config.lua.dist:61`),
    // `checkLoginDelay` (`player.cpp:6434-6436`) read by `Monster::selectTarget`
    // (`monster.cpp:1014`).
    let mut owner = owner_with_capacity(OPEN_PLAYER, OPEN_RAT, 3);
    let session = GameSessionId::decode(&uuid(9)).unwrap();
    let reservation = owner.runtime.reserve_fresh_session(session).unwrap();
    let player = owner
        .runtime
        .commit_fresh_session_at(reservation, T0)
        .unwrap();
    owner
        .runtime
        .initialize_first_entry_position(player)
        .unwrap();
    for (now, protected) in [
        (T0, true),
        (T0 + 10_000_000, true),
        (T0 + 10_000_001, false),
    ] {
        assert_eq!(
            owner
                .attack
                .creature_target_protection(&owner.runtime, player, session, at(now)),
            Some(protected),
            "{now}"
        );
    }
    // The player's own target intents are not refused by the login period.
    assert_eq!(
        owner
            .runtime
            .current_player_reentry_protection(player, session, T0),
        Ok(false)
    );
    // A player can attack during login protection, then lose control while held in fight.
    // Crystal's checkLoginDelay (player.cpp:6434-6436) keeps the same login deadline even
    // without a connected client; only the genuine reentry window needs restored control.
    owner
        .attack
        .record_hit_taken(&owner.runtime, player, session, at(T0));
    owner
        .runtime
        .record_control_loss(
            player,
            session,
            ControlLossMark {
                epoch: 1,
                grace_deadline: 1,
            },
        )
        .unwrap();
    assert_eq!(
        owner
            .attack
            .creature_target_protection(&owner.runtime, player, session, at(T0 + 1)),
        Some(true)
    );
    assert_eq!(
        owner.attack.creature_target_protection(
            &owner.runtime,
            player,
            session,
            at(T0 + 10_000_001)
        ),
        Some(false)
    );
}

#[test]
fn a_rat_in_a_protection_zone_and_an_attacker_in_one_are_refused() {
    let mut owner = owner_at(OPEN_PLAYER, PROTECTED);
    let rat = owner.rat;
    assert_eq!(
        owner.target(T0, Some(rat), 1),
        AttackIntentDisposition::ProtectionZone
    );
    assert_eq!(owner.held(), None);
    let mut owner = owner_at(PROTECTED, OPEN_RAT);
    let rat = owner.rat;
    assert_eq!(
        owner.target(T0, Some(rat), 1),
        AttackIntentDisposition::ProtectionZone
    );
    assert_eq!(owner.held(), None);
}

#[test]
fn p11_dead_creature_clears_held_target_and_refuses_retarget_with_dead_reason() {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let mut owner = owner();
            let rat = owner.rat;
            let creature = owner.runtime.visible_entities().creatures[0].actor;
            assert_eq!(owner.target(T0, Some(rat), 7), AttackIntentDisposition::Ok);
            assert_eq!(owner.held(), Some(rat));
            assert!(owner.runtime.kill_creature_for_test(creature));
            let lines = oteryn_error_codes::capture(|| {
                owner.attack.settle_held_target(
                    &owner.runtime,
                    &owner.room,
                    owner.player,
                    owner.session,
                    at(T0 + 1),
                );
                assert_eq!(owner.held(), None);
                assert_eq!(
                    owner.target(T0 + 2, Some(rat), 8),
                    AttackIntentDisposition::TargetNotVisible
                );
            });
            assert!(
                lines.iter().any(|line| line
                    .contains("event=attack_target_resolution action=clear command_id=7")
                    && line.contains("reason=dead")),
                "{lines:?}"
            );
            assert!(
                lines.iter().any(|line| line
                    .contains("event=attack_target_resolution action=refuse command_id=8")
                    && line.contains("reason=dead")),
                "{lines:?}"
            );
        })
        .expect("start owner test")
        .join()
        .expect("owner test");
}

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
        assert_eq!(
            refusal_reason(refusal).disposition(),
            disposition,
            "{refusal:?}"
        );
    }
}

#[test]
fn the_qualification_rat_is_attackable_outside_a_protection_zone() {
    let owner = owner();
    let rat = owner.runtime.visible_entities().creatures[0].actor;
    let facts = target_facts(
        &owner.runtime,
        &owner.room,
        owner.player,
        owner.session,
        rat,
        at(T0),
    )
    .expect("the attacker's facts are readable");
    assert!(facts.present_and_visible && facts.attackable_kind && facts.alive && facts.same_floor);
    assert_eq!(facts.distance, 1);
    assert!(!facts.attacker_in_protection_zone && !facts.target_in_protection_zone);
    assert!(!facts.attacker_reentry_protected);
}

#[test]
fn a_hit_taken_starts_the_sixty_second_deadline_and_clearing_the_target_keeps_it() {
    let mut owner = owner();
    let rat = owner.rat;
    assert_eq!(owner.target(T0, Some(rat), 1), AttackIntentDisposition::Ok);
    owner
        .attack
        .record_hit_taken(&owner.runtime, owner.player, owner.session, at(T0));
    let deadline = at(T0 + 60_000_000);
    let (player, session) = (owner.player, owner.session);
    // 59.999 s after the hit the logout is refused and a closed client is held.
    assert_eq!(
        owner
            .attack
            .in_fight_until(player, session, at(T0 + 59_999_000)),
        Some(deadline)
    );
    assert!(
        owner
            .attack
            .combat_state(player, session, at(T0 + 59_999_000))
            .in_fight
    );
    // A reconnect stops attacking but keeps the deadline.
    owner.attack.clear_target(player, session);
    assert_eq!(owner.held(), None);
    assert_eq!(
        owner
            .attack
            .in_fight_until(player, session, at(T0 + 59_999_999)),
        Some(deadline)
    );
    // At 60 s the actor is released.
    assert_eq!(owner.attack.in_fight_until(player, session, deadline), None);
    assert!(
        !owner
            .attack
            .combat_state(player, session, deadline)
            .in_fight
    );
    // A later hit runs the deadline from that hit.
    owner
        .attack
        .record_hit_taken(&owner.runtime, player, session, at(T0 + 70_000_000));
    assert_eq!(
        owner
            .attack
            .in_fight_until(player, session, at(T0 + 70_000_000)),
        Some(at(T0 + 130_000_000))
    );
}

/// SPAWN-CEILINGS-1 (Codex 4242381774): 300 players, past the old `AI01-ACTIVE-ACTORS` 256, each
/// hold an attack entry; the carrier's slots, one per controlled player, bound them.
#[test]
fn three_hundred_players_each_hold_an_attack_entry() {
    const PLAYERS: usize = 300;
    let world = WorldId::decode(&uuid(1)).unwrap();
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world,
        ChannelId::decode(&uuid(2)).unwrap(),
        NodeId::decode(&uuid(3)).unwrap(),
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        PLAYERS,
        ChannelContentPin::test(world),
    )
    .unwrap();
    let mut attack = ChannelAttackStates::default();
    for index in 0..PLAYERS {
        let mut bytes = uuid(0);
        [bytes[14], bytes[15]] = u16::try_from(index + 1).unwrap().to_be_bytes();
        let session = GameSessionId::decode(&bytes).unwrap();
        let reservation = runtime.reserve_fresh_session(session).unwrap();
        let player = runtime.commit_fresh_session(reservation).unwrap();
        assert!(attack.set_modes(&runtime, player, session, FightModes::DEFAULT));
    }
    assert_eq!(attack.entries.len(), PLAYERS);
    assert_eq!(runtime.actor_slot_capacity(), PLAYERS);
}

#[test]
fn fight_modes_are_runtime_state_with_the_admission_defaults() {
    let mut owner = owner();
    let (player, session) = (owner.player, owner.session);
    assert_eq!(
        owner.attack.combat_state(player, session, at(T0)),
        ActorCombatState {
            target: None,
            modes: FightModes::DEFAULT,
            in_fight: false,
        }
    );
    let modes = FightModes {
        fight_mode: WireFightMode::Offensive,
        chase: ChaseMode::Stand,
        secure: false,
    };
    assert!(
        owner
            .attack
            .set_modes(&owner.runtime, player, session, modes)
    );
    assert_eq!(
        owner.attack.combat_state(player, session, at(T0)).modes,
        modes
    );
}

#[test]
fn global_parity_creature_resistance_precedes_armor_and_mitigation() {
    use oteryn_gameplay_content::content::creature_policy::{
        CreatureExactRatio, CreatureResistance,
    };
    let policies = rat_policy([1; 32]);
    let mut policy = (*policies.policies()[0]).clone();
    policy.resistances.push(CreatureResistance {
        damage_type: "physical".into(),
        percent: CreatureExactRatio {
            numerator: 50,
            denominator: 1,
        },
    });
    policy.mitigation = Some(CreatureExactRatio {
        numerator: 10,
        denominator: 1,
    });
    let constants = AttackConstants::checked_in().unwrap();
    let root = GameplayDecisionRoot::from_bytes([3; 32]);
    let reduce = |damage, blocked: bool, armor| {
        oteryn_gameplay_combat_rules::resolution::swing_mitigated_with_block(
            &root,
            constants,
            [1; 16],
            ([2; 16], 1),
            0,
            damage,
            blocked.then_some((0, 0)),
            armor,
        )
    };
    // 200 -> 100 after resistance -> 99 after armor -> 89 after mitigation.
    assert_eq!(
        drain::creature_melee_damage(&policy, 200, false, 2, reduce),
        Some((
            oteryn_gameplay_progression::hit_training::HitBlock::Unblocked,
            89
        )),
    );
}

#[test]
fn a_companion_spell_meets_armour_only_where_it_says_so() {
    use crate::player_lethal::PlayerHitKind;
    use oteryn_gameplay_content::content::creature_policy::{
        CreatureExactRatio, CreatureResistance,
    };
    use oteryn_gameplay_progression::hit_training::HitBlock;
    let percent = |numerator| CreatureExactRatio {
        numerator,
        denominator: 1,
    };
    let policies = rat_policy([1; 32]);
    let mut policy = (*policies.policies()[0]).clone();
    policy.armor = Some(2);
    policy.mitigation = Some(percent(10));
    policy.resistances = vec![
        CreatureResistance {
            damage_type: "physical".into(),
            percent: percent(50),
        },
        CreatureResistance {
            damage_type: "fire".into(),
            percent: percent(-20),
        },
    ];
    policy.damage_immunities = vec!["death".into()];
    let armoured = |damage: i64, _: bool, armor: u32| {
        Some((damage - i64::from(armor / 2), HitBlock::Unblocked))
    };
    let land = |kind, armor| creature_blow::unblocked_damage(&policy, 200, kind, armor, armoured);
    // 200 -> 100 after resistance -> 99 after armour -> 89 after mitigation.
    assert_eq!(
        land(PlayerHitKind::Physical, true),
        Some((HitBlock::Unblocked, 89))
    );
    // Without the armour flag 200 -> 180 after mitigation -> 90 after resistance.
    assert_eq!(
        land(PlayerHitKind::Physical, false),
        Some((HitBlock::Unblocked, 90))
    );
    // Fire never meets armour: 180, and a fifth more by weakness.
    assert_eq!(
        land(PlayerHitKind::Fire, true),
        Some((HitBlock::Unblocked, 216))
    );
    assert_eq!(
        land(PlayerHitKind::Death, false),
        Some((HitBlock::Immunity, 0))
    );
}

#[test]
fn global_parity_legacy_fight_mode_messages_leave_swing_damage_unchanged() {
    use crate::spell::Vocation;
    use crate::spell::cast::{CharacterCastFacts, SwingSkills};
    use oteryn_gameplay_combat_rules::resolution::MeleeSkill;
    use oteryn_gameplay_combat_rules::resolution::equipped_offence::EquippedOffence;
    use oteryn_protocol_oteryn::attack::{decode_fight_modes_intent, encode_fight_modes_intent};

    let mut owner = owner();
    let (player, session) = (owner.player, owner.session);
    let constants = AttackConstants::checked_in().unwrap();
    let at = at(T0);
    let selected = drain::SelectedSwing {
        target: player,
        character_facts: CharacterCastFacts {
            vocation: Vocation::Knight,
            level: 100,
            magic_level: 0,
            max_health: 1_000,
            max_mana: 500,
            max_soul: 100,
        },
        skills: SwingSkills {
            attack: 100,
            shielding: 0,
        },
        weapon: WeaponFacts {
            weapon: SwingWeapon::Melee {
                attack: 50,
                skill: MeleeSkill::Sword,
                elemental: None,
            },
            item_key: None,
            ranged: None,
            content_digest: [0; 32],
        },
        swing: oteryn_gameplay_combat_rules::attack::target::Swing {
            target: player,
            lineage: CommandRef::new(session, CommandId::new(1).unwrap()),
            at,
            sequence: 0,
        },
        ordinal: 0,
    };
    let draw = |states: &mut ChannelAttackStates| {
        drain::draw_swing_damage(
            states.entry(&owner.runtime, player, session).unwrap(),
            &owner.runtime,
            &selected,
            constants,
            drain::SwingDamageContext {
                root: &GameplayDecisionRoot::from_bytes([3; 32]),
                offence: &EquippedOffence::default(),
                pure_elemental_with_attack_points: false,
                area: false,
            },
        )
        .unwrap()
    };
    let baseline = draw(&mut owner.attack);
    for fight_mode in [
        WireFightMode::Offensive,
        WireFightMode::Balanced,
        WireFightMode::Defensive,
    ] {
        let payload = encode_fight_modes_intent(&FightModes {
            fight_mode,
            ..FightModes::DEFAULT
        });
        let modes = decode_fight_modes_intent(&payload).unwrap();
        assert_eq!(modes.fight_mode, fight_mode);
        assert!(
            owner
                .attack
                .set_modes(&owner.runtime, player, session, modes)
        );
        assert_eq!(draw(&mut owner.attack), baseline, "{fight_mode:?}");
    }
}

#[test]
fn each_intent_window_admits_twenty_five_per_second_and_survives_a_reconnect() {
    let start = Instant::now();
    let mut continuity = CombatContinuity::FRESH;
    for _ in 0..25 {
        assert!(continuity.target_intents.admit(start));
    }
    assert!(
        !continuity.target_intents.admit(start),
        "the 26th intent in one second"
    );
    // The two limits are independent.
    assert!(continuity.mode_intents.admit(start));
    // A reconnect resumes the same continuity: the window is not reset.
    let mut resumed = continuity;
    assert!(
        !resumed
            .target_intents
            .admit(start + Duration::from_millis(999))
    );
    assert!(resumed.target_intents.admit(start + ATTACK_INTENT_WINDOW));
    assert!(
        !CombatContinuity::FRESH
            .target_intents
            .0
            .iter()
            .any(Option::is_some)
    );
}

#[test]
fn expert_modes_are_read_again_only_for_a_change_or_after_their_recheck_time() {
    use oteryn_protocol_oteryn::pvp_expert::{ExpertFightModes, ExpertMode};
    let start = Instant::now();
    let modes = |expert| ExpertFightModes {
        modes: FightModes::DEFAULT,
        expert,
    };
    let (dove, red) = (modes(ExpertMode::Dove), modes(ExpertMode::RedFist));
    let mut continuity = CombatContinuity::FRESH;
    assert!(continuity.expert_read_due(Some(dove), start), "never read");
    for (sent, recheck) in [(red, BLACK_SKULL_RECHECK), (dove, WORLD_TYPE_RECHECK)] {
        continuity.expert_sent = Some(sent);
        continuity.expert_read(sent, start);
        let before = start + recheck - Duration::from_millis(1);
        assert!(!continuity.expert_read_due(Some(sent), before));
        assert!(continuity.expert_read_due(Some(sent), start + recheck));
        // A changed tuple stays due on every tick until a read of it was sent.
        let changed = if sent == red { dove } else { red };
        assert!(continuity.expert_read_due(Some(changed), start));
        assert!(continuity.expert_read_due(Some(changed), before));
        assert!(
            continuity.expert_read_due(None, start),
            "no tuple held here"
        );
    }
}

#[test]
fn domain_ten_sends_a_delta_only_for_a_changed_state_and_never_reuses_a_revision() {
    let mut continuity = CombatContinuity::FRESH;
    let idle = ActorCombatState {
        target: None,
        modes: FightModes::DEFAULT,
        in_fight: false,
    };
    let (revision, payload) = continuity.snapshot(&idle).expect("snapshot");
    assert_eq!(revision, 1);
    assert_eq!(payload, encode_actor_combat_state(&idle).unwrap());
    // Building a snapshot records nothing until it is sent.
    assert_eq!(continuity.revision, 0);
    continuity.snapshot_sent(revision, idle);
    assert_eq!(continuity.delta(1, 10, idle), Some(None));
    let fighting = ActorCombatState {
        in_fight: true,
        ..idle
    };
    let (sequence, frame) = continuity
        .delta(1, 10, fighting)
        .expect("no fault")
        .expect("a changed state");
    assert_eq!(sequence, 11);
    assert!(!frame.is_empty());
    assert_eq!((continuity.revision, continuity.sent), (2, Some(fighting)));
    assert_eq!(continuity.delta(1, 11, fighting), Some(None));
    // A later snapshot is above every revision this session has seen.
    assert_eq!(
        continuity.snapshot(&fighting).map(|(revision, _)| revision),
        Some(3)
    );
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

/// Codex P1 on #1798: a closed client held by its in-fight deadline stays a creature target,
/// so a monster hit during the hold extends the deadline instead of letting the actor leave.
#[test]
fn a_disconnect_mid_fight_stays_a_creature_target_and_a_monster_hit_extends_the_hold() {
    use crate::ability::RevisionSet;
    use crate::ability::creature_bite::{CreatureBiteVitals, CreatureHit, creature_damage};
    use crate::ai_monster_melee::{Dispatch, MeleeDefinition, MonsterMeleeOwner};
    use crate::ai_think::{
        AttackReadiness, CreatureThinkInput, PerceivedPlayer, PerceivedPlayerId,
    };
    use oteryn_simulation_determinism::{DecisionOccurrenceId, GameplayDecisionRoot};

    struct Vitals(u32);
    impl CreatureBiteVitals for Vitals {
        fn apply_creature_damage(
            &mut self,
            _: &mut ChannelRuntimeV1,
            _: ExactActorRef,
            _: GameSessionId,
            magnitude: u32,
            _: crate::foundation::owner_timer::SemanticTimeMicros,
        ) -> Option<CreatureHit> {
            let damage = creature_damage(self.0, magnitude);
            self.0 = damage.health_after;
            Some(CreatureHit {
                damage,
                vitals_revision: 1,
                death: None,
            })
        }
        fn target_armor(&self, _: &ChannelRuntimeV1, _: ExactActorRef, _: GameSessionId) -> u32 {
            0
        }
    }

    let mut owner = owner();
    let (player, session) = (owner.player, owner.session);
    let rat = owner
        .runtime
        .visible_entities()
        .creatures
        .first()
        .unwrap()
        .actor;
    // Not in fight: a lost client is no creature target.
    owner
        .runtime
        .record_control_loss(
            player,
            session,
            ControlLossMark {
                epoch: 1,
                grace_deadline: 1,
            },
        )
        .unwrap();
    assert_eq!(
        owner
            .attack
            .creature_target_protection(&owner.runtime, player, session, at(T0)),
        None
    );
    // A hit taken before the disconnect holds the closed client for 60 s.
    owner
        .attack
        .record_hit_taken(&owner.runtime, player, session, at(T0));
    let now = at(T0 + 30_000_000);
    assert_eq!(
        owner
            .attack
            .creature_target_protection(&owner.runtime, player, session, now),
        Some(false)
    );
    // The rat bites the held actor through the monster melee owner.
    let definition = MeleeDefinition::new(
        owner.runtime.content_pin().server_artifact_digest(),
        2000,
        1_000_000,
        8,
        8,
    )
    .unwrap();
    let input = CreatureThinkInput {
        provenance: crate::ai::AiProvenance::new(crate::ai::AiProvenanceInput {
            scope_id: 1,
            scope_generation: 1,
            actor_generation: 1,
            behavior_revision: 1,
            content_revision: 1,
            navigation_revision: 1,
            ruleset_revision: 1,
            determinism_profile_revision: 1,
        }),
        decision_root: GameplayDecisionRoot::from_bytes([3; 32]),
        occurrence: DecisionOccurrenceId::from_bytes([3; 16]),
        path_work_id: 1,
        position: OPEN_RAT,
        home: OPEN_RAT,
        attack: AttackReadiness {
            off_cooldown: false,
            chance_percent: 0,
        },
    };
    let perceived = [PerceivedPlayer {
        id: PerceivedPlayerId::new(1),
        position: OPEN_PLAYER,
        legal_attack_target: true,
    }];
    let revisions = RevisionSet::new(
        "ruleset:ai-v1",
        "content:1",
        "world:ai-v1",
        "formula:source-melee-baseline",
        "simulation:v1",
    )
    .unwrap();
    let target_protection =
        owner
            .attack
            .creature_target_protection(&owner.runtime, player, session, now);
    let runtime = &mut owner.runtime;
    let dispatch = MonsterMeleeOwner::default()
        .think(
            runtime,
            &mut Vitals(150),
            rat,
            1,
            definition,
            input,
            &perceived,
            |_| {
                if target_protection? {
                    return None;
                }
                Some((
                    player,
                    session,
                    crate::ability::creature_bite::ReentryProtection {
                        protected_until: None,
                    },
                ))
            },
            revisions,
            crate::foundation::owner_timer::SemanticTimeMicros::from_micros(now.get()),
        )
        .unwrap();
    assert!(matches!(dispatch, Dispatch::Bite(Ok(_))), "{dispatch:?}");
    owner
        .attack
        .record_hit_taken(&owner.runtime, player, session, now);
    assert_eq!(
        owner.attack.in_fight_until(player, session, now),
        Some(at(T0 + 90_000_000))
    );
}

/// Codex P1s on #1798 (round 2): a closed client held by its in-fight deadline is in the melee
/// census the monster pass reads, even as the Channel's only player, and the hold drives that
/// pass at least once per think interval until the deadline, which a hit during the hold extends.
#[test]
fn a_held_only_player_is_in_the_melee_census_and_the_hold_steps_at_the_think_interval() {
    use crate::gameplay_transport::actor_spell::ChannelSpellStates;
    use crate::gameplay_transport::hold_step;
    use crate::gameplay_transport::monster_ai_cycle::melee_targets;
    use crate::spell::Vocation;
    use crate::spell::cast::CharacterCastFacts;

    let mut owner = owner();
    let (player, session) = (owner.player, owner.session);
    let mut states = ChannelSpellStates::default();
    states
        .initialize(
            &owner.runtime,
            player,
            session,
            CharacterCastFacts {
                vocation: Vocation::Monk,
                level: 8,
                magic_level: 0,
                max_health: 150,
                max_mana: 50,
                max_soul: 100,
            },
            (0, 0),
            at(0),
        )
        .expect("the present player");
    owner
        .runtime
        .record_control_loss(
            player,
            session,
            ControlLossMark {
                epoch: 1,
                grace_deadline: 1,
            },
        )
        .unwrap();
    // `lose_control` detaches the lost client's spell state.
    states.detach(&owner.runtime, player, session);
    // The lost client leaves the general census; the melee census keeps it.
    let players = |census: &[(ExactActorRef, _, Option<GameSessionId>)]| {
        census
            .iter()
            .filter_map(|(actor, _, session)| session.map(|session| (*actor, session)))
            .collect::<Vec<_>>()
    };
    assert!(players(&owner.runtime.positioned_actor_census().unwrap()).is_empty());
    let census = owner.runtime.positioned_melee_census().unwrap();
    assert_eq!(players(&census), [(player, session)]);
    let targets = |owner: &Owner, states: &ChannelSpellStates, now: u64| {
        let census = owner.runtime.positioned_melee_census().unwrap();
        melee_targets(
            &owner.room,
            &owner.runtime,
            states,
            &owner.attack,
            &census,
            now,
        )
        .into_iter()
        .map(|(actor, position, session, _, protected)| (actor, position, session, protected))
        .collect::<Vec<_>>()
    };
    // Not in fight: no target, and nothing holds the actor.
    assert!(targets(&owner, &states, T0).is_empty());
    owner
        .attack
        .record_hit_taken(&owner.runtime, player, session, at(T0));
    // Drive the hold as `hold_while_in_fight` does, one step at a time; a bite lands at 5 s.
    let mut now = T0;
    let mut steps = 0;
    while let Some(until) = owner.attack.in_fight_until(player, session, at(now)) {
        let step = hold_step(until.get() - now);
        assert!(step <= std::time::Duration::from_secs(1));
        now += u64::try_from(step.as_micros()).unwrap();
        steps += 1;
        if owner
            .attack
            .in_fight_until(player, session, at(now))
            .is_none()
        {
            break;
        }
        assert_eq!(
            targets(&owner, &states, now),
            [(player, OPEN_PLAYER, session, false)],
            "the held actor is a melee target at every step"
        );
        if now == T0 + 5_000_000 {
            owner
                .attack
                .record_hit_taken(&owner.runtime, player, session, at(now));
        }
    }
    assert_eq!((now, steps), (T0 + 65_000_000, 65));
    assert!(targets(&owner, &states, now).is_empty());
}

/// The spell state of `owner`'s player after `lose_control`: initialized, control lost and
/// detached.
fn held_player_states(
    owner: &mut Owner,
) -> crate::gameplay_transport::actor_spell::ChannelSpellStates {
    use crate::spell::Vocation;
    use crate::spell::cast::CharacterCastFacts;

    let (player, session) = (owner.player, owner.session);
    let mut states = crate::gameplay_transport::actor_spell::ChannelSpellStates::default();
    states
        .initialize(
            &owner.runtime,
            player,
            session,
            CharacterCastFacts {
                vocation: Vocation::Monk,
                level: 8,
                magic_level: 0,
                max_health: 150,
                max_mana: 50,
                max_soul: 100,
            },
            (0, 0),
            at(0),
        )
        .expect("the present player");
    owner
        .runtime
        .record_control_loss(
            player,
            session,
            ControlLossMark {
                epoch: 1,
                grace_deadline: 1,
            },
        )
        .unwrap();
    states.detach(&owner.runtime, player, session);
    states
}

/// #1798 Codex 4180012450: a client lost at the moment it is hit, as the Channel's last
/// connection, is held through the grace wait in hold steps, each a melee pass that can target
/// it, and a hit during the grace extends the hold beyond it.
#[test]
fn a_last_connection_lost_when_hit_is_a_melee_target_through_the_grace_wait() {
    use crate::gameplay_transport::held_step;
    use crate::gameplay_transport::monster_ai_cycle::melee_targets;
    use std::time::Duration;

    let mut owner = owner();
    let (player, session) = (owner.player, owner.session);
    owner
        .attack
        .record_hit_taken(&owner.runtime, player, session, at(T0));
    let states = held_player_states(&mut owner);
    let census = owner.runtime.positioned_melee_census().unwrap();
    assert_eq!(
        census
            .iter()
            .filter(|(_, _, session)| session.is_some())
            .count(),
        1,
        "the held actor is the Channel's only player"
    );
    let targets = |owner: &Owner, now: u64| {
        melee_targets(
            &owner.room,
            &owner.runtime,
            &states,
            &owner.attack,
            &owner.runtime.positioned_melee_census().unwrap(),
            now,
        )
        .into_iter()
        .map(|(actor, _, session, _, _)| (actor, session))
        .collect::<Vec<_>>()
    };
    // Drive a 30 s grace wait as `wait_grace` does; a bite lands 10 s into it.
    let grace_end = T0 + 30_000_000;
    let mut now = T0;
    let mut passes = 0;
    while now < grace_end {
        let left = Duration::from_micros(grace_end - now);
        let step = held_step(&states, &owner.attack, player, session, at(now), left)
            .expect("held in fight through the grace wait");
        assert!(step <= Duration::from_secs(1));
        now += u64::try_from(step.as_micros()).unwrap();
        passes += 1;
        assert_eq!(targets(&owner, now), [(player, session)]);
        if now == T0 + 10_000_000 {
            owner
                .attack
                .record_hit_taken(&owner.runtime, player, session, at(now));
        }
    }
    assert_eq!((now, passes), (grace_end, 30));
    // After the grace, the hit taken during it still holds the actor until T0 + 70 s.
    assert_eq!(
        owner
            .attack
            .in_fight_until(player, session, at(now))
            .map(|until| until.get()),
        Some(T0 + 70_000_000)
    );
}

/// #1798 Codex 4180012453: a held actor bitten to 0 HP has its death recorded, which the release
/// reads to settle it before the actor leaves; the dead actor is no longer held.
#[test]
fn a_held_actor_bitten_to_death_ends_the_hold_with_its_death_recorded_for_release() {
    use crate::ability::creature_bite::CreatureBiteVitals;
    use crate::gameplay_transport::held_step;
    use std::time::Duration;

    let mut owner = owner();
    let (player, session) = (owner.player, owner.session);
    owner
        .attack
        .record_hit_taken(&owner.runtime, player, session, at(T0));
    let mut states = held_player_states(&mut owner);
    assert!(
        held_step(
            &states,
            &owner.attack,
            player,
            session,
            at(T0),
            Duration::MAX
        )
        .is_some()
    );
    assert!(
        states
            .player_death(&owner.runtime, player, session)
            .is_none()
    );
    let hit = states
        .apply_creature_damage(
            &mut owner.runtime,
            player,
            session,
            1_000,
            crate::foundation::owner_timer::SemanticTimeMicros::from_micros(T0 + 1_000_000),
        )
        .expect("a bite lands on the held actor");
    assert_eq!(hit.damage.health_after, 0);
    let death = states
        .player_death(&owner.runtime, player, session)
        .expect("the release reads the held actor's death");
    assert_eq!(Some(*death.occurrence.as_bytes()), hit.death);
    assert_eq!(
        held_step(
            &states,
            &owner.attack,
            player,
            session,
            at(T0 + 1_000_000),
            Duration::MAX
        ),
        None,
        "a dead actor is not held"
    );
}

/// BUNDLE-COMBAT-ENABLE-1: a bundle World's Channel, pinned as `node/serve.rs` pins it, with
/// the combat room it serves (the entry room's bundle view), a player at `player_x` and a rat
/// at `rat_x` on the synthetic bundle row (`map::spell_tiles::tests::world`, x 2 is a
/// protection zone).
struct BundleOwner {
    entry: QualifiedNativeEntryRoom,
    owner: Owner,
}

fn bundle_owner(player_x: i32, rat_x: i32) -> BundleOwner {
    use crate::map::spell_tiles::tests::{id, world as bundle_world};
    let world = bundle_world();
    let world_id = WorldId::decode(&id(1)).unwrap();
    let entry = crate::content::qualify_native_entry_room(world_id).unwrap();
    let cells = world.movement_cells(entry.movement_cells()).unwrap();
    let start = world.start();
    let room = entry
        .bundle_view(
            cells,
            world.frame_binding_digest(world_id),
            world.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: i32::from(start.x),
                y: i32::from(start.y),
                floor: -i16::from(start.floor),
            },
        )
        .expect("the bundle cells bind the view");
    let floor = -i16::from(start.floor);
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        entry.compiled().server_digest(),
        entry.compiled().client_digest(),
        world.frame_binding_digest(world_id),
        world.map_revision_digest(),
        (player_x, 0, floor),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world_id,
        ChannelId::decode(&id(2)).unwrap(),
        NodeId::decode(&uuid(3)).unwrap(),
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        2,
        pin.clone(),
    )
    .unwrap();
    runtime
        .install_companion_policies(rat_policy(pin.server_artifact_digest()))
        .unwrap();
    let session = GameSessionId::decode(&uuid(4)).unwrap();
    let reservation = runtime.reserve_fresh_session(session).unwrap();
    let player = runtime.commit_fresh_session(reservation).unwrap();
    runtime.initialize_first_entry_position(player).unwrap();
    runtime
        .realize_native_qualification_spawn(
            pin,
            "fixture:rat",
            MovementLocalPosition {
                x: rat_x,
                y: 0,
                floor,
            },
        )
        .expect("the rat spawns on the bundle row");
    let creature = runtime.visible_entities().creatures[0];
    let rat = EntityRef {
        identity: creature.actor.placement_identity(),
        generation: creature.generation,
    };
    BundleOwner {
        entry,
        owner: Owner {
            room,
            runtime,
            player,
            session,
            rat,
            attack: ChannelAttackStates::default(),
        },
    }
}

#[test]
fn a_bundle_view_carries_the_bundle_pin_identities_and_binds_only_bundle_cells() {
    let BundleOwner { entry, owner } = bundle_owner(1, 6);
    let pin = owner.runtime.content_pin();
    let view = &owner.room;
    // The room-vs-pin identity every combat consumer checks now holds for the bundle pin.
    assert_eq!(
        view.compiled().server_digest(),
        pin.server_artifact_digest()
    );
    assert_eq!(
        view.compiled().client_digest(),
        pin.client_artifact_digest()
    );
    assert_eq!(view.frame_binding().digest(), pin.frame_binding_digest());
    assert_eq!(view.map_revision_digest(), pin.map_revision_digest());
    assert_eq!(
        view.movement_cells().scope().generation_digest,
        pin.server_artifact_digest()
    );
    assert!(view.source_world().is_none() && view.spawn_source().is_none());
    // The entry room itself does not match the bundle pin: the root cause of the closed gate.
    assert_ne!(entry.frame_binding().digest(), pin.frame_binding_digest());
    assert_ne!(entry.map_revision_digest(), pin.map_revision_digest());
    // Only bundle cells bind a view; the entry room's own cells and a view's own frame do not.
    let start = entry.entry_start();
    assert!(
        entry
            .bundle_view(
                entry.movement_cells().clone(),
                pin.frame_binding_digest(),
                pin.map_revision_digest(),
                start,
            )
            .is_none()
    );
}

#[test]
fn a_bundle_rat_is_held_and_attackable_outside_a_bundle_protection_zone() {
    let BundleOwner { entry, mut owner } = bundle_owner(1, 6);
    let rat = owner.rat;
    assert_eq!(owner.target(T0, Some(rat), 1), AttackIntentDisposition::Ok);
    assert_eq!(owner.held(), Some(rat));
    let actor = owner.runtime.visible_entities().creatures[0].actor;
    let facts = target_facts(
        &owner.runtime,
        &owner.room,
        owner.player,
        owner.session,
        actor,
        at(T0),
    )
    .expect("the bundle tiles answer both positions");
    assert!(facts.present_and_visible && facts.attackable_kind && facts.alive && facts.same_floor);
    assert_eq!(facts.distance, 5);
    assert!(!facts.attacker_in_protection_zone && !facts.target_in_protection_zone);
    // The entry room's tiles do not answer for a bundle position: no facts, no swing.
    assert!(
        target_facts(
            &owner.runtime,
            &entry,
            owner.player,
            owner.session,
            actor,
            at(T0),
        )
        .is_err()
    );
}

#[test]
fn a_bundle_protection_zone_refuses_the_target_and_the_attacker() {
    let mut bundle = bundle_owner(1, 2);
    let rat = bundle.owner.rat;
    assert_eq!(
        bundle.owner.target(T0, Some(rat), 1),
        AttackIntentDisposition::ProtectionZone
    );
    assert_eq!(bundle.owner.held(), None);
    let mut bundle = bundle_owner(2, 6);
    let rat = bundle.owner.rat;
    assert_eq!(
        bundle.owner.target(T0, Some(rat), 1),
        AttackIntentDisposition::ProtectionZone
    );
    assert_eq!(bundle.owner.held(), None);
}

/// BUNDLE-MONSTER-AI-1: the monster pass reads the bundle view's tiles for a player target: a
/// player on an ordinary bundle cell is a target, a player in a bundle protection zone is
/// protected (the entry room's tiles do not answer for a bundle position).
#[test]
fn a_bundle_player_is_a_monster_target_outside_a_protection_zone_only() {
    use crate::gameplay_transport::monster_ai_cycle::melee_targets;
    for (player_x, protected) in [(1, false), (2, true)] {
        let mut bundle = bundle_owner(player_x, 6);
        let (player, session) = (bundle.owner.player, bundle.owner.session);
        bundle
            .owner
            .attack
            .record_hit_taken(&bundle.owner.runtime, player, session, at(T0));
        let states = held_player_states(&mut bundle.owner);
        let owner = &bundle.owner;
        let targets = melee_targets(
            &owner.room,
            &owner.runtime,
            &states,
            &owner.attack,
            &owner.runtime.positioned_melee_census().unwrap(),
            T0,
        );
        assert_eq!(
            targets
                .into_iter()
                .map(|(actor, _, session, _, protected)| (actor, session, protected))
                .collect::<Vec<_>>(),
            [(player, session, protected)],
            "player at x {player_x}"
        );
    }
}

/// CHASE-1: the first open Thalom cell east of the player at least three tiles away.
fn distant_open_cell() -> MovementLocalPosition {
    let room = source_world();
    let none = std::collections::BTreeSet::new();
    (OPEN_PLAYER.x + 3..OPEN_PLAYER.x + 8)
        .map(|x| MovementLocalPosition { x, ..OPEN_PLAYER })
        .find(|cell| chase_path_tile(room.movement_cells(), &none, *cell))
        .expect("an open Thalom cell east of the player")
}

impl Owner {
    fn chase_modes(&mut self, chase: ChaseMode) {
        let modes = FightModes {
            chase,
            ..FightModes::DEFAULT
        };
        assert!(
            self.attack
                .set_modes(&self.runtime, self.player, self.session, modes)
        );
    }

    fn chase(&mut self, now: u64) -> Option<crate::movement::CardinalStep> {
        let room = self.room.clone();
        let none = std::collections::BTreeSet::new();
        self.attack.chase_decision(
            &self.runtime,
            &room,
            self.player,
            self.session,
            at(now),
            |cell| chase_path_tile(room.movement_cells(), &none, cell),
        )
    }

    /// A due chase search registers in its owner window and is admitted from the next one
    /// (`RANGED0-RL-03`).
    fn searched(&mut self, now: u64) -> Option<crate::movement::CardinalStep> {
        assert_eq!(self.chase(now), None, "a due search first registers");
        self.chase(now + crate::combat_attack::CHASE_WINDOW_MICROS)
    }
}

#[test]
fn chase_steps_towards_a_distant_held_rat_and_stand_never_moves() {
    let rat_at = distant_open_cell();
    let mut owner = owner_at(OPEN_PLAYER, rat_at);
    let rat = owner.rat;
    assert_eq!(owner.target(T0, Some(rat), 1), AttackIntentDisposition::Ok);
    owner.chase_modes(ChaseMode::Stand);
    assert_eq!(owner.chase(T0), None, "STAND never moves the player");
    owner.chase_modes(ChaseMode::Chase);
    let step = owner.searched(T0).expect("a chase step");
    let (dx, _) = match step {
        crate::movement::CardinalStep::East => (1, 0),
        crate::movement::CardinalStep::West => (-1, 0),
        _ => (0, 0),
    };
    assert!(
        dx >= 0,
        "the first step never leads away from the rat: {step:?}"
    );
    // A step refused as blocked drops the route; the next search waits for the 1,000 ms
    // interval and keeps the refused cell out of the route.
    owner
        .attack
        .chase_step_refused(owner.player, owner.session, at(T0 + 50_000), true);
    assert_eq!(owner.chase(T0 + 50_001), None);
    assert!(owner.searched(T0 + 1_050_000).is_some());
    // A client step wins; chase re-paths a second later.
    owner
        .attack
        .chase_yield_to_client(owner.player, owner.session, at(T0 + 1_150_000));
    assert_eq!(owner.chase(T0 + 1_200_000), None);
    assert!(owner.searched(T0 + 2_150_000).is_some());
    // Clearing the target ends the chase.
    assert_eq!(
        owner.target(T0 + 2_300_000, None, 2),
        AttackIntentDisposition::Ok
    );
    assert_eq!(owner.chase(T0 + 5_000_000), None);
}

#[test]
fn an_ended_connection_and_a_mode_change_leave_the_chase_search_ordering() {
    // RANGED0-RL-03: a waiting search counts ahead of later ones only while its connection
    // still drives the chase; the ended connection's yield takes it out of the ordering.
    let mut owner = owner_at(OPEN_PLAYER, distant_open_cell());
    let rat = owner.rat;
    assert_eq!(owner.target(T0, Some(rat), 1), AttackIntentDisposition::Ok);
    owner.chase_modes(ChaseMode::Chase);
    assert_eq!(owner.chase(T0), None, "a due search first registers");
    assert!(
        owner
            .attack
            .chase_search_waiting(owner.player, owner.session)
    );
    // RANGED0-RL-08: reselecting the held target is no target change and keeps the chase.
    assert_eq!(owner.target(T0, Some(rat), 2), AttackIntentDisposition::Ok);
    assert!(
        owner
            .attack
            .chase_search_waiting(owner.player, owner.session)
    );
    owner
        .attack
        .chase_yield_to_client(owner.player, owner.session, at(T0 + 1));
    assert!(
        !owner
            .attack
            .chase_search_waiting(owner.player, owner.session)
    );
    // RANGED0-RL-08: any accepted mode change, chase kept, resets the chase too.
    assert_eq!(owner.chase(T0 + 1_000_001), None);
    assert!(
        owner
            .attack
            .chase_search_waiting(owner.player, owner.session)
    );
    let modes = FightModes {
        secure: !FightModes::DEFAULT.secure,
        chase: ChaseMode::Chase,
        ..FightModes::DEFAULT
    };
    assert!(
        owner
            .attack
            .set_modes(&owner.runtime, owner.player, owner.session, modes)
    );
    assert!(
        !owner
            .attack
            .chase_search_waiting(owner.player, owner.session)
    );
}

/// CHASE-1: two players chasing the rat, the lower actor id first, each one cell from the other.
fn two_chasers() -> (Owner, [(ExactActorRef, GameSessionId); 2]) {
    let mut owner = owner_with_capacity(OPEN_PLAYER, distant_open_cell(), 3);
    let none = std::collections::BTreeSet::new();
    let beside = [(0, 1), (0, -1), (-1, 0)]
        .into_iter()
        .map(|(dx, dy)| MovementLocalPosition {
            x: OPEN_PLAYER.x + dx,
            y: OPEN_PLAYER.y + dy,
            ..OPEN_PLAYER
        })
        .find(|cell| chase_path_tile(owner.room.movement_cells(), &none, *cell))
        .expect("an open cell beside the player");
    let session = GameSessionId::decode(&uuid(5)).unwrap();
    let reservation = owner.runtime.reserve_fresh_session(session).unwrap();
    let other = owner.runtime.commit_fresh_session(reservation).unwrap();
    owner
        .runtime
        .initialize_pinned_test_position(other, beside)
        .expect("the second player stands beside the first");
    let mut chasers = [(owner.player, owner.session), (other, session)];
    chasers.sort_by_key(|(actor, _)| (actor.actor_local_id(), actor.actor_local_generation()));
    let rat = owner.rat;
    let modes = FightModes {
        chase: ChaseMode::Chase,
        ..FightModes::DEFAULT
    };
    for (player, session) in chasers {
        assert_eq!(
            owner.attack.set_target(
                &owner.runtime,
                Some(&owner.room),
                player,
                session,
                at(T0),
                Some(rat),
                1,
            ),
            AttackIntentDisposition::Ok
        );
        assert!(
            owner
                .attack
                .set_modes(&owner.runtime, player, session, modes)
        );
    }
    (owner, chasers)
}

/// The chase steps two chasers take in the window after they registered, their checks reaching
/// the Channel in `order`; with `commit`, each step commits before the next check.
fn chase_steps(order: [usize; 2], commit: bool) -> [Option<crate::movement::CardinalStep>; 2] {
    let (mut owner, chasers) = two_chasers();
    let room = owner.room.clone();
    let none = std::collections::BTreeSet::new();
    let mut steps = [None; 2];
    for now in [T0, T0 + crate::combat_attack::CHASE_WINDOW_MICROS] {
        for index in order {
            let (player, session) = chasers[index];
            steps[index] = owner.attack.chase_decision(
                &owner.runtime,
                &room,
                player,
                session,
                at(now),
                |cell| chase_path_tile(room.movement_cells(), &none, cell),
            );
            let Some(step) = steps[index].filter(|_| commit) else {
                continue;
            };
            let (dx, dy) = crate::movement::path_search::delta(step);
            let mut movement = owner.runtime.borrow_movement_position();
            let before = movement.read(player).expect("the chaser's position");
            let position = before.position();
            let next = MovementLocalPosition {
                x: position.x + dx,
                y: position.y + dy,
                ..position
            };
            movement
                .commit_cardinal(before, next)
                .expect("the chase step commits");
        }
    }
    steps
}

#[test]
fn the_chase_search_drain_gives_the_same_routes_in_any_check_order() {
    // RANGED0-RL-03: the first check of a window drains every waiting search in (waiting since,
    // actor id) order, each against the occupancy the earlier ones leave; every chase then takes
    // its own stored route, whichever connection reaches the Channel first.
    let forward = chase_steps([0, 1], false);
    assert!(forward.iter().all(Option::is_some), "{forward:?}");
    assert_eq!(chase_steps([1, 0], false), forward);
    // The lower id stepping first changes the occupancy the higher id's check reads, not the
    // route the drain stored for it.
    assert_eq!(chase_steps([0, 1], true), forward);
    assert_eq!(chase_steps([1, 0], true), forward);
}

#[test]
fn the_drain_serves_sixty_four_searches_a_window_and_the_sixty_fifth_in_the_next() {
    // RANGED0-RL-03 max=64 / max+1=65: 65 chases wait from one window; the next window's drain
    // serves 64 of them in actor id order, and the 65th keeps its place for the window after.
    let rat_at = distant_open_cell();
    let mut owner = owner_with_capacity(OPEN_PLAYER, rat_at, 66);
    let none = std::collections::BTreeSet::new();
    let cells: Vec<_> = (-6..=6)
        .flat_map(|dy| (-8..=8).map(move |dx| (dx, dy)))
        .filter(|(dx, dy): &(i32, i32)| dx.abs() > 1 || dy.abs() > 1)
        .map(|(dx, dy)| MovementLocalPosition {
            x: rat_at.x + dx,
            y: rat_at.y + dy,
            ..rat_at
        })
        .filter(|cell| *cell != OPEN_PLAYER)
        .filter(|cell| chase_path_tile(owner.room.movement_cells(), &none, *cell))
        .take(64)
        .collect();
    assert_eq!(cells.len(), 64, "64 open cells around the rat");
    let mut chasers = vec![(owner.player, owner.session)];
    for (index, cell) in cells.into_iter().enumerate() {
        let session = GameSessionId::decode(&uuid(u8::try_from(10 + index).unwrap())).unwrap();
        let reservation = owner.runtime.reserve_fresh_session(session).unwrap();
        let player = owner.runtime.commit_fresh_session(reservation).unwrap();
        owner
            .runtime
            .initialize_pinned_test_position(player, cell)
            .expect("the chaser stands on its own open cell");
        chasers.push((player, session));
    }
    chasers.sort_by_key(|(actor, _)| actor_order(*actor));
    let modes = FightModes {
        chase: ChaseMode::Chase,
        ..FightModes::DEFAULT
    };
    let room = owner.room.clone();
    let rat = owner.rat;
    for &(player, session) in &chasers {
        assert_eq!(
            owner.attack.set_target(
                &owner.runtime,
                Some(&room),
                player,
                session,
                at(T0),
                Some(rat),
                1,
            ),
            AttackIntentDisposition::Ok
        );
        assert!(
            owner
                .attack
                .set_modes(&owner.runtime, player, session, modes)
        );
    }
    let window = crate::combat_attack::CHASE_WINDOW_MICROS;
    let check = |owner: &mut Owner, now: u64, (player, session): (ExactActorRef, GameSessionId)| {
        owner
            .attack
            .chase_decision(&owner.runtime, &room, player, session, at(now), |cell| {
                chase_path_tile(room.movement_cells(), &none, cell)
            });
    };
    let waiting = |owner: &Owner| -> Vec<ExactActorRef> {
        chasers
            .iter()
            .filter(|(player, _)| {
                owner.attack.entries.iter().any(|entry| {
                    entry.actor == *player && entry.chase.search_waiting_since().is_some()
                })
            })
            .map(|(player, _)| *player)
            .collect()
    };
    for &chaser in chasers.iter().rev() {
        check(&mut owner, T0, chaser);
    }
    assert_eq!(
        waiting(&owner).len(),
        65,
        "every chase waits from the first window"
    );
    // The highest id reaches the Channel first; the drain still serves the 64 lowest ids.
    check(&mut owner, T0 + window, chasers[64]);
    assert_eq!(waiting(&owner), vec![chasers[64].0]);
    check(&mut owner, T0 + 2 * window, chasers[0]);
    assert!(
        waiting(&owner).is_empty(),
        "the 65th is served in the next window"
    );
}
#[test]
fn the_actor_pacing_deadline_survives_a_replaced_connection() {
    // CHASE-1 (RANGED-0 §8): the deadline is the actor's, not its connection's, so a resumed or
    // replaced connection starts from it and never steps sooner.
    let mut attack = ChannelAttackStates::default();
    let player = owner().player;
    let first = std::sync::Arc::new(());
    let second = std::sync::Arc::new(());
    let now = tokio::time::Instant::now();
    let due = now + std::time::Duration::from_millis(400);
    // A step claims the clock; while it is in flight a replacement cannot claim it, however
    // long the step takes, and the replacement's record changes nothing.
    assert_eq!(attack.begin_step(player, &first, now), None);
    let late = now + std::time::Duration::from_secs(5);
    assert!(
        attack.begin_step(player, &second, late).is_some(),
        "a step in flight holds the clock until it ends"
    );
    attack.record_step_deadline(player, &second, late, None);
    assert!(attack.step_deadline(player, late).is_some());
    attack.record_step_deadline(player, &first, now, Some(due));
    // The new connection reads the deadline; a pacer resumed from it waits until it.
    assert_eq!(attack.begin_step(player, &second, now), Some(due));
    let resumed = crate::movement::pacing::StepPacer::resumed(attack.step_deadline(player, now));
    assert_eq!(resumed.wait_until(now), Some(due));
    assert_eq!(resumed.wait_until(due), None);
    // At the deadline the clock is free again; a step that did not move releases it.
    assert_eq!(attack.begin_step(player, &second, due), None);
    attack.record_step_deadline(player, &second, due, None);
    assert_eq!(attack.step_deadline(player, due), None);
    // A claim whose connection ended mid-step frees the clock with it.
    assert_eq!(attack.begin_step(player, &first, due), None);
    drop(first);
    assert_eq!(attack.step_deadline(player, due), None);
    assert_eq!(attack.begin_step(player, &second, due), None);
}

#[test]
fn chase_holds_next_to_the_rat_and_under_reentry_protection() {
    let mut owner = owner();
    let rat = owner.rat;
    assert_eq!(owner.target(T0, Some(rat), 1), AttackIntentDisposition::Ok);
    owner.chase_modes(ChaseMode::Chase);
    assert_eq!(owner.chase(T0), None, "already next to the rat");

    let mut owner = owner_at(OPEN_PLAYER, distant_open_cell());
    let rat = owner.rat;
    assert_eq!(owner.target(T0, Some(rat), 1), AttackIntentDisposition::Ok);
    owner.chase_modes(ChaseMode::Chase);
    owner
        .runtime
        .record_control_loss(
            owner.player,
            owner.session,
            ControlLossMark {
                epoch: 1,
                grace_deadline: 1,
            },
        )
        .unwrap();
    owner
        .runtime
        .restore_control_after_committed_reentry(owner.player, owner.session, 1, T0)
        .unwrap();
    assert_eq!(
        owner.chase(T0 + 1),
        None,
        "re-entry protection ends the chase"
    );
    assert!(owner.searched(T0 + 4_000_000).is_some());
}

#[test]
fn item_look_reads_the_runtime_creature_name_and_requires_current_generation_and_view() {
    use crate::gameplay_transport::item_look::{RuntimeLook, runtime_look_creature};
    use oteryn_protocol_oteryn::item_look::{ItemLookRefusal, ItemLookResult};
    let mut owner = owner();
    assert!(
        matches!(runtime_look_creature(&mut owner.runtime, None, owner.player, owner.rat),
        Ok(RuntimeLook::Text(ItemLookResult::Text(text))) if text == "You see fixture Rat.")
    );
    assert!(matches!(
        runtime_look_creature(
            &mut owner.runtime,
            None,
            owner.player,
            EntityRef {
                generation: owner.rat.generation + 1,
                ..owner.rat
            }
        ),
        Err(ItemLookRefusal::NotVisible)
    ));
    let mut owner = owner_at(
        OPEN_PLAYER,
        MovementLocalPosition {
            x: OPEN_PLAYER.x + 10,
            ..OPEN_RAT
        },
    );
    assert!(matches!(
        runtime_look_creature(&mut owner.runtime, None, owner.player, owner.rat),
        Err(ItemLookRefusal::NotVisible)
    ));
}

#[test]
fn floor_exhaust_pauses_due_attack_without_clearing_target_or_consuming_swing() {
    use crate::gameplay_transport::actor_spell::ChannelSpellStates;
    use oteryn_gameplay_spell_rules::cast::{STAIRHOP_COOLDOWN_KEY, STAIRHOP_MICROS};
    let mut owner = owner();
    let mut states = ChannelSpellStates::default();
    states
        .initialize(
            &owner.runtime,
            owner.player,
            owner.session,
            crate::gameplay_transport::actor_spell::tests::FACTS,
            (0, 0),
            at(0),
        )
        .expect("player state");
    assert_eq!(
        owner.target(T0, Some(owner.rat), 1),
        AttackIntentDisposition::Ok
    );
    states
        .get_mut(&owner.runtime, owner.player, owner.session)
        .expect("state")
        .cooldowns
        .groups
        .insert(STAIRHOP_COOLDOWN_KEY.into(), at(T0 + STAIRHOP_MICROS));
    let digest = owner.runtime.content_pin().server_artifact_digest();
    let constants = AttackConstants::checked_in().expect("attack rules");
    let entry = owner.attack.entries.first_mut().expect("held attack");
    entry.weapon = Some(WeaponFacts {
        item_key: None,
        weapon: SwingWeapon::Fists,
        content_digest: digest,
        ranged: None,
    });
    assert!(
        super::drain::select_swing(
            entry,
            &owner.runtime,
            &states,
            &owner.room,
            digest,
            at(T0 + STAIRHOP_MICROS - 1),
            constants
        )
        .is_none()
    );
    assert_eq!(entry.next_ordinal, 0);
    assert_eq!(entry.target_ref, Some(owner.rat));
    assert!(!owner.attack.settle_pacified_target(
        &owner.runtime,
        &states,
        owner.player,
        owner.session
    ));
    // A held target survives, and a due attack resumes exactly at the deadline.
    let entry = owner.attack.entries.first_mut().expect("held attack");
    assert!(
        super::drain::select_swing(
            entry,
            &owner.runtime,
            &states,
            &owner.room,
            digest,
            at(T0 + STAIRHOP_MICROS),
            constants
        )
        .is_some()
    );
    assert_eq!(entry.next_ordinal, 1);
    assert_eq!(entry.target_ref, Some(owner.rat));
}

/// The held weapon has no age. A swing hours later still uses it, a failed read leaves it, and
/// a named change of the worn equipment ends it before the next swing.
#[test]
fn a_held_weapon_swings_until_its_equipment_moves() {
    use crate::gameplay_transport::actor_spell::{ChannelSpellStates, tests::FACTS};
    use crate::gameplay_transport::owner_copy::{OwnerCopies, Part, Whose};
    let mut owner = owner();
    let (player, session) = (owner.player, owner.session);
    let start = T0;
    let hour = 3_600_000_000;
    let mut states = ChannelSpellStates::default();
    states
        .initialize(&owner.runtime, player, session, FACTS, (0, 0), at(0))
        .expect("player state");
    assert_eq!(
        owner.target(T0, Some(owner.rat), 1),
        AttackIntentDisposition::Ok
    );
    let digest = owner.runtime.content_pin().server_artifact_digest();
    let constants = AttackConstants::checked_in().expect("attack rules");
    let copies = OwnerCopies::default();
    let gear = copies.gear(session).expect("equipment mark");
    let entry = owner.attack.entries.first_mut().expect("held attack");
    entry.weapon = Some(WeaponFacts {
        weapon: SwingWeapon::Fists,
        item_key: None,
        ranged: None,
        content_digest: digest,
    });
    entry.weapon_source = Some(WeaponSource {
        gear,
        inputs: None,
        read_at: at(start),
    });
    let swings = |attack: &mut ChannelAttackStates, now| {
        let entry = attack.entries.first_mut().expect("held attack");
        entry.settle_weapon(&copies);
        super::drain::select_swing(
            entry,
            &owner.runtime,
            &states,
            &owner.room,
            digest,
            at(now),
            constants,
        )
        .is_some()
    };
    assert!(swings(&mut owner.attack, start));
    assert!(
        owner
            .attack
            .weapon_read_due(
                player,
                session,
                &digest,
                Some(FACTS.level),
                at(start + hour),
                &copies
            )
            .is_some(),
        "a weapon that no proof watches is read again"
    );
    assert!(
        swings(&mut owner.attack, start + hour),
        "that read did not come back: the last weapon still swings"
    );
    drop(copies.writing(Whose::Session(session), Part::Commanded));
    assert!(
        swings(&mut owner.attack, start + 2 * hour),
        "a command that names no equipment"
    );
    drop(copies.writing(Whose::Session(session), Part::Worn));
    assert!(
        !swings(&mut owner.attack, start + 3 * hour),
        "the equipment moved: the old weapon never swings again"
    );
    assert!(
        owner
            .attack
            .weapon_read_due(
                player,
                session,
                &digest,
                Some(FACTS.level),
                at(start + 3 * hour),
                &copies
            )
            .is_some()
    );
}

/// A move answered from memory names no change to the copies. The kept weapon ends by itself, a
/// read that began before the move stores nothing, and the read after it does.
#[test]
fn a_move_from_memory_ends_the_kept_weapon_and_the_read_it_overtook() {
    use crate::gameplay_transport::owner_copy::OwnerCopies;
    let mut owner = owner();
    let (player, session) = (owner.player, owner.session);
    assert_eq!(
        owner.target(T0, Some(owner.rat), 1),
        AttackIntentDisposition::Ok
    );
    let digest = owner.runtime.content_pin().server_artifact_digest();
    let copies = OwnerCopies::default();
    let gear = copies.gear(session).expect("equipment mark");
    let source = WeaponSource {
        gear,
        inputs: None,
        read_at: at(T0),
    };
    let fists = || WeaponFacts {
        weapon: SwingWeapon::Fists,
        item_key: None,
        ranged: None,
        content_digest: digest,
    };
    let due = |attack: &mut ChannelAttackStates| {
        attack.weapon_read_due(player, session, &digest, None, at(T0), &copies)
    };
    let before = due(&mut owner.attack).expect("the first read");
    owner
        .attack
        .store_weapon(player, session, before, fists(), source);
    assert_eq!(due(&mut owner.attack), None);

    owner.attack.forget_weapon(player, session);
    let after = due(&mut owner.attack).expect("the read after the move");
    owner
        .attack
        .store_weapon(player, session, before, fists(), source);
    assert_eq!(due(&mut owner.attack), Some(after));
    owner
        .attack
        .store_weapon(player, session, after, fists(), source);
    assert_eq!(due(&mut owner.attack), None);
}

#[test]
fn transcendence_owner_installs_stage_three_avatar_after_offense()
-> Result<(), Box<dyn std::error::Error>> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), String> {
            use crate::gameplay_transport::actor_spell::ChannelSpellStates;
            use crate::spell::{Vocation, cast::CharacterCastFacts};
            use oteryn_gameplay_combat_rules::resolution::equipped_offence::EquippedOffence;
            use oteryn_gameplay_domain::domain::condition::ConditionValues;

            let content = crate::gameplay_transport::equipment_move::equipment_effects_owner::tests::tier_proc_content()
                .map_err(|error| error.to_string())?;
            let Owner { runtime, player, session, mut attack, .. } = owner();
            let mut spells = ChannelSpellStates::default();
            spells.initialize(&runtime, player, session, CharacterCastFacts {
                vocation: Vocation::EliteKnight,
                level: 500,
                magic_level: 10,
                max_health: 1_000,
                max_mana: 500,
                max_soul: 100,
            }, (0, 0), at(T0)).ok_or("playable spell actor")?;
            spells.get_mut(&runtime, player, session).ok_or("live spell state")?
                .install_equipped_offence(EquippedOffence {
                    legs_tier: 6,
                    boots_tier: 3,
                    ..EquippedOffence::default()
                });
            let who = (player, session);
            attack.record_hit_taken(&runtime, player, session, at(T0));
            assert!(attack.prepare_transcendence(&runtime, &spells, &content, who, at(T0)).is_none());

            let (now, trial) = (1..=2_000).find_map(|i| {
                let now = at(T0 + i * 2_000_000 + 17);
                attack.record_aggressive_spell(&runtime, player, session, now);
                attack.prepare_transcendence(&runtime, &spells, &content, who, now)
                    .map(|trial| (now, trial))
            }).ok_or("deterministic winning Transcendence trial")?;
            attack.commit_transcendence(&runtime, &mut spells, who, trial);
            let state = spells.get(&runtime, player, session).ok_or("live spell state")?;
            let end = now.get() + 7_000_000;
            assert!(matches!(
                state.owned_conditions().attributes_at(end - 1),
                Some(ConditionValues::Attributes {
                    critical_chance_percent: 100,
                    critical_extra_percentage_points: 15,
                    incoming_reduction_percent: 15,
                    ..
                })
            ));
            assert_eq!(state.owned_conditions().outfit_at(end - 1), Some(1593));
            assert_eq!(state.owned_conditions().attributes_at(end), None);
            assert_eq!(state.owned_conditions().outfit_at(end), None);
            assert!(state.cooldowns.spells.is_empty());

            let mut active_offence = state.equipped_offence();
            equipped_offence::apply_avatar_critical(&mut active_offence, state, at(end - 1));
            assert_eq!(active_offence.critical(100, 10_000), 125);
            let mut expired_offence = state.equipped_offence();
            equipped_offence::apply_avatar_critical(&mut expired_offence, state, at(end));
            assert_eq!(expired_offence.critical(100, 10_000), 100);

            let index = attack.index(player, session).ok_or("attack entry")?;
            let last_trial = attack.entries[index].transcendence_tick_us;
            let next = at(now.get() + 2_000_000);
            attack.record_aggressive_spell(&runtime, player, session, next);
            assert!(attack.prepare_transcendence(&runtime, &spells, &content, who, next).is_none());
            assert_eq!(attack.entries[index].transcendence_tick_us, last_trial);
            Ok(())
        })?
        .join()
        .map_err(|_| "Transcendence owner test panicked")??;
    Ok(())
}

#[test]
fn momentum_periodic_turn_shortens_spell_and_secondary_deadlines() -> Result<(), &'static str> {
    use crate::gameplay_transport::actor_spell::{ChannelSpellStates, tests::FACTS};
    use oteryn_gameplay_combat_rules::resolution::equipped_offence::EquippedOffence;
    use oteryn_gameplay_spell_rules::cast::STAIRHOP_COOLDOWN_KEY;

    let mut owner = owner();
    let native = crate::content::qualified_native_gameplay_test_state(owner.room.compiled())
        .map_err(|_| "pinned spell book")?;
    let book = native.spell_book();
    let long = book.spells.first().ok_or("long spell")?.key.as_str();
    let short = book.spells.get(1).ok_or("short spell")?.key.as_str();
    let (actor, session) = (owner.player, owner.session);
    let mut states = ChannelSpellStates::default();
    states
        .initialize(&owner.runtime, actor, session, FACTS, (0, 0), at(T0))
        .ok_or("player state")?;
    states
        .get_mut(&owner.runtime, actor, session)
        .ok_or("current player")?
        .install_equipped_offence(EquippedOffence {
            helmet_tier: crate::domain::forge::ItemTier::MAX,
            ..Default::default()
        });
    let tick = |states: &mut ChannelSpellStates, owner: &mut Owner, now| {
        owner
            .attack
            .tick_momentum(&owner.runtime, states, (actor, session), now, true, |_| {
                Some(0)
            });
    };
    let groups = [
        "attack",
        "healing",
        "support",
        "special",
        "focus",
        STAIRHOP_COOLDOWN_KEY,
    ];
    owner
        .attack
        .record_hit_taken(&owner.runtime, actor, session, at(T0));
    tick(&mut states, &mut owner, at(T0));
    let now = at(T0 + 2_000_000);
    let deadline = at(now.get() + 5_000_000);
    let state = states
        .get_mut(&owner.runtime, actor, session)
        .ok_or("current player")?;
    state.cooldowns.spells.insert(long.into(), deadline);
    state
        .cooldowns
        .spells
        .insert(short.into(), at(now.get() + 1_000_000));
    for group in groups {
        state.cooldowns.groups.insert(group.into(), deadline);
    }
    tick(&mut states, &mut owner, now);
    let cooldowns = states
        .get(&owner.runtime, actor, session)
        .ok_or("current player")?
        .cooldowns
        .clone();
    assert_eq!(cooldowns.spells[long], at(now.get() + 3_000_000));
    assert_eq!(cooldowns.spells[short], now);
    for group in ["focus", "special"] {
        assert_eq!(cooldowns.groups[group], at(now.get() + 3_000_000));
    }
    for group in ["attack", "healing", "support", STAIRHOP_COOLDOWN_KEY] {
        assert_eq!(cooldowns.groups[group], at(now.get() + 5_000_000));
    }
    for repeated in [now, at(now.get() + 1_000_000)] {
        tick(&mut states, &mut owner, repeated);
        assert_eq!(
            states
                .get(&owner.runtime, actor, session)
                .ok_or("current player")?
                .cooldowns,
            cooldowns
        );
    }
    Ok(())
}
