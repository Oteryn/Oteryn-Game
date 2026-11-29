use super::*;
use crate::content::channel_content_pin::ChannelContentPin;
use crate::content::creature_policy::{
    CompiledCreaturePolicies, CompiledCreaturePolicy, CreatureExactRatio, CreatureFlags,
};
use crate::foundation::{MovementLocalPosition, NodeId};

#[test]
fn spell_armor_reduction_uses_floor_bounds() {
    let world = WorldId::decode(&id(1)).expect("world");
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        world,
        ChannelId::decode(&id(2)).expect("channel"),
        NodeId::decode(&id(3)).expect("node"),
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        4,
        ChannelContentPin::test(world),
    )
    .expect("runtime");
    let session = GameSessionId::decode(&id(4)).expect("session");
    let reservation = runtime.reserve_fresh_session(session).expect("reserve");
    let caster = runtime.commit_fresh_session(reservation).expect("caster");
    runtime
        .initialize_first_entry_position(caster)
        .expect("entry");
    let state = player();
    let content_digest = runtime.content_pin().server_artifact_digest();
    let base_armor = 10;
    let policy = CompiledCreaturePolicy {
        definition_key: "fixture:armor".into(),
        definition_revision: "fixture:1".into(),
        display_name: "Armor fixture".into(),
        maximum_health: 20,
        forge_difficulty: None,
        base_speed: 110,
        outfit_look_type: 1,
        object_look_type: None,
        summonable: false,
        convinceable: false,
        mana_cost: None,
        is_familiar: false,
        condition_immunities: vec![],
        defense: None,
        armor: Some(base_armor),
        mitigation: Some(CreatureExactRatio {
            numerator: 0,
            denominator: 1,
        }),
        resistances: vec![],
        damage_immunities: vec![],
        healing_from_damage: vec![],
        flags: CreatureFlags {
            attackable: true,
            illusionable: false,
            health_hidden: false,
        },
        preferred_distance: None,
        reward_boss: Some(false),
        blocked_by_nearby_players: false,
    };
    runtime
        .install_companion_policies(
            CompiledCreaturePolicies::from_active_artifact(content_digest, vec![policy])
                .expect("creature policies"),
        )
        .expect("active policies");
    let target = runtime
        .admit_pinned_test_creature(MovementLocalPosition {
            x: 10,
            y: 9,
            floor: 7,
        })
        .expect("creature");
    runtime
        .install_creature_policy(target, "fixture:armor")
        .expect("active armor policy");
    let binding = LiveActorBinding {
        source_id: 1,
        actor: target,
        target_atom: runtime
            .creature_spell_target_atom(target)
            .expect("target atom"),
    };
    let hit = MagnitudePlan {
        target: binding.source_id,
        magnitude: 6,
        bonus_percent: 0,
        side_percent: None,
        delay_ms: 0,
    };
    let plan = NativeCombatPlan::Combat(CombatPlan {
        element: Element::Physical,
        area: None,
        hits: vec![hit.clone()],
        cooldown_ms: None,
        shared_cooldown: None,
        reduce_all_spell_cooldowns_ms: 0,
        block_armor: true,
        use_weapon_charges: false,
        weapon_missile: false,
        dispel_paralysis_targets: vec![],
        resolve_critical_and_fatal_once: false,
    });
    let mut attributes = MagnitudeOwnedAttributes {
        policy: MagnitudePolicy::BaselineTest,
        item_augments: vec![],
        owner_revisions: Some((1, 1, None)),
        binding: MagnitudeOwnerBinding {
            actor: caster,
            session,
            character: CharacterId::decode(&id(5)).expect("character"),
            lease_generation: 1,
            player_revision: state.revision(),
            content_digest,
        },
        base_critical_chance_permyriad: None,
        base_critical_extra_permyriad: None,
        equipment_critical_chance_permyriad: None,
        equipment_critical_extra_permyriad: None,
        fatal_chance_permyriad: None,
        armor_penetration_permyriad: None,
        elemental_pierce_permyriad: None,
        wheel_effects: None,
        wheel_flat_damage: None,
        wheel_flat_healing: None,
        source_damage_multiplier_percent: None,
        source_healing_multiplier_percent: None,
        healing_dealt_percent: None,
        monster_armor_disabled: None,
        inactive_extra_stages: None,
    };
    // TibiaWiki Formulae § Armor Reduction.
    for (armor, low, high) in [
        (0, 0, 0),
        (1, 0, 0),
        (2, 1, 1),
        (3, 1, 1),
        (4, 2, 3),
        (5, 2, 3),
    ] {
        attributes.armor_penetration_permyriad = Some(10_000 * (base_armor - armor) / base_armor);
        let mut owner = PreparedMagnitudeOwner::qualify(
            &runtime,
            &state,
            caster,
            session,
            Some(&attributes),
            &plan,
            std::slice::from_ref(&binding),
            &[],
            1,
        )
        .expect("qualified magnitude owner");
        let mut draws = Vec::new();
        let damage = owner.finish(&plan, &hit, &binding, &mut |min, max| {
            draws.push((min, max));
            max
        });
        assert_eq!(damage, Ok(hit.magnitude - high), "effective armor {armor}");
        assert_eq!(
            draws,
            if low == high {
                vec![]
            } else {
                vec![(low, high)]
            }
        );
    }
}
