#![allow(clippy::expect_used, clippy::panic)]
use crate::content::ProjectV2Draft;
use crate::content::{
    ProjectV2AuthoringProfileData as Data, ProjectV2DefinitionRef as Ref, ProjectV2Family,
};
use crate::creature_area_heal::CreatureHealCatalog;
use crate::creature_auto_attack::ProfileAbilityProposal;
use crate::creature_auto_attack::{AttackError, AttackFacts};
use crate::creature_damage_spell::composed::*;
use crate::creature_damage_spell::{SpellCombatFacts, SpellWorldReader, hex};
use crate::foundation::owner_timer::SemanticTimeMicros;
use crate::foundation::{
    ChannelRuntimeV1, ExactActorRef, GameSessionId, RuntimeWorkStamp, ScopeRuntimeFence,
};
use crate::gameplay_transport::actor_spell::{ChannelSpellStates, tests::FACTS};
use crate::player_lethal::{PlayerDamageReceipt, PlayerLethalVitals};
use oteryn_gameplay_content::content::creature_attack_geometry::Facing;
use oteryn_gameplay_foundation::foundation::profile_schedule::ScheduleList;
use {
    crate::foundation::{ChannelId, MovementLocalPosition, NodeId, WorldId},
    oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin,
};
fn fixture() -> (ChannelRuntimeV1, ProjectV2Draft) {
    let v:serde_json::Value=serde_json::from_str(include_str!(concat!(env!("CARGO_MANIFEST_DIR"),"/../../../docs/agents/evidence/monster-full-mechanics-20261004/lanes/conditions/remaining-source-families/multi/composed/native-fixture.json"))).expect("qualified fixture");
    let id = |t: u8| [1, 0, 0, 0, 0, 0, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, t];
    let w = WorldId::decode(&id(1)).expect("qualified fixture");
    let r = ChannelRuntimeV1::from_committed_assignment(
        w,
        ChannelId::decode(&id(2)).expect("qualified fixture"),
        NodeId::decode(&id(3)).expect("qualified fixture"),
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        64 + 8,
        ChannelContentPin::test(w),
    )
    .expect("qualified fixture");
    let draft = ProjectV2Draft {
        core: crate::content::ProjectDraft {
            project_revision: "fixture-r1".into(),
            package_key: "oteryn:fixture".into(),
            semantic_schema_version: "v2".into(),
            licensing_metadata: "fixture".into(),
            world_id: r
                .content_pin()
                .world_id()
                .as_bytes()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect(),
            coordinate_frame: "fixture".into(),
            records: serde_json::from_value(v["records"].clone()).expect("qualified fixture"),
            imports: vec![],
            metadata: vec![],
        },
        state: crate::content::ProjectV2State {
            authoring_profiles: serde_json::from_value(v["authoring_profiles"].clone())
                .expect("qualified fixture"),
            source_identity_bindings: serde_json::from_value(v["source_identity_bindings"].clone())
                .expect("qualified fixture"),
            sources: serde_json::from_value(v["sources"].clone()).expect("qualified fixture"),
            ..Default::default()
        },
    };
    (r, draft)
}
fn cref(name: &str) -> Ref {
    Ref {
        family: ProjectV2Family::Creature,
        key: format!("oteryn:creature.{name}"),
        revision: "definition-r1".into(),
    }
}
struct World {
    target: ExactActorRef,
    session: GameSessionId,
    missing: bool,
    missing_npc: bool,
    npc_primary: bool,
    visible: bool,
    target_protected: bool,
    creature_response: Option<u32>,
    response_amounts: Vec<u32>,
}
impl SpellWorldReader for World {
    fn current_players(
        &mut self,
        r: &ChannelRuntimeV1,
        _: RuntimeWorkStamp,
    ) -> Option<Vec<(ExactActorRef, GameSessionId)>> {
        r.player_control_facts(self.target, self.session).ok()?;
        Some(vec![(self.target, self.session)])
    }
    fn current_facing(
        &mut self,
        _: &ChannelRuntimeV1,
        _: ExactActorRef,
        _: RuntimeWorkStamp,
    ) -> Option<Facing> {
        Some(Facing::West)
    }
    fn tile_allowed(
        &mut self,
        r: &ChannelRuntimeV1,
        c: ExactActorRef,
        _: i32,
        _: i32,
        z: i16,
        _: RuntimeWorkStamp,
    ) -> Option<bool> {
        let p = r.read_actor_position(c).ok()?;
        if self.missing || p.context() != r.pinned_movement_context() {
            return None;
        }
        Some(z == p.position().floor)
    }
    fn combat(
        &mut self,
        r: &ChannelRuntimeV1,
        i: ExactActorRef,
        t: ExactActorRef,
        s: GameSessionId,
        _: Option<&str>,
        _: RuntimeWorkStamp,
    ) -> Option<SpellCombatFacts> {
        r.player_control_facts(t, s).ok()?;
        r.read_actor_position(i).ok()?;
        if self.missing {
            return None;
        }
        Some(SpellCombatFacts {
            attack: AttackFacts {
                issuer: i,
                target: t,
                session: s,
                revision: 1,
                visible: self.visible,
                issuer_pz: false,
                target_pz: false,
                issuer_protected: false,
                target_protected: self.target_protected,
                armor: 0,
                player_level: 1,
                reference_level_party_lowest: None,
                defense: 0,
            },
            multiplier_ppm: 1_000_000,
            equipment_protection: None,
            immune: false,
            condition_policy: None,
        })
    }
}
impl ComposedWorldReader for World {
    fn creature_combat(
        &mut self,
        r: &ChannelRuntimeV1,
        c: ExactActorRef,
        t: ExactActorRef,
        _: Option<&str>,
        _: RuntimeWorkStamp,
    ) -> Option<CreatureCombatFacts> {
        if self.missing
            || self.missing_npc
            || !r.contains_live_creature(c)
            || !r.contains_live_creature(t)
        {
            return None;
        }
        Some(CreatureCombatFacts {
            allowed: self.npc_primary,
            immune: false,
            armor: 0,
            multiplier_ppm: 1_000_000,
        })
    }
    fn creature_damage_response(
        &mut self,
        _: &ChannelRuntimeV1,
        _: ExactActorRef,
        _: ExactActorRef,
        _: Option<&str>,
        amount: u32,
        _: CreatureCombatFacts,
        _: RuntimeWorkStamp,
    ) -> Option<u32> {
        self.response_amounts.push(amount);
        Some(self.creature_response.unwrap_or(amount))
    }
    fn callback_allowed(
        &mut self,
        r: &ChannelRuntimeV1,
        c: ExactActorRef,
        t: ExactActorRef,
        _: &Ref,
        _: RuntimeWorkStamp,
    ) -> Option<bool> {
        if self.missing || !r.contains_live_creature(c) {
            return None;
        }
        r.read_actor_position(t).ok()?;
        Some(true)
    }
    fn non_player_side(
        &mut self,
        r: &ChannelRuntimeV1,
        t: ExactActorRef,
        _: RuntimeWorkStamp,
    ) -> Option<bool> {
        if self.missing {
            return None;
        }
        r.native_summon_role(t).ok().map(|master| master.is_none())
    }
    fn top_creature(
        &mut self,
        r: &ChannelRuntimeV1,
        t: ExactActorRef,
        _: RuntimeWorkStamp,
    ) -> Option<bool> {
        if self.missing {
            return None;
        }
        r.read_actor_position(t).ok()?;
        Some(true)
    }
}
fn setup(
    name: &str,
    index: usize,
    npc_name: &str,
    npc_health: u64,
) -> (
    ChannelRuntimeV1,
    ChannelSpellStates,
    ComposedSource,
    CreatureHealCatalog,
    ProfileAbilityProposal,
    World,
    ScopeRuntimeFence,
    RuntimeWorkStamp,
    ExactActorRef,
) {
    setup_at(name, index, npc_name, npc_health, None, FACTS.max_health)
}
fn setup_at(
    name: &str,
    index: usize,
    npc_name: &str,
    npc_health: u64,
    at: Option<MovementLocalPosition>,
    maximum_health: u32,
) -> (
    ChannelRuntimeV1,
    ChannelSpellStates,
    ComposedSource,
    CreatureHealCatalog,
    ProfileAbilityProposal,
    World,
    ScopeRuntimeFence,
    RuntimeWorkStamp,
    ExactActorRef,
) {
    let (mut r, draft) = fixture();
    let session = GameSessionId::decode(&[1, 0, 0, 0, 0, 0, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, 8])
        .expect("qualified fixture");
    let reserved = r.reserve_fresh_session(session).expect("qualified fixture");
    let target = r.commit_fresh_session(reserved).expect("qualified fixture");
    if let Some(at) = at {
        r.initialize_source_pinned_lab_player_position(target, session, at)
            .expect("qualified source position");
    } else {
        r.initialize_first_entry_position(target)
            .expect("qualified fixture");
    }
    let at = r
        .read_actor_position(target)
        .expect("qualified fixture")
        .position();
    let caster = cref(name);
    let health = draft
        .state
        .authoring_profiles
        .iter()
        .find_map(|p| match &p.data {
            Data::Creature(c) if p.target == caster => c.health,
            _ => None,
        })
        .expect("qualified fixture");
    let actor = r
        .admit_source_pinned_lab_creature(
            MovementLocalPosition {
                x: at.x + 1,
                y: at.y,
                floor: at.floor,
            },
            &caster.key,
            health as i64,
        )
        .expect("qualified fixture");
    let npc = r
        .admit_source_pinned_lab_creature(
            MovementLocalPosition {
                x: at.x - 2,
                y: at.y,
                floor: at.floor,
            },
            &cref(npc_name).key,
            npc_health as i64,
        )
        .expect("qualified fixture");
    let source =
        ComposedSource::from_native(&draft, &caster, index, [1; 32]).expect("qualified fixture");
    let catalog = CreatureHealCatalog::from_native(&draft, [1; 32]).expect("qualified fixture");
    let revisions = crate::ability::RevisionSet::new(
        "rules-r1",
        "content-r1",
        "policy-r1",
        "definition-r1",
        "sim-r1",
    )
    .expect("qualified fixture");
    let atom = format!("fixture:{}", hex(&actor.placement_identity()));
    let proposal = ProfileAbilityProposal {
        issuer: actor,
        target,
        ability: source.ability.clone(),
        list: ScheduleList::Attack,
        entry_index: index,
        magnitude: source.magnitude,
        range_tiles: source.range,
        occurrence: crate::ability::AbilityOccurrence::new(
            &format!(
                "ai-profile:{}:0:attack:{index}",
                hex(&actor.placement_identity())
            ),
            revisions,
        )
        .expect("qualified fixture"),
        intent: crate::ability::AiAbilityAdapter::normalize(&atom, &[&atom])
            .expect("qualified fixture"),
    };
    let mut states = ChannelSpellStates::default();
    let mut facts = FACTS;
    facts.max_health = maximum_health;
    states
        .initialize(
            &r,
            target,
            session,
            facts,
            (0, 0),
            oteryn_simulation_determinism::SemanticTimeMicros::from_micros(0),
        )
        .expect("qualified fixture");
    let b = r.binding();
    let (fence, stamp) =
        crate::foundation::crystal_timer_fixture(b.runtime_scope(), b.scope_generation())
            .expect("qualified fixture");
    (
        r,
        states,
        source,
        catalog,
        proposal,
        World {
            target,
            session,
            missing: false,
            missing_npc: false,
            npc_primary: false,
            visible: true,
            target_protected: false,
            creature_response: None,
            response_amounts: Vec::new(),
        },
        fence,
        stamp,
        npc,
    )
}
#[test]
fn all16_multi_source_closures_qualify_and_secondary_substitution_refuses() {
    let (_, mut d) = fixture();
    let expected: serde_json::Value =
        serde_json::from_str(SOURCE_BODIES).expect("qualified fixture");
    for c in expected["cases"].as_array().expect("qualified fixture") {
        let s = ComposedSource::from_native(
            &d,
            &Ref {
                family: ProjectV2Family::Creature,
                key: c["creature"].as_str().expect("qualified fixture").into(),
                revision: "definition-r1".into(),
            },
            c["entry"].as_u64().expect("qualified fixture") as usize,
            [1; 32],
        )
        .expect("qualified fixture");
        assert!(!s.callbacks.is_empty());
        let from_parts = ComposedSource::from_native_parts(
            &Ref {
                family: ProjectV2Family::Creature,
                key: c["creature"].as_str().expect("source creature").into(),
                revision: "definition-r1".into(),
            },
            c["entry"].as_u64().expect("source entry") as usize,
            &d.core.records,
            &d.state.authoring_profiles,
            [1; 32],
        )
        .expect("same loaded closure qualification");
        assert_eq!(from_parts.source_fingerprint(), s.source_fingerprint());
    }
    let callback = d
        .state
        .authoring_profiles
        .iter_mut()
        .find(|p| p.target.key == "oteryn:effect.spell.frozen_minion_wave.effect-callback-2")
        .expect("qualified fixture");
    if let Data::Effect(e) = &mut callback.data {
        e.damage_type = "fire".into()
    } else {
        panic!("native effect")
    };
    assert!(matches!(
        ComposedSource::from_native(&d, &cref("frozen_minion"), 2, [1; 32]),
        Err(AttackError::InvalidSource)
    ));
}
#[test]
fn frozen_positive_ice_source_heals_real_player_and_creature_once_no_primary_damage() {
    let (mut r, mut states, source, catalog, p, mut world, fence, stamp, npc) =
        setup("frozen_minion", 2, "frozen_minion", 1000);
    states
        .apply_attack_damage(
            &mut r,
            p.target,
            world.session,
            50,
            "frozen-before-source-heal",
            crate::foundation::owner_timer::OwnerClock::now(
                &crate::foundation::owner_timer::VirtualOwnerClock::new(
                    crate::foundation::owner_timer::SemanticTimeMicros::from_micros(0),
                ),
            ),
        )
        .expect("qualified fixture");
    let mut owner = ComposedOwner::default();
    let first = owner
        .execute(
            &mut r,
            &fence,
            stamp,
            &mut states,
            &catalog,
            &source,
            &p,
            &mut world,
            SemanticTimeMicros::from_micros(1),
        )
        .expect("qualified fixture");
    assert!(first.primary.is_none());
    let heal = first
        .branches
        .iter()
        .find_map(|(_, t, x)| match x {
            Ok(BranchReceipt::PlayerHeal(h)) if *t == p.target => Some(*h),
            _ => None,
        })
        .expect("positive ICE callback heals actual player");
    assert_eq!(
        (heal.health_before, heal.health_after, heal.applied),
        (135, 185, 50)
    );
    let npc_heal = first
        .branches
        .iter()
        .find_map(|(_, t, x)| match x {
            Ok(BranchReceipt::Creature(h)) if *t == npc => Some(*h),
            _ => None,
        })
        .expect("nonplayer callback real HP");
    assert!((1200..=1700).contains(&npc_heal.health_after));
    assert_eq!(
        owner
            .execute(
                &mut r,
                &fence,
                stamp,
                &mut states,
                &catalog,
                &source,
                &p,
                &mut world,
                SemanticTimeMicros::from_micros(2)
            )
            .expect("qualified fixture"),
        first
    );
    assert_eq!(
        states
            .source_player_health(&r, p.target, world.session)
            .expect("qualified fixture"),
        (185, 185, 3)
    );
    assert_eq!(
        r.read_source_creature_health(npc, "oteryn:creature.frozen_minion", 3725)
            .expect("qualified fixture"),
        npc_heal.health_after as u64
    );
}
#[test]
fn missing_callback_policy_refuses_before_primary_hp_and_raw_health_secondary_executes() {
    let (mut r, mut states, source, catalog, p, mut world, fence, stamp, npc) =
        setup("freed_soul", 0, "the_souldespoiler", 10000);
    let mut owner = ComposedOwner::default();
    world.missing = true;
    assert_eq!(
        owner.execute(
            &mut r,
            &fence,
            stamp,
            &mut states,
            &catalog,
            &source,
            &p,
            &mut world,
            SemanticTimeMicros::from_micros(1)
        ),
        Err(AttackError::MissingCombatFacts)
    );
    assert_eq!(
        states
            .source_player_health(&r, p.target, world.session)
            .expect("qualified fixture")
            .0,
        185
    );
    assert_eq!(
        catalog
            .current_target(&r, npc)
            .expect("qualified fixture")
            .0,
        "oteryn:creature.the_souldespoiler"
    );
    world.missing = false;
    let result = owner
        .execute(
            &mut r,
            &fence,
            stamp,
            &mut states,
            &catalog,
            &source,
            &p,
            &mut world,
            SemanticTimeMicros::from_micros(2),
        )
        .expect("qualified fixture");
    let hp = result
        .branches
        .iter()
        .find_map(|(_, t, x)| match x {
            Ok(BranchReceipt::Creature(h)) if *t == npc => Some(*h),
            _ => None,
        })
        .expect("qualified fixture");
    assert!((8000..=9500).contains(&hp.health_after));
    assert_eq!(hp.health_before, 10000);
    assert!(result.primary.is_some());
}
struct RefusePlayerHeal(ChannelSpellStates);
impl PlayerLethalVitals for RefusePlayerHeal {
    fn apply_attack_damage(
        &mut self,
        r: &mut ChannelRuntimeV1,
        t: ExactActorRef,
        s: GameSessionId,
        n: u32,
        o: &str,
        now: crate::foundation::owner_timer::SemanticTimeMicros,
    ) -> Option<PlayerDamageReceipt> {
        self.0.apply_attack_damage(r, t, s, n, o, now)
    }
    fn source_player_health(
        &self,
        r: &ChannelRuntimeV1,
        t: ExactActorRef,
        s: GameSessionId,
    ) -> Option<(u32, u32, u64)> {
        self.0.source_player_health(r, t, s)
    }
}
#[test]
fn later_player_heal_refusal_retains_earlier_native_creature_receipt_and_replay() {
    let (mut r, states, source, catalog, p, mut world, fence, stamp, npc) =
        setup("frozen_minion", 2, "frozen_minion", 1000);
    let mut vitals = RefusePlayerHeal(states);
    let mut owner = ComposedOwner::default();
    let hit = owner
        .execute(
            &mut r,
            &fence,
            stamp,
            &mut vitals,
            &catalog,
            &source,
            &p,
            &mut world,
            SemanticTimeMicros::from_micros(1),
        )
        .expect("qualified fixture");
    assert!(
        hit.branches
            .iter()
            .any(|(_, t, x)| *t == npc && matches!(x, Ok(BranchReceipt::Creature(_))))
    );
    assert!(
        hit.branches
            .iter()
            .any(|(_, t, x)| *t == p.target && *x == Err(AttackError::MissingVitals))
    );
    assert_eq!(
        vitals
            .source_player_health(&r, p.target, world.session)
            .expect("qualified fixture")
            .0,
        185
    );
    assert_eq!(
        owner
            .execute(
                &mut r,
                &fence,
                stamp,
                &mut vitals,
                &catalog,
                &source,
                &p,
                &mut world,
                SemanticTimeMicros::from_micros(2)
            )
            .expect("qualified fixture"),
        hit
    );
}

#[test]
fn missing_independent_npc_combat_refuses_all_hp_then_primary_precedes_tile_heal() {
    let (mut r, mut states, source, catalog, p, mut world, fence, stamp, npc) =
        setup("aggressive_lava", 1, "fiery_heart", 1000);
    let mut owner = ComposedOwner::default();
    world.missing_npc = true;
    assert_eq!(
        owner.execute(
            &mut r,
            &fence,
            stamp,
            &mut states,
            &catalog,
            &source,
            &p,
            &mut world,
            SemanticTimeMicros::from_micros(1)
        ),
        Err(AttackError::MissingCombatFacts)
    );
    assert_eq!(
        states
            .source_player_health(&r, p.target, world.session)
            .expect("qualified fixture")
            .0,
        185
    );
    assert_eq!(
        r.read_source_creature_health(npc, "oteryn:creature.fiery_heart", 7500)
            .expect("qualified fixture"),
        1000
    );
    assert!(owner.memos.is_empty());
    world.missing_npc = false;
    world.npc_primary = true;
    let hit = owner
        .execute(
            &mut r,
            &fence,
            stamp,
            &mut states,
            &catalog,
            &source,
            &p,
            &mut world,
            SemanticTimeMicros::from_micros(2),
        )
        .expect("qualified fixture");
    assert!(
        hit.primary.as_ref().expect("qualified fixture").requested > 0,
        "source fixture must exercise a positive actual primary: {hit:?}"
    );
    let primary = hit
        .branches
        .iter()
        .find_map(|(branch, t, x)| match x {
            Ok(BranchReceipt::Creature(h)) if *branch == 0 && *t == npc => Some(*h),
            _ => None,
        })
        .expect("actual elemental primary to independently admitted Creature");
    let callback = hit
        .branches
        .iter()
        .find_map(|(branch, t, x)| match x {
            Ok(BranchReceipt::Creature(h)) if *branch == 1 && *t == npc => Some(*h),
            _ => None,
        })
        .expect("actual source tile callback follows primary");
    assert_eq!(primary.health_before, 1000);
    assert_eq!(
        primary.health_after,
        1000 - i64::from(hit.primary.as_ref().expect("qualified fixture").requested)
    );
    assert_eq!(callback.health_before, primary.health_after);
    assert!(callback.health_after >= callback.health_before);
    assert_eq!(
        owner
            .execute(
                &mut r,
                &fence,
                stamp,
                &mut states,
                &catalog,
                &source,
                &p,
                &mut world,
                SemanticTimeMicros::from_micros(3)
            )
            .expect("qualified fixture"),
        hit
    );
}

#[test]
fn source_formula_revision_and_catalog_pin_reject_before_any_owner_hp() {
    let (mut r, mut states, source, catalog, p, mut world, fence, stamp, npc) =
        setup("frozen_minion", 2, "frozen_minion", 1000);
    let mut owner = ComposedOwner::default();
    let mut changed = p.clone();
    changed.occurrence = crate::ability::AbilityOccurrence::new(
        p.occurrence.id().as_str(),
        crate::ability::RevisionSet::new(
            "rules-r1",
            "content-r1",
            "policy-r1",
            "definition-r2",
            "sim-r1",
        )
        .expect("qualified fixture"),
    )
    .expect("qualified fixture");
    assert_eq!(
        owner.execute(
            &mut r,
            &fence,
            stamp,
            &mut states,
            &catalog,
            &source,
            &changed,
            &mut world,
            SemanticTimeMicros::from_micros(1)
        ),
        Err(AttackError::InvalidSource)
    );
    let (_, draft) = fixture();
    let foreign = CreatureHealCatalog::from_native(&draft, [2; 32]).expect("qualified fixture");
    assert_eq!(
        owner.execute(
            &mut r,
            &fence,
            stamp,
            &mut states,
            &foreign,
            &source,
            &p,
            &mut world,
            SemanticTimeMicros::from_micros(1)
        ),
        Err(AttackError::ContentChanged)
    );
    assert_eq!(
        states
            .source_player_health(&r, p.target, world.session)
            .expect("qualified fixture")
            .0,
        185
    );
    assert_eq!(
        r.read_source_creature_health(npc, "oteryn:creature.frozen_minion", 3725)
            .expect("qualified fixture"),
        1000
    );
    assert!(owner.memos.is_empty());
}

// Lab admission intentionally does not install a live CreaturePolicy. Hazard must
// still prove a current wild monster, so use the existing actual source decoder.
fn qualify_hazard_monster(runtime: &mut ChannelRuntimeV1, actor: ExactActorRef, key: &str) {
    let policies = crate::content::native_gameplay::callback_source_native_test_policies(
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../content/creatures/definitions/spell-native-profiles.json"
        )),
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../content/presentations/definitions/spell-native-profiles.json"
        )),
        runtime.content_pin().server_artifact_digest(),
    )
    .expect("actual native Creature policies");
    runtime
        .install_companion_policies(policies)
        .expect("pinned policy table");
    runtime
        .install_creature_policy(actor, key)
        .expect("actual wild Creature policy");
    assert!(
        runtime
            .companion_snapshot_including_dead(actor)
            .expect("current monster")
            .state
            .master
            .is_none()
    );
}

#[test]
fn hazard_composed_positive_player_callback_scales_and_replays_once() {
    let at = MovementLocalPosition {
        x: 33520,
        y: 32760,
        floor: 13,
    };
    let mut applied = Vec::new();
    for frame in ["fixture-frame", "oteryn:frame/world-bundle-v3"] {
        let (mut runtime, mut states, source, catalog, proposal, mut world, fence, stamp, _) =
            setup_at(
                "the_source_of_corruption",
                1,
                "the_souldespoiler",
                10000,
                Some(at),
                10000,
            );
        qualify_hazard_monster(
            &mut runtime,
            proposal.issuer,
            "oteryn:creature.the_source_of_corruption",
        );
        runtime
            .install_hazard_level(proposal.target, world.session, 12)
            .expect("selection");
        runtime
            .install_hazard_world_frame(proposal.target, world.session, frame)
            .expect("frame");
        runtime
            .record_hazard_critical(proposal.target, world.session, 1_000_000)
            .expect("shared interval");
        let mut owner = ComposedOwner::default();
        let hit = owner
            .execute(
                &mut runtime,
                &fence,
                stamp,
                &mut states,
                &catalog,
                &source,
                &proposal,
                &mut world,
                SemanticTimeMicros::from_micros(2_000_000),
            )
            .expect("actual source callback");
        let callback = hit
            .branches
            .iter()
            .find_map(|(_, target, receipt)| match receipt {
                Ok(BranchReceipt::PlayerDamage(receipt)) if *target == proposal.target => {
                    Some(*receipt)
                }
                _ => None,
            })
            .expect("positive callback HP receipt");
        assert!(
            callback.applied > 0,
            "source fixture must exercise actual callback damage"
        );
        assert!(
            callback.health_after > 0,
            "the test must not clamp its callback at lethal HP"
        );
        applied.push(callback.applied);
        assert_eq!(
            runtime.last_hazard_critical_us(proposal.target, world.session),
            Some(1_000_000)
        );
        assert_eq!(
            owner
                .execute(
                    &mut runtime,
                    &fence,
                    stamp,
                    &mut states,
                    &catalog,
                    &source,
                    &proposal,
                    &mut world,
                    SemanticTimeMicros::from_micros(9_000_000)
                )
                .expect("callback replay"),
            hit
        );
        assert_eq!(
            states
                .source_player_health(&runtime, proposal.target, world.session)
                .expect("retained HP")
                .0,
            callback.health_after
        );
    }
    assert_eq!(
        applied[1],
        (u64::from(applied[0]) * 124).div_ceil(100) as u32
    );
}

#[test]
fn monster_composed_invisible_player_callback_keeps_protection_and_replay() {
    // Crystal 201189f frozen_minion_wave.lua:16-30 applies the player-side
    // callback to area occupants; it does not repeat AI visibility selection.
    for protected in [false, true] {
        let (mut runtime, mut states, source, catalog, proposal, mut world, _, _, _) =
            setup("frozen_minion", 2, "frozen_minion", 1000);
        assert!(source.primary_source().is_none());
        states
            .apply_attack_damage(
                &mut runtime,
                proposal.target,
                world.session,
                50,
                "before-invisible-composed-callback",
                SemanticTimeMicros::from_micros(0),
            )
            .expect("actual injured player");
        world.visible = false;
        world.target_protected = protected;
        let before = states
            .read_owned_player_state_test_snapshot(&runtime, proposal.target, world.session)
            .expect("actual player before callback")
            .clone();
        let stamp = runtime.issue_owner_work().expect("current composed work");
        let mut owner = ComposedOwner::default();
        let first = owner
            .execute_current(
                &mut runtime,
                stamp,
                &mut states,
                &catalog,
                &source,
                &proposal,
                &mut world,
                SemanticTimeMicros::from_micros(1),
            )
            .expect("source-qualified callback");
        let callback = first
            .branches
            .iter()
            .find(|(_, target, _)| *target == proposal.target);
        let applied = states
            .read_owned_player_state_test_snapshot(&runtime, proposal.target, world.session)
            .expect("actual player after callback")
            .clone();
        if protected {
            assert!(callback.is_none());
            assert_eq!(applied, before);
        } else {
            assert!(matches!(
                &callback.expect("invisible player receives source callback").2,
                Ok(BranchReceipt::PlayerHeal(receipt)) if receipt.applied == 50
            ));
            assert_eq!(applied.vitals().health, before.vitals().health + 50);
        }
        assert_eq!(
            owner
                .execute_current(
                    &mut runtime,
                    stamp,
                    &mut states,
                    &catalog,
                    &source,
                    &proposal,
                    &mut world,
                    SemanticTimeMicros::from_micros(2),
                )
                .expect("retained callback occurrence"),
            first
        );
        assert_eq!(
            states.read_owned_player_state_test_snapshot(&runtime, proposal.target, world.session),
            Some(&applied)
        );
    }
}

#[test]
fn monster_composed_current_owner_preserves_primary_callbacks_and_replay() {
    for healing in [false, true] {
        let (mut runtime, mut states, source, catalog, proposal, mut world, _, _, npc) = if healing
        {
            setup("frozen_minion", 2, "frozen_minion", 1000)
        } else {
            setup("aggressive_lava", 1, "fiery_heart", 1000)
        };
        if healing {
            states
                .apply_attack_damage(
                    &mut runtime,
                    proposal.target,
                    world.session,
                    50,
                    "before-current-composed-heal",
                    SemanticTimeMicros::from_micros(0),
                )
                .expect("actual injured player");
        }
        let stamp = runtime.issue_owner_work().expect("current composed work");
        let player_before = states
            .read_owned_player_state_test_snapshot(&runtime, proposal.target, world.session)
            .expect("actual player before cast")
            .clone();
        let (_, maximum) = catalog
            .current_target(&runtime, npc)
            .expect("actual source creature");
        let creature_key = if healing {
            "oteryn:creature.frozen_minion"
        } else {
            "oteryn:creature.fiery_heart"
        };
        let mut owner = ComposedOwner::default();
        world.missing = true;
        assert_eq!(
            owner.execute_current(
                &mut runtime,
                stamp,
                &mut states,
                &catalog,
                &source,
                &proposal,
                &mut world,
                SemanticTimeMicros::from_micros(1),
            ),
            Err(AttackError::MissingCombatFacts)
        );
        assert!(owner.memos.is_empty());
        assert_eq!(
            states.read_owned_player_state_test_snapshot(&runtime, proposal.target, world.session),
            Some(&player_before)
        );
        assert_eq!(
            runtime
                .read_source_creature_health(npc, creature_key, maximum)
                .expect("unchanged creature"),
            1000
        );
        world.missing = false;
        world.npc_primary = !healing;
        let first = owner
            .execute_current(
                &mut runtime,
                stamp,
                &mut states,
                &catalog,
                &source,
                &proposal,
                &mut world,
                SemanticTimeMicros::from_micros(2),
            )
            .expect("existing composed effect owners");
        if healing {
            assert!(first.primary.is_none());
            assert!(first.branches.iter().any(|(_,actor,result)| *actor==proposal.target
                && matches!(result,Ok(BranchReceipt::PlayerHeal(receipt)) if receipt.applied==50)));
        } else {
            assert!(first.primary.as_ref().expect("native primary").requested > 0);
            let primary = first
                .branches
                .iter()
                .find_map(|(branch, actor, result)| match result {
                    Ok(BranchReceipt::Creature(receipt)) if *branch == 0 && *actor == npc => {
                        Some(receipt)
                    }
                    _ => None,
                })
                .expect("primary actual creature damage");
            let callback = first
                .branches
                .iter()
                .find_map(|(branch, actor, result)| match result {
                    Ok(BranchReceipt::Creature(receipt)) if *branch == 1 && *actor == npc => {
                        Some(receipt)
                    }
                    _ => None,
                })
                .expect("subsequent actual creature heal");
            assert_eq!(callback.health_before, primary.health_after);
        }
        let committed = states
            .read_owned_player_state_test_snapshot(&runtime, proposal.target, world.session)
            .expect("committed owned player")
            .clone();
        let npc_after = runtime
            .read_source_creature_health(npc, creature_key, maximum)
            .expect("committed creature");
        assert_eq!(
            owner
                .execute_current(
                    &mut runtime,
                    stamp,
                    &mut states,
                    &catalog,
                    &source,
                    &proposal,
                    &mut world,
                    SemanticTimeMicros::from_micros(3),
                )
                .expect("retained composite replay"),
            first
        );
        assert_eq!(
            states.read_owned_player_state_test_snapshot(&runtime, proposal.target, world.session),
            Some(&committed)
        );
        assert_eq!(
            runtime
                .read_source_creature_health(npc, creature_key, maximum)
                .expect("same creature"),
            npc_after
        );
        runtime.retire_owner_cycle();
        assert_eq!(
            owner.execute_current(
                &mut runtime,
                stamp,
                &mut states,
                &catalog,
                &source,
                &proposal,
                &mut world,
                SemanticTimeMicros::from_micros(4),
            ),
            Err(AttackError::StaleOwner)
        );
    }
}

#[test]
fn monster_composed_bounds_recipients_in_the_cast_area_and_uses_actual_creature_response() {
    let (mut runtime, mut states, source, catalog, proposal, mut world, _, _, npc) =
        setup("aggressive_lava", 1, "fiery_heart", 1000);
    let at = runtime
        .read_actor_position(proposal.issuer)
        .expect("current caster")
        .position();
    let caster_maximum = *catalog
        .maximum
        .get(source.creature_key())
        .expect("source HP");
    for offset in 0..64 {
        runtime
            .admit_source_pinned_lab_creature(
                MovementLocalPosition {
                    x: at.x + 64 + offset,
                    y: at.y,
                    floor: at.floor,
                },
                source.creature_key(),
                i64::try_from(caster_maximum).expect("source HP fits owner"),
            )
            .expect("distant current creature");
    }
    assert!(
        runtime.current_live_creature_candidates(64).is_err(),
        "the former global guard refuses this Channel"
    );
    world.npc_primary = true;
    let adjusted = source.primary_source().expect("primary source").maximum + 1;
    world.creature_response = Some(adjusted);
    let stamp = runtime.issue_owner_work().expect("current work");
    let mut owner = ComposedOwner::default();
    let outcome = owner
        .execute_current(
            &mut runtime,
            stamp,
            &mut states,
            &catalog,
            &source,
            &proposal,
            &mut world,
            SemanticTimeMicros::from_micros(1),
        )
        .expect("only actual area recipients consume the cast budget");
    let raw = outcome.primary.as_ref().expect("primary source").requested;
    assert!(
        raw < adjusted,
        "source occurrence distinguishes raw and policy-adjusted damage"
    );
    assert_eq!(world.response_amounts, vec![raw]);
    let receipt = outcome
        .branches
        .iter()
        .find_map(|(branch, actor, result)| match result {
            Ok(BranchReceipt::Creature(receipt)) if *branch == 0 && *actor == npc => Some(receipt),
            _ => None,
        })
        .expect("actual creature primary receipt");
    assert_eq!(
        (receipt.health_before, receipt.health_after),
        (1000, 1000 - i64::from(adjusted))
    );
    let before_replay = world.response_amounts.clone();
    assert_eq!(
        owner
            .execute_current(
                &mut runtime,
                stamp,
                &mut states,
                &catalog,
                &source,
                &proposal,
                &mut world,
                SemanticTimeMicros::from_micros(2),
            )
            .expect("retained receipt"),
        outcome
    );
    assert_eq!(
        world.response_amounts, before_replay,
        "a replay cannot recalculate the target response"
    );
}

#[test]
fn incoming_order_composed_dodge_cancels_primary_and_player_callback_and_replays() {
    std::thread::Builder::new()
        .name("incoming-composed-dodge".into())
        .stack_size(64 << 20)
        .spawn(|| {
            let (mut runtime, mut states, source, catalog, proposal, mut world, fence, stamp, _) =
                setup_at(
                    "the_source_of_corruption",
                    1,
                    "the_souldespoiler",
                    10_000,
                    None,
                    10_000,
                );
            qualify_hazard_monster(
                &mut runtime,
                proposal.issuer,
                "oteryn:creature.the_source_of_corruption",
            );
            let character = crate::foundation::CharacterId::decode(world.session.as_bytes())
                .expect("character");
            runtime
                .bind_attacker_lease(
                    proposal.target,
                    world.session,
                    crate::foundation::CharacterLease::new(character, 1).expect("lease"),
                )
                .expect("principal");
            let before = states
                .read_owned_player_state_test_snapshot(&runtime, proposal.target, world.session)
                .expect("player")
                .clone();
            let mut owner = ComposedOwner::default();
            let result = states
                .with_source_charm_test(
                    &mut runtime,
                    proposal.issuer,
                    proposal.target,
                    world.session,
                    "dodge",
                    |runtime, vitals| {
                        owner.execute(
                            runtime,
                            &fence,
                            stamp,
                            vitals,
                            &catalog,
                            &source,
                            &proposal,
                            &mut world,
                            SemanticTimeMicros::from_micros(1),
                        )
                    },
                )
                .expect("composed source cast");
            assert!(
                result
                    .branches
                    .iter()
                    .any(|(_, actor, _)| *actor == proposal.target)
            );
            assert!(
                result
                    .branches
                    .iter()
                    .filter(|(_, actor, _)| *actor == proposal.target)
                    .all(|(_, _, receipt)| matches!(receipt, Ok(BranchReceipt::Zero)))
            );
            assert_eq!(
                states.read_owned_player_state_test_snapshot(
                    &runtime,
                    proposal.target,
                    world.session
                ),
                Some(&before)
            );
            let replay = states
                .with_source_charm_test(
                    &mut runtime,
                    proposal.issuer,
                    proposal.target,
                    world.session,
                    "parry",
                    |runtime, vitals| {
                        owner.execute(
                            runtime,
                            &fence,
                            stamp,
                            vitals,
                            &catalog,
                            &source,
                            &proposal,
                            &mut world,
                            SemanticTimeMicros::from_micros(2),
                        )
                    },
                )
                .expect("retained source occurrence");
            assert_eq!(result, replay);
            assert_eq!(
                states.read_owned_player_state_test_snapshot(
                    &runtime,
                    proposal.target,
                    world.session
                ),
                Some(&before)
            );
        })
        .expect("thread")
        .join()
        .expect("scenario");
}

#[test]
fn composed_ruse_preserves_the_raw_player_health_callback() -> Result<(), &'static str> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let (mut runtime, mut states, source, catalog, proposal, mut world, fence, stamp, _) =
                setup_at(
                    "the_source_of_corruption",
                    1,
                    "the_souldespoiler",
                    10_000,
                    None,
                    10_000,
                );
            qualify_hazard_monster(
                &mut runtime,
                proposal.issuer,
                "oteryn:creature.the_source_of_corruption",
            );
            let target = proposal.target;
            let session = world.session;
            let character = crate::foundation::CharacterId::decode(session.as_bytes())
                .map_err(|_| "character")?;
            runtime
                .bind_attacker_lease(
                    target,
                    session,
                    crate::foundation::CharacterLease::new(character, 1).map_err(|_| "lease")?,
                )
                .map_err(|_| "attacker lease")?;
            let mut state = states
                .read_owned_player_state_test_snapshot(&runtime, target, session)
                .ok_or("player")?
                .clone();
            let health = state.vitals().health;
            state.install_equipped_offence(
                oteryn_gameplay_combat_rules::resolution::equipped_offence::EquippedOffence {
                    ruse_basis_points: 10_000,
                    ..Default::default()
                },
            );
            assert!(
                states.replace_owned_player_state_test_fixture(&runtime, target, session, state)
            );
            let result = states
                .with_source_charm_test(
                    &mut runtime,
                    proposal.issuer,
                    target,
                    session,
                    "wound",
                    |runtime, vitals| {
                        ComposedOwner::default().execute(
                            runtime,
                            &fence,
                            stamp,
                            vitals,
                            &catalog,
                            &source,
                            &proposal,
                            &mut world,
                            SemanticTimeMicros::from_micros(1),
                        )
                    },
                )
                .map_err(|_| "composed cast")?;
            assert!(result.primary.ok_or("primary receipt")?.targets.iter().any(
                |(actor, outcome)| {
                    *actor == target && outcome.as_ref().is_ok_and(|hit| hit.damage.is_none())
                }
            ));
            let callback_damage = result
                .branches
                .iter()
                .find_map(|(_, actor, receipt)| match receipt {
                    Ok(BranchReceipt::PlayerDamage(hit)) if *actor == target => Some(hit.applied),
                    _ => None,
                })
                .ok_or("raw player callback receipt")?;
            assert!(callback_damage > 0);
            assert_eq!(
                states
                    .read_owned_player_state_test_snapshot(&runtime, target, session)
                    .ok_or("player after cast")?
                    .vitals()
                    .health,
                health - callback_damage,
            );
            Ok(())
        })
        .map_err(|_| "create scenario thread")?
        .join()
        .map_err(|_| "scenario thread panicked")?
}

#[test]
fn incoming_order_composed_callback_uses_whole_occurrence_and_source_armor_once() {
    std::thread::Builder::new()
        .name("incoming-composed-parry".into())
        .stack_size(64 << 20)
        .spawn(|| {
            use sha2::{Digest, Sha256};
            let (mut runtime, mut states, source, catalog, proposal, mut world, fence, stamp, _) =
                setup_at(
                    "the_source_of_corruption",
                    1,
                    "the_souldespoiler",
                    10_000,
                    None,
                    10_000,
                );
            qualify_hazard_monster(
                &mut runtime,
                proposal.issuer,
                "oteryn:creature.the_source_of_corruption",
            );
            let character = crate::foundation::CharacterId::decode(world.session.as_bytes())
                .expect("character");
            runtime
                .bind_attacker_lease(
                    proposal.target,
                    world.session,
                    crate::foundation::CharacterLease::new(character, 1).expect("lease"),
                )
                .expect("principal");
            let before = runtime.companion_snapshot(proposal.issuer).expect("source");
            let mut owner = ComposedOwner::default();
            let result = states
                .with_source_charm_test(
                    &mut runtime,
                    proposal.issuer,
                    proposal.target,
                    world.session,
                    "parry",
                    |runtime, vitals| {
                        owner.execute(
                            runtime,
                            &fence,
                            stamp,
                            vitals,
                            &catalog,
                            &source,
                            &proposal,
                            &mut world,
                            SemanticTimeMicros::from_micros(1),
                        )
                    },
                )
                .expect("composed source cast");
            let callback_damage: u32 = result
                .branches
                .iter()
                .filter(|(_, actor, _)| *actor == proposal.target)
                .filter_map(|(_, _, receipt)| match receipt {
                    Ok(BranchReceipt::PlayerDamage(receipt)) => Some(receipt.applied),
                    _ => None,
                })
                .sum();
            assert!(
                callback_damage > 0,
                "real source callback must contribute health damage"
            );
            // Resolve the pinned callback's original roll independently of the player receipt.
            let native: serde_json::Value =
                serde_json::from_str(SOURCE_BODIES).expect("native closure");
            let mut callback_original = 0u32;
            for (index, callback) in native["abilities"][&source.ability.key]["callbacks"]
                .as_array()
                .expect("callbacks")
                .iter()
                .enumerate()
            {
                if callback["heal"] == false && callback["filter"]["kind"] == "Players" {
                    let text = format!(
                        "{}:callback:{index}:{}",
                        proposal.occurrence.id().as_str(),
                        hex(&proposal.target.placement_identity())
                    );
                    let digest = Sha256::new()
                        .chain_update(proposal.occurrence.id().as_str().as_bytes())
                        .chain_update(text.as_bytes())
                        .finalize();
                    let mut identity = [0; 16];
                    identity.copy_from_slice(&digest[..16]);
                    let draw = oteryn_simulation_determinism::deterministic_decision_u64(
                        &oteryn_simulation_determinism::GameplayDecisionRoot::from_bytes([1; 32]),
                        oteryn_simulation_determinism::DecisionOccurrenceId::from_bytes(identity),
                        "source_callback_health",
                        index as u64,
                    )
                    .expect("native draw");
                    callback_original +=
                        u32::try_from(oteryn_gameplay_domain::domain::uniform_draw::uniform_draw(
                            draw,
                            callback["minimum"].as_i64().expect("minimum"),
                            callback["maximum"].as_i64().expect("maximum"),
                        ))
                        .expect("native magnitude");
                }
            }
            assert!(
                callback_original == callback_damage,
                "untyped callback raw {callback_original}, player receipt {callback_damage}"
            );
            let primary = source.primary_source().expect("primary source");
            let facts = world
                .combat(
                    &runtime,
                    proposal.issuer,
                    proposal.target,
                    world.session,
                    primary.element.as_deref(),
                    stamp,
                )
                .expect("current target facts");
            let multiplier = crate::creature_auto_attack::monster_reference_level_damage_multiplier(
                primary.reference_level,
                &primary.reference_level_overrides,
                before.position,
                &facts.attack,
            );
            let original = u32::try_from(
                u64::from(result.primary.as_ref().expect("primary").requested)
                    * u64::from(multiplier)
                    / u64::from(crate::creature_auto_attack::DAMAGE_MULTIPLIER_SCALE),
            )
            .expect("source reference scaling")
            .checked_add(callback_original)
            .expect("health sum");
            let text = format!(
                "{}:target:{}",
                proposal.occurrence.id().as_str(),
                hex(&proposal.target.placement_identity())
            );
            let digest = Sha256::new()
                .chain_update(b"oteryn.charm.source.v1")
                .chain_update(text.as_bytes())
                .finalize();
            let mut identity = [0; 16];
            identity.copy_from_slice(&digest[..16]);
            let draw = oteryn_simulation_determinism::deterministic_decision_u64(
                &oteryn_simulation_determinism::GameplayDecisionRoot::from_bytes(
                    runtime.content_pin().server_artifact_digest(),
                ),
                oteryn_simulation_determinism::DecisionOccurrenceId::from_bytes(identity),
                "charm.parry-armor",
                0,
            )
            .expect("armor draw");
            let expected = oteryn_gameplay_combat_rules::resolution::player_armor_mitigated(
                oteryn_gameplay_combat_rules::attack::AttackConstants::checked_in()
                    .expect("constants"),
                original,
                before.state.policy.armor.expect("source armor"),
                draw,
            );
            let after = runtime
                .companion_snapshot(proposal.issuer)
                .expect("source")
                .health;
            assert_eq!(
                before.health - after,
                i64::from(expected),
                "one Parry on the whole original health occurrence, with source armor once"
            );
        })
        .expect("thread")
        .join()
        .expect("scenario");
}
