#![allow(clippy::expect_used)]
use crate::ai_think::{
    ThinkSequenceTracker,
    profile_schedule::{AttackTarget, ProfileScheduleState},
};
use crate::content::{
    ProjectReferenceRecord, ProjectV2AbilityEffect, ProjectV2AuthoringProfile,
    ProjectV2AuthoringProfileData as Data, ProjectV2DefinitionRef as Ref, ProjectV2Family,
};
use crate::creature_auto_attack::ProfileAbilityProposal;
use crate::creature_auto_attack::{AttackError, AttackFacts, CurrentConditionPolicy};
use crate::creature_damage_spell::*;
use crate::foundation::MovementLocalPosition;
use crate::foundation::owner_timer::SemanticTimeMicros;
use crate::foundation::{
    ChannelRuntimeV1, ExactActorRef, GameSessionId, RuntimeWorkStamp, ScopeRuntimeFence,
};
use crate::gameplay_transport::actor_spell::{ChannelSpellStates, tests::FACTS};
use crate::player_lethal::PlayerLethalVitals;
use oteryn_gameplay_content::content::creature_attack_geometry::Facing;
use oteryn_simulation_determinism::{DecisionOccurrenceId, GameplayDecisionRoot};
#[derive(Clone)]
struct CurrentWorld {
    facts: SpellCombatFacts,
    missing: bool,
    blocked: bool,
    facing: Option<Facing>,
    extra: Vec<(ExactActorRef, GameSessionId, u32)>,
    invisible: std::collections::BTreeSet<[u8; 16]>,
    levels: std::collections::BTreeMap<[u8; 16], u32>,
    party_area: Option<crate::content::ProjectV2ReferenceLevelOverride>,
    party_members: Vec<ExactActorRef>,
}
impl SpellWorldReader for CurrentWorld {
    fn current_players(
        &mut self,
        r: &ChannelRuntimeV1,
        _: RuntimeWorkStamp,
    ) -> Option<Vec<(ExactActorRef, GameSessionId)>> {
        r.player_control_facts(self.facts.attack.target, self.facts.attack.session)
            .ok()?;
        let mut result = vec![(self.facts.attack.target, self.facts.attack.session)];
        for (a, s, _) in &self.extra {
            r.player_control_facts(*a, *s).ok()?;
            result.push((*a, *s));
        }
        Some(result)
    }
    fn current_facing(
        &mut self,
        _: &ChannelRuntimeV1,
        _: ExactActorRef,
        _: RuntimeWorkStamp,
    ) -> Option<Facing> {
        self.facing
    }
    fn tile_allowed(
        &mut self,
        _: &ChannelRuntimeV1,
        _: ExactActorRef,
        _: i32,
        _: i32,
        _: i16,
        _: RuntimeWorkStamp,
    ) -> Option<bool> {
        (!self.missing).then_some(!self.blocked)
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
        r.read_actor_position(i).ok()?;
        r.player_control_facts(t, s).ok()?;
        if self.missing || self.facts.attack.issuer != i {
            return None;
        }
        let mut facts = self.facts.clone();
        if self.facts.attack.target != t || self.facts.attack.session != s {
            let (_, _, m) = self
                .extra
                .iter()
                .find(|(a, session, _)| *a == t && *session == s)?;
            facts.attack.target = t;
            facts.attack.session = s;
            facts.multiplier_ppm = *m;
        }
        facts.attack.visible &= !self.invisible.contains(&t.placement_identity());
        if let Some(level) = self.levels.get(&t.placement_identity()) {
            facts.attack.player_level = *level;
        }
        facts.attack.reference_level_party_lowest = self.party_area.as_ref().and_then(|area| {
            self.party_members
                .contains(&t)
                .then(|| {
                    self.party_members
                        .iter()
                        .filter_map(|member| {
                            let position = r.read_actor_position(*member).ok()?.position();
                            crate::creature_auto_attack::reference_level_area_contains(
                                area, position,
                            )
                            .then(|| self.levels.get(&member.placement_identity()).copied())
                            .flatten()
                        })
                        .min()
                })
                .flatten()
        });
        Some(facts)
    }
}

fn test_uuid(tag: u8) -> [u8; 16] {
    [
        0x01, 0x90, 0, 0, 0, tag, 0x70, 0, 0x80, 0, 0, 0, 0, 0, 0, tag,
    ]
}
fn runtime_three_slots() -> (ChannelRuntimeV1, ExactActorRef, GameSessionId) {
    use {
        crate::foundation::{ChannelId, NodeId, WorldId},
        oteryn_gameplay_content::content::channel_content_pin::ChannelContentPin,
    };
    let w = WorldId::decode(&test_uuid(0x60)).expect("qualified fixture");
    let mut r = ChannelRuntimeV1::from_committed_assignment(
        w,
        ChannelId::decode(&test_uuid(0x61)).expect("qualified fixture"),
        NodeId::decode(&test_uuid(0x62)).expect("qualified fixture"),
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        3,
        ChannelContentPin::test(w),
    )
    .expect("qualified fixture");
    let s = GameSessionId::decode(&test_uuid(0x71)).expect("qualified fixture");
    let reservation = r.reserve_fresh_session(s).expect("qualified fixture");
    let a = r
        .commit_fresh_session(reservation)
        .expect("qualified fixture");
    (r, a, s)
}
fn native() -> (Vec<ProjectReferenceRecord>, Vec<ProjectV2AuthoringProfile>) {
    let v: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../apps/game-server/src/creature_auto_attack_test_data.json"
    )))
    .expect("qualified fixture");
    (
        serde_json::from_value(v["records"].clone()).expect("qualified fixture"),
        serde_json::from_value(v["authoring_profiles"].clone()).expect("qualified fixture"),
    )
}
fn setup() -> (
    ChannelRuntimeV1,
    ChannelSpellStates,
    SpellSource,
    ProfileAbilityProposal,
    CurrentWorld,
    ScopeRuntimeFence,
    RuntimeWorkStamp,
) {
    setup_named("1st_mate_ratticus", 1)
}

#[test]
fn w05d_undefined_source_spell_retains_its_native_element() {
    let (records, mut profiles) = native();
    for profile in &mut profiles {
        if let Data::Effect(effect) = &mut profile.data {
            effect.damage_type = "undefined".into();
        }
    }
    let creature = Ref {
        family: ProjectV2Family::Creature,
        key: "oteryn:creature.1st_mate_ratticus".into(),
        revision: "definition-r1".into(),
    };
    let source = SpellSource::from_native(&creature, 1, &records, &profiles, [1; 32])
        .expect("Undefined is an actual source damage family");
    assert_eq!(source.element(), Some("undefined"));
}

fn setup_named(
    name: &str,
    index: usize,
) -> (
    ChannelRuntimeV1,
    ChannelSpellStates,
    SpellSource,
    ProfileAbilityProposal,
    CurrentWorld,
    ScopeRuntimeFence,
    RuntimeWorkStamp,
) {
    setup_named_at(
        name,
        index,
        MovementLocalPosition {
            x: 100,
            y: 100,
            floor: 7,
        },
    )
}

fn setup_named_at(
    name: &str,
    index: usize,
    at: MovementLocalPosition,
) -> (
    ChannelRuntimeV1,
    ChannelSpellStates,
    SpellSource,
    ProfileAbilityProposal,
    CurrentWorld,
    ScopeRuntimeFence,
    RuntimeWorkStamp,
) {
    let (mut r, t, s) = runtime_three_slots();
    r.initialize_source_pinned_lab_player_position(t, s, at)
        .expect("qualified fixture");
    let (records, profiles) = if matches!(
        name,
        "radiant_acolyte"
            | "radiant_paragon"
            | "radiant_templar"
            | "phosphorus_final"
            | "cake_golem"
    ) {
        let document: crate::content::native_gameplay::CreatureProfilesDocument =
            serde_json::from_slice(include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../content/creatures/definitions/spell-native-profiles.json"
            )))
            .expect("actual native profiles");
        let definitions = document
            .records
            .into_iter()
            .find(|record| record.profile.target.key == format!("oteryn:creature.{name}"))
            .and_then(|record| record.attack_definitions)
            .expect("actual Summer closure");
        (definitions.records, definitions.profiles)
    } else if name == "bony_sea_devil" {
        let packet = native_windup_packet();
        (
            serde_json::from_value(packet["records"].clone()).expect("qualified fixture"),
            serde_json::from_value(packet["authoring_profiles"].clone())
                .expect("qualified fixture"),
        )
    } else if matches!(
        name,
        "barbarian_brutetamer" | "demon_outcast" | "werewolf" | "warlock" | "undead_dragon"
    ) {
        let packet = native_variant_packet();
        (
            serde_json::from_value(packet["records"].clone()).expect("qualified fixture"),
            serde_json::from_value(packet["authoring_profiles"].clone())
                .expect("qualified fixture"),
        )
    } else if matches!(name, "blue_djinn" | "green_djinn") {
        let packet:serde_json::Value=serde_json::from_str(include_str!(concat!(env!("CARGO_MANIFEST_DIR"),"/../../../docs/agents/evidence/monster-full-mechanics-20261004/lanes/conditions/remaining-source-families/dispel/native-fixture.json"))).expect("qualified fixture");
        (
            serde_json::from_value(packet["records"].clone()).expect("qualified fixture"),
            serde_json::from_value(packet["authoring_profiles"].clone())
                .expect("qualified fixture"),
        )
    } else {
        native()
    };
    let cref = Ref {
        family: ProjectV2Family::Creature,
        key: format!("oteryn:creature.{name}"),
        revision: "definition-r1".into(),
    };
    let health = profiles
        .iter()
        .find_map(|p| match &p.data {
            Data::Creature(c) if p.target == cref => c.health,
            _ => None,
        })
        .expect("qualified fixture");
    let issuer = r
        .admit_source_pinned_lab_creature(
            MovementLocalPosition { x: at.x + 1, ..at },
            &cref.key,
            health as i64,
        )
        .expect("qualified fixture");
    let source = SpellSource::from_native(
        &cref,
        index,
        &records,
        &profiles,
        r.content_pin().server_artifact_digest(),
    )
    .expect("qualified fixture");
    let abilities = profiles
        .iter()
        .filter_map(|p| match &p.data {
            Data::Ability(a) => Some((p.target.clone(), a.clone())),
            _ => None,
        })
        .collect();
    let behavior = profiles
        .iter()
        .find_map(|p| match &p.data {
            Data::Behavior(b) if p.target.key == format!("oteryn:behavior.creature.{name}") => {
                Some(b)
            }
            _ => None,
        })
        .expect("qualified fixture");
    let root = GameplayDecisionRoot::from_bytes(r.content_pin().server_artifact_digest());
    let revisions = crate::ability::RevisionSet::new(
        "rules-r1",
        "content-r1",
        "policy-r1",
        "definition-r1",
        "sim-r1",
    )
    .expect("qualified fixture");
    let mut schedule = ProfileScheduleState::new(issuer);
    let mut tracker = ThinkSequenceTracker::new();
    let mut found = None;
    for _ in 0..256 {
        let occurrence = tracker.next_occurrence(issuer);
        let summon_facts = behavior.summons.as_ref().map(|summons| {
            crate::ai_think::profile_schedule::MonsterSummonFacts {
                occurrence,
                is_summon: r
                    .native_summon_role(issuer)
                    .expect("qualified fixture")
                    .is_some(),
                target_with_path: None,
                total_count: r.native_summon_count(issuer, None),
                entry_counts: summons
                    .entries
                    .iter()
                    .map(
                        |entry| crate::ai_think::profile_schedule::ObservedSummonCount {
                            creature: entry.creature.clone(),
                            count: r.native_summon_count(issuer, Some(&entry.creature.key)),
                        },
                    )
                    .collect(),
            }
        });
        let plan = schedule
            .prepare_with_summons(
                crate::ai_think::profile_schedule::ProfileScheduleInput {
                    occurrence,
                    behavior,
                    abilities: &abilities,
                    target: Some(AttackTarget {
                        actor: t,
                        same_floor_distance: Some(1),
                    }),
                    revisions: &revisions,
                    root: &root,
                },
                summon_facts.as_ref(),
            )
            .expect("native source schedule with independently current carrier summon counts");
        if let Some(p) = plan
            .proposals
            .into_iter()
            .find(|p| p.ability == source.ability)
        {
            found = Some(p);
            break;
        }
    }
    let proposal = found.expect("actual source chance/timing eventually prepares native spell");
    let mut states = ChannelSpellStates::default();
    states
        .initialize(
            &r,
            t,
            s,
            FACTS,
            (0, 0),
            oteryn_simulation_determinism::SemanticTimeMicros::from_micros(0),
        )
        .expect("qualified fixture");
    let facts = SpellCombatFacts {
        attack: AttackFacts {
            issuer,
            target: t,
            session: s,
            revision: 1,
            visible: true,
            issuer_pz: false,
            target_pz: false,
            issuer_protected: false,
            target_protected: false,
            defense: 0,
            armor: 0,
            player_level: 1,
            reference_level_party_lowest: None,
        },
        multiplier_ppm: 1_000_000,
        equipment_protection: None,
        immune: false,
        condition_policy: None,
    };
    let b = r.binding();
    let (fence, stamp) =
        crate::foundation::crystal_timer_fixture(b.runtime_scope(), b.scope_generation())
            .expect("qualified fixture");
    (
        r,
        states,
        source,
        proposal,
        CurrentWorld {
            facts,
            missing: false,
            blocked: false,
            facing: None,
            extra: vec![],
            invisible: Default::default(),
            levels: Default::default(),
            party_area: None,
            party_members: vec![],
        },
        fence,
        stamp,
    )
}

#[test]
fn composed_readonly_preflight_defers_actual_hp_and_rejects_missing_policy() {
    let (mut r, mut states, source, p, mut world, _, stamp) = setup();
    let owner = DamageSpellOwner::default();
    let prepared = owner
        .prepare_target(
            &r,
            &source,
            &p,
            &mut world,
            stamp,
            None,
            SemanticTimeMicros::from_micros(0),
        )
        .expect("qualified fixture");
    assert!(!prepared.targets.is_empty());
    // A real one-point owner probe proves no primary HP was committed during preparation.
    assert_eq!(
        states
            .apply_attack_damage(
                &mut r,
                p.target,
                world.facts.attack.session,
                1,
                "preflight-health-probe",
                crate::foundation::owner_timer::OwnerClock::now(
                    &crate::foundation::owner_timer::VirtualOwnerClock::new(
                        crate::foundation::owner_timer::SemanticTimeMicros::from_micros(0)
                    )
                )
            )
            .expect("qualified fixture")
            .health_after,
        184
    );
    world.missing = true;
    assert!(matches!(
        owner.prepare_target(
            &r,
            &source,
            &p,
            &mut world,
            stamp,
            None,
            SemanticTimeMicros::from_micros(0)
        ),
        Err(AttackError::MissingCombatFacts)
    ));
    assert_eq!(
        states
            .apply_attack_damage(
                &mut r,
                p.target,
                world.facts.attack.session,
                1,
                "preflight-second-probe",
                crate::foundation::owner_timer::OwnerClock::now(
                    &crate::foundation::owner_timer::VirtualOwnerClock::new(
                        crate::foundation::owner_timer::SemanticTimeMicros::from_micros(0)
                    )
                )
            )
            .expect("qualified fixture")
            .health_after,
        183
    );
}
fn native_windup_packet() -> serde_json::Value {
    serde_json::from_str(include_str!(concat!(env!("CARGO_MANIFEST_DIR"),"/../../../docs/agents/evidence/monster-full-mechanics-20261004/lanes/conditions/remaining-source-families/windup/native-fixture.json"))).expect("qualified fixture")
}
fn windup_setup() -> (
    ChannelRuntimeV1,
    ChannelSpellStates,
    SpellSource,
    ProfileAbilityProposal,
    CurrentWorld,
    ScopeRuntimeFence,
    RuntimeWorkStamp,
) {
    let packet = native_windup_packet();
    let index = packet["cases"]
        .as_array()
        .expect("qualified fixture")
        .iter()
        .find(|c| c["creature"]["key"] == "oteryn:creature.bony_sea_devil")
        .expect("qualified fixture")["entry"]
        .as_u64()
        .expect("qualified fixture") as usize;
    let mut setup = setup_named("bony_sea_devil", index);
    setup.4.facts.condition_policy = Some(CurrentConditionPolicy {
        immunities: vec![],
        base_speed: 180,
    });
    setup
}
#[test]
fn native_all6_delayed_fear_sources_lower_without_immediate_condition() {
    let packet = native_windup_packet();
    let records: Vec<ProjectReferenceRecord> =
        serde_json::from_value(packet["records"].clone()).expect("qualified fixture");
    let profiles: Vec<ProjectV2AuthoringProfile> =
        serde_json::from_value(packet["authoring_profiles"].clone()).expect("qualified fixture");
    for case in packet["cases"].as_array().expect("qualified fixture") {
        let creature: Ref =
            serde_json::from_value(case["creature"].clone()).expect("qualified fixture");
        let source = SpellSource::from_native(
            &creature,
            case["entry"].as_u64().expect("qualified fixture") as usize,
            &records,
            &profiles,
            [1; 32],
        )
        .expect("qualified fixture");
        assert_eq!(
            source
                .windup
                .as_ref()
                .expect("qualified fixture")
                .windup
                .as_ref()
                .expect("qualified fixture")
                .delay_ms,
            2000
        );
        assert_eq!(source.conditions.len(), 1);
    }
}
#[test]
fn native_delayed_fear_exact2000ms_real_store_scope_and_single_due_replay() {
    let (mut r, mut v, s, p, mut w, mut f, stamp) = windup_setup();
    let session = w.facts.attack.session;
    let before = v
        .read_owned_player_state_test_snapshot(&r, p.target, session)
        .expect("qualified fixture")
        .clone();
    let mut owner = DamageSpellOwner::default();
    let now = SemanticTimeMicros::from_micros(2_000_000);
    let start = owner
        .execute(&mut r, &f, stamp, &mut v, &s, &p, &mut w, now)
        .expect("qualified fixture");
    assert_eq!(
        start
            .delayed_cast
            .as_ref()
            .expect("qualified fixture")
            .due
            .get(),
        4_000_000
    );
    assert!(start.targets.is_empty());
    assert!(start.presentation.is_some());
    assert!(v.native_condition_movement_allowed(
        &r,
        p.target,
        w.facts.attack.session,
        oteryn_simulation_determinism::SemanticTimeMicros::from_micros(2_000_000)
    ));
    assert_eq!(
        owner
            .execute(
                &mut r,
                &f,
                stamp,
                &mut v,
                &s,
                &p,
                &mut w,
                SemanticTimeMicros::from_micros(3_000_000)
            )
            .expect("qualified fixture"),
        start
    );
    assert_eq!(
        owner
            .delayed
            .as_ref()
            .expect("qualified fixture")
            .pending_len(),
        1
    );
    let clock = crate::foundation::owner_timer::VirtualOwnerClock::new(
        SemanticTimeMicros::from_micros(3_999_999),
    );
    assert!(
        owner
            .run_windup_due(&mut r, &mut f, &mut v, &mut w, &clock)
            .expect("qualified fixture")
            .is_empty()
    );
    assert!(v.native_condition_movement_allowed(
        &r,
        p.target,
        w.facts.attack.session,
        oteryn_simulation_determinism::SemanticTimeMicros::from_micros(3_999_999)
    ));
    clock.advance(1);
    let fired = owner
        .run_windup_due(&mut r, &mut f, &mut v, &mut w, &clock)
        .expect("qualified fixture");
    assert_eq!(fired.len(), 1);
    let hit = fired[0].1.as_ref().expect("qualified fixture");
    assert!(hit.delayed_cast.is_none());
    assert!(
        hit.targets[0]
            .1
            .as_ref()
            .expect("qualified fixture")
            .condition_only_applied
    );
    assert!(!v.native_condition_movement_allowed(
        &r,
        p.target,
        w.facts.attack.session,
        oteryn_simulation_determinism::SemanticTimeMicros::from_micros(4_000_000)
    ));
    let committed = v
        .read_owned_player_state_test_snapshot(&r, p.target, session)
        .expect("qualified fixture")
        .clone();
    assert_eq!(committed.vitals(), before.vitals());
    assert_eq!(committed.revision(), before.revision() + 1);
    assert!(
        owner
            .run_windup_due(&mut r, &mut f, &mut v, &mut w, &clock)
            .expect("qualified fixture")
            .is_empty()
    );
    assert_eq!(
        owner
            .delayed
            .as_ref()
            .expect("qualified fixture")
            .pending_len(),
        0
    );
    assert!(v.native_condition_movement_allowed(
        &r,
        p.target,
        w.facts.attack.session,
        oteryn_simulation_determinism::SemanticTimeMicros::from_micros(7_000_000)
    ));
    assert_eq!(
        v.read_owned_player_state_test_snapshot(&r, p.target, session)
            .expect("qualified fixture"),
        &committed
    );
}
#[test]
fn native_delayed_fear_current_pz_missing_facts_and_source_death_never_install() {
    for mode in 0..3 {
        let (mut r, mut v, s, p, mut w, mut f, stamp) = windup_setup();
        let mut owner = DamageSpellOwner::default();
        owner
            .execute(
                &mut r,
                &f,
                stamp,
                &mut v,
                &s,
                &p,
                &mut w,
                SemanticTimeMicros::from_micros(2_000_000),
            )
            .expect("qualified fixture");
        match mode {
            0 => w.facts.attack.target_pz = true,
            1 => w.missing = true,
            _ => {
                r.remove_test_actor(p.issuer).expect("qualified fixture");
            }
        }
        let clock = crate::foundation::owner_timer::VirtualOwnerClock::new(
            SemanticTimeMicros::from_micros(4_000_000),
        );
        let fired = owner
            .run_windup_due(&mut r, &mut f, &mut v, &mut w, &clock)
            .expect("qualified fixture");
        assert_eq!(fired.len(), 1);
        match mode {
            0 => assert!(
                fired[0]
                    .1
                    .as_ref()
                    .expect("qualified fixture")
                    .targets
                    .is_empty()
            ),
            1 => assert_eq!(fired[0].1, Err(AttackError::MissingCombatFacts)),
            _ => assert_eq!(fired[0].1, Err(AttackError::StaleIssuer)),
        };
        assert!(v.native_condition_movement_allowed(
            &r,
            p.target,
            w.facts.attack.session,
            oteryn_simulation_determinism::SemanticTimeMicros::from_micros(4_000_000)
        ));
        assert_eq!(
            owner
                .delayed
                .as_ref()
                .expect("qualified fixture")
                .pending_len(),
            0
        );
        assert!(
            owner
                .run_windup_due(&mut r, &mut f, &mut v, &mut w, &clock)
                .expect("qualified fixture")
                .is_empty()
        );
    }
}
#[test]
fn native_delayed_fear_overflow_pending_cap_and_retired_scope_are_explicit() {
    let (mut r, mut v, s, p, mut w, mut f, stamp) = windup_setup();
    let mut owner = DamageSpellOwner::default();
    assert_eq!(
        owner.execute(
            &mut r,
            &f,
            stamp,
            &mut v,
            &s,
            &p,
            &mut w,
            SemanticTimeMicros::from_micros(u64::MAX - 1)
        ),
        Err(AttackError::NumericOverflow)
    );
    assert!(owner.delayed.is_none());
    let mut owner = DamageSpellOwner::default();
    owner
        .execute(
            &mut r,
            &f,
            stamp,
            &mut v,
            &s,
            &p,
            &mut w,
            SemanticTimeMicros::from_micros(2_000_000),
        )
        .expect("qualified fixture");
    let queued = owner
        .delayed
        .as_ref()
        .expect("qualified fixture")
        .pending_len();
    // Adversarial owner admission probe of the private cap; no fabricated think or wire grant.
    assert_eq!(
        owner.delayed.as_mut().expect("qualified fixture").schedule(
            &r,
            &f,
            stamp,
            &s,
            &p,
            w.facts.attack.session,
            SemanticTimeMicros::from_micros(3_000_000),
            SemanticTimeMicros::from_micros(5_000_000)
        ),
        Err(AttackError::LedgerFull)
    );
    assert_eq!(
        owner
            .delayed
            .as_ref()
            .expect("qualified fixture")
            .pending_len(),
        queued
    );
    f.apply_external_grant(
        crate::foundation::ScopeOwnershipGeneration::new(2).expect("qualified fixture"),
    )
    .expect("qualified fixture");
    let clock = crate::foundation::owner_timer::VirtualOwnerClock::new(
        SemanticTimeMicros::from_micros(4_000_000),
    );
    assert!(matches!(
        owner.run_windup_due(&mut r, &mut f, &mut v, &mut w, &clock),
        Err(AttackError::StaleOwner)
    ));
    assert_eq!(
        owner
            .delayed
            .as_ref()
            .expect("qualified fixture")
            .pending_len(),
        queued
    );
    assert!(v.native_condition_movement_allowed(
        &r,
        p.target,
        w.facts.attack.session,
        oteryn_simulation_determinism::SemanticTimeMicros::from_micros(4_000_000)
    ));
}

fn native_variant_packet() -> serde_json::Value {
    serde_json::from_str(include_str!(concat!(env!("CARGO_MANIFEST_DIR"),"/../../../docs/agents/evidence/monster-full-mechanics-20261004/lanes/conditions/remaining-source-families/variants/native-fixture.json"))).expect("qualified fixture")
}
#[test]
fn native_all42_parent_variants_have_exact_child_membership_without_creature_aliases() {
    let packet = native_variant_packet();
    let records: Vec<ProjectReferenceRecord> =
        serde_json::from_value(packet["records"].clone()).expect("qualified fixture");
    let profiles: Vec<ProjectV2AuthoringProfile> =
        serde_json::from_value(packet["authoring_profiles"].clone()).expect("qualified fixture");
    for case in packet["cases"].as_array().expect("qualified fixture") {
        let creature: Ref =
            serde_json::from_value(case["creature"].clone()).expect("qualified fixture");
        let source = SpellSource::from_native(
            &creature,
            case["entry"].as_u64().expect("qualified fixture") as usize,
            &records,
            &profiles,
            [1; 32],
        )
        .expect("qualified fixture");
        assert_eq!(
            source.variants.len(),
            case["children"]
                .as_array()
                .expect("qualified fixture")
                .len()
        );
        for (index, branch) in source.variants.iter().enumerate() {
            match branch {
                Ok(b) => {
                    assert_eq!(b.ability, source.ability);
                    assert_eq!(
                        b.variant_child.as_ref().expect("qualified fixture").key,
                        format!("{}.variant-{}", source.ability.key, index + 1)
                    );
                }
                Err(e) => assert_eq!(*e, AttackError::UnsupportedShape),
            }
        }
    }
}
#[test]
fn native_skill_variant_once_per_parent_cast_real_owner_and_replay_no_fake_damage() {
    let packet = native_variant_packet();
    let cases = packet["cases"].as_array().expect("qualified fixture");
    for name in [
        "barbarian_brutetamer",
        "demon_outcast",
        "werewolf",
        "warlock",
    ] {
        let case = cases
            .iter()
            .find(|c| c["creature"]["key"] == format!("oteryn:creature.{name}"))
            .expect("qualified fixture");
        let index = case["entry"].as_u64().expect("qualified fixture") as usize;
        let (mut r, mut v, s, p, mut w, f, stamp) = setup_named(name, index);
        w.facing = Some(Facing::West);
        w.facts.condition_policy = Some(CurrentConditionPolicy {
            immunities: vec![],
            base_speed: 180,
        });
        let mut owner = DamageSpellOwner::default();
        let hit = owner
            .execute(
                &mut r,
                &f,
                stamp,
                &mut v,
                &s,
                &p,
                &mut w,
                SemanticTimeMicros::from_micros(2_000_000),
            )
            .expect("qualified fixture");
        let selected = hit.source_variant.as_ref().expect("qualified fixture");
        assert!(selected.index < s.variants.len());
        assert_eq!(selected.parent, p.ability);
        assert_eq!(
            selected.child.key,
            format!("{}.variant-{}", p.ability.key, selected.index + 1)
        );
        assert_eq!(hit.targets.len(), 1);
        assert!(
            hit.targets[0]
                .1
                .as_ref()
                .expect("qualified fixture")
                .condition_only_applied
        );
        assert!(
            hit.targets[0]
                .1
                .as_ref()
                .expect("qualified fixture")
                .damage
                .is_none()
        );
        assert_eq!(
            owner
                .execute(
                    &mut r,
                    &f,
                    stamp,
                    &mut v,
                    &s,
                    &p,
                    &mut w,
                    SemanticTimeMicros::from_micros(9_000_000)
                )
                .expect("qualified fixture"),
            hit
        );
        assert_eq!(
            v.apply_attack_damage(
                &mut r,
                p.target,
                w.facts.attack.session,
                1,
                "variant-no-hp-probe",
                crate::foundation::owner_timer::SemanticTimeMicros::from_micros(9_000_000)
            )
            .expect("qualified fixture")
            .health_after,
            184
        );
    }
}

fn move_existing_player_through_native_owner_to_curse_cone(
    r: &mut ChannelRuntimeV1,
    actor: ExactActorRef,
) {
    use crate::content::static_cell_engine::{
        EngineeringCollisionClaim, EngineeringStaticCellClaim, EngineeringStaticCellIndex,
        EngineeringStaticCellScope,
    };
    use crate::content::{
        CollisionClass, ContentLockBinding, ContentLockEntry, CoordinateFrameRef, LogicalCell,
        MapRevisionRef, ProductionAtom, ProductionKey, Sha256HexDigest,
    };
    use crate::movement::{
        CardinalStep, MovementEngineeringSelection, MovementOwnerTurn, MovementTurnOutcome,
    };
    let scope = EngineeringStaticCellScope {
        world_id: r
            .read_actor_position(actor)
            .expect("qualified fixture")
            .world_id(),
        coordinate_frame: CoordinateFrameRef::new("movement-engineering-frame")
            .expect("qualified fixture"),
        map_revision: MapRevisionRef::new("movement-engineering-map").expect("qualified fixture"),
        generation_digest: [7; 32],
        content_lock: ContentLockBinding {
            revision_digest_token: ProductionAtom::new("lock", "movement-engineering-lock")
                .expect("qualified fixture"),
            entries: vec![ContentLockEntry::exact(
                ProductionKey::new("engineering:variant-curse").expect("qualified fixture"),
                ProductionAtom::new("revision", "variant-curse-r1").expect("qualified fixture"),
                Sha256HexDigest::new(&"a".repeat(64)).expect("qualified fixture"),
            )],
        },
    };
    // Explicit local map claims, not a live/Global map authority. Every relocation below
    // commits through the actual existing four-cardinal movement owner and current carrier.
    for direction in [
        CardinalStep::North,
        CardinalStep::North,
        CardinalStep::North,
        CardinalStep::North,
        CardinalStep::North,
        CardinalStep::East,
    ] {
        let expected = r.read_actor_position(actor).expect("qualified fixture");
        let selected = MovementEngineeringSelection {
            owner_context: expected.context(),
            content_scope: &scope,
        };
        let p = expected.position();
        let cell = match direction {
            CardinalStep::North => LogicalCell {
                x: p.x,
                y: p.y - 1,
                z: i32::from(p.floor),
            },
            CardinalStep::East => LogicalCell {
                x: p.x + 1,
                y: p.y,
                z: i32::from(p.floor),
            },
            _ => unreachable!("explicit North/East source-fixture route"),
        };
        // One exact destination claim per owner turn stays below existing native cap4.
        let index = EngineeringStaticCellIndex::from_claims(vec![EngineeringStaticCellClaim {
            scope: scope.clone(),
            cell,
            collision: EngineeringCollisionClaim::Qualified(CollisionClass::Walkable),
        }])
        .expect("qualified fixture");
        let result = MovementOwnerTurn::begin(r, std::num::NonZeroUsize::MIN)
            .try_step(actor, expected, &selected, &index, direction);
        assert!(
            matches!(result, Ok(MovementTurnOutcome::Applied(_))),
            "native source-fixture relocation refused: {result:?}"
        );
    }
    assert_eq!(
        r.read_actor_position(actor)
            .expect("qualified fixture")
            .position(),
        MovementLocalPosition {
            x: 101,
            y: 95,
            floor: 7
        }
    );
}

#[test]
fn native_curse_variant_one_choice_shared_across_real_player_roster_and_retry() {
    let packet = native_variant_packet();
    let case = packet["cases"]
        .as_array()
        .expect("qualified fixture")
        .iter()
        .find(|c| c["creature"]["key"] == "oteryn:creature.undead_dragon")
        .expect("qualified fixture");
    let (mut r, mut v, s, p, mut w, f, stamp) = setup_named(
        "undead_dragon",
        case["entry"].as_u64().expect("qualified fixture") as usize,
    );
    w.facing = Some(Facing::North);
    w.facts.condition_policy = Some(CurrentConditionPolicy {
        immunities: vec![],
        base_speed: 180,
    });
    move_existing_player_through_native_owner_to_curse_cone(&mut r, p.target);
    let session = GameSessionId::decode(&test_uuid(0x75)).expect("qualified fixture");
    let reservation = r.reserve_fresh_session(session).expect("qualified fixture");
    let second = r
        .commit_fresh_session(reservation)
        .expect("qualified fixture");
    r.initialize_source_pinned_lab_player_position(
        second,
        session,
        MovementLocalPosition {
            x: 102,
            y: 95,
            floor: 7,
        },
    )
    .expect("qualified fixture");
    v.initialize(
        &r,
        second,
        session,
        FACTS,
        (0, 0),
        oteryn_simulation_determinism::SemanticTimeMicros::from_micros(0),
    )
    .expect("qualified fixture");
    w.extra.push((second, session, 1_000_000));
    let mut owner = DamageSpellOwner::default();
    let hit = owner
        .execute(
            &mut r,
            &f,
            stamp,
            &mut v,
            &s,
            &p,
            &mut w,
            SemanticTimeMicros::from_micros(2_000_000),
        )
        .expect("qualified fixture");
    assert_eq!(hit.targets.len(), 2);
    let chosen = hit.source_variant.as_ref().expect("qualified fixture");
    assert!(chosen.index < 2);
    assert_eq!(chosen.parent, p.ability);
    for (_, target) in &hit.targets {
        let target = target.as_ref().expect("qualified fixture");
        assert!(target.condition_only_applied);
        assert!(target.damage.is_none());
    }
    assert_eq!(
        owner
            .execute(
                &mut r,
                &f,
                stamp,
                &mut v,
                &s,
                &p,
                &mut w,
                SemanticTimeMicros::from_micros(9_000_000)
            )
            .expect("qualified fixture"),
        hit
    );
    assert_eq!(
        v.apply_attack_damage(
            &mut r,
            p.target,
            w.facts.attack.session,
            1,
            "variant-first-hp-probe",
            crate::foundation::owner_timer::SemanticTimeMicros::from_micros(9_000_000)
        )
        .expect("qualified fixture")
        .health_after,
        184
    );
    assert_eq!(
        v.apply_attack_damage(
            &mut r,
            second,
            session,
            1,
            "variant-second-hp-probe",
            crate::foundation::owner_timer::SemanticTimeMicros::from_micros(9_000_000)
        )
        .expect("qualified fixture")
        .health_after,
        184
    );
}

#[test]
fn native_variant_child_substitution_missing_closure_and_current_pin_refuse() {
    let packet = native_variant_packet();
    let records: Vec<ProjectReferenceRecord> =
        serde_json::from_value(packet["records"].clone()).expect("qualified fixture");
    let profiles: Vec<ProjectV2AuthoringProfile> =
        serde_json::from_value(packet["authoring_profiles"].clone()).expect("qualified fixture");
    let creature = Ref {
        family: ProjectV2Family::Creature,
        key: "oteryn:creature.barbarian_brutetamer".into(),
        revision: "definition-r1".into(),
    };
    let case = packet["cases"]
        .as_array()
        .expect("qualified fixture")
        .iter()
        .find(|c| c["creature"]["key"] == creature.key)
        .expect("qualified fixture");
    let index = case["entry"].as_u64().expect("qualified fixture") as usize;
    let mut wrong = profiles.clone();
    for p in &mut wrong {
        if p.target.key == case["parent"]
            && let Data::Ability(a) = &mut p.data
        {
            a.details.as_mut().expect("qualified fixture").variants[0].key =
                "oteryn:ability.spell.haste".into();
        }
    }
    assert_eq!(
        SpellSource::from_native(&creature, index, &records, &wrong, [1; 32])
            .expect_err("expected fixture rejection"),
        AttackError::InvalidSource
    );
    let missing = profiles
        .into_iter()
        .filter(|p| {
            p.target.key
                != format!(
                    "{}.variant-1",
                    case["parent"].as_str().expect("qualified fixture")
                )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        SpellSource::from_native(&creature, index, &records, &missing, [1; 32])
            .expect_err("expected fixture rejection"),
        AttackError::InvalidSource
    );
    let (mut r, mut v, mut source, proposal, mut reader, f, stamp) =
        setup_named("barbarian_brutetamer", index);
    source.content_digest = [9; 32];
    assert_eq!(
        DamageSpellOwner::default().execute(
            &mut r,
            &f,
            stamp,
            &mut v,
            &source,
            &proposal,
            &mut reader,
            SemanticTimeMicros::from_micros(2_000_000)
        ),
        Err(AttackError::ContentChanged)
    );
}

#[test]
fn native_djinn_source_area_dispel_invisible_player_without_primary_hp_and_replay() {
    for name in ["blue_djinn", "green_djinn"] {
        let (mut r, mut v, s, p, mut w, f, stamp) = setup_named(name, 6);
        assert!(s.dispel_invisible);
        let session = w.facts.attack.session;
        let before = v
            .read_owned_player_state_test_snapshot(&r, p.target, session)
            .expect("qualified fixture")
            .clone();
        let native_root =
            GameplayDecisionRoot::from_bytes(r.content_pin().server_artifact_digest());
        let invisible =
            oteryn_gameplay_foundation::foundation::condition::ConditionDefinition::new(
                "test.source.djinn.invisible",
                1,
                oteryn_gameplay_domain::domain::condition::ConditionValues::Invisible {
                    duration_ms: 5000,
                },
            )
            .expect("qualified fixture");
        let seed_facts = oteryn_gameplay_foundation::foundation::condition::ApplicationFacts {
            now: 1_000_000,
            base_speed: 180,
            mana_shield_capacity: 0,
            target_reentry_protected: false,
            source_reentry_protected: false,
            target_is_player: true,
            decision_root: &native_root,
            occurrence: DecisionOccurrenceId::from_bytes([91; 16]),
        };
        // Native player owned store, explicit current self-use and shared vitals CAS.
        assert!(v.install_owned_player_self_use_test_condition(
            &r,
            &f,
            stamp,
            p.target,
            session,
            &invisible,
            &seed_facts,
        ));
        let seeded = v
            .read_owned_player_state_test_snapshot(&r, p.target, session)
            .expect("qualified fixture")
            .clone();
        assert_eq!(seeded.vitals(), before.vitals());
        assert_eq!(seeded.revision(), before.revision() + 1);
        assert_eq!(
            v.native_actor_invisible(
                &r,
                p.target,
                Some(session),
                oteryn_simulation_determinism::SemanticTimeMicros::from_micros(2_000_000)
            ),
            Some(true)
        );
        assert_eq!(
            v.read_owned_player_state_test_snapshot(&r, p.target, session)
                .expect("qualified fixture"),
            &seeded
        );
        w.facts.attack.visible = false;
        let mut o = DamageSpellOwner::default();
        let result = o
            .execute(
                &mut r,
                &f,
                stamp,
                &mut v,
                &s,
                &p,
                &mut w,
                SemanticTimeMicros::from_micros(2_000_000),
            )
            .expect("qualified fixture");
        assert_eq!(result.targets.len(), 1);
        let hit = result.targets[0].1.as_ref().expect("qualified fixture");
        assert!(hit.condition_only_applied);
        assert!(hit.damage.is_none() && hit.mana.is_none());
        assert_eq!(result.requested, 0);
        assert_eq!(
            v.native_actor_invisible(
                &r,
                p.target,
                Some(session),
                oteryn_simulation_determinism::SemanticTimeMicros::from_micros(2_000_000)
            ),
            Some(false)
        );
        let cured = v
            .read_owned_player_state_test_snapshot(&r, p.target, session)
            .expect("qualified fixture")
            .clone();
        assert_eq!(cured.vitals(), before.vitals());
        assert_eq!(cured.revision(), seeded.revision() + 1);

        assert_eq!(
            o.execute(
                &mut r,
                &f,
                stamp,
                &mut v,
                &s,
                &p,
                &mut w,
                SemanticTimeMicros::from_micros(9_000_000)
            )
            .expect("qualified fixture"),
            result
        );
        assert_eq!(
            v.read_owned_player_state_test_snapshot(&r, p.target, session)
                .expect("qualified fixture"),
            &cured
        );
        assert_eq!(
            v.apply_attack_damage(
                &mut r,
                p.target,
                w.facts.attack.session,
                1,
                "dispel-hp-probe",
                crate::foundation::owner_timer::SemanticTimeMicros::from_micros(9_000_000)
            )
            .expect("qualified fixture")
            .health_after,
            184
        );
    }
}
#[test]
fn native_djinn_dispel_visibility_exception_keeps_current_pz_and_source_guards() {
    let (mut r, mut v, s, p, mut w, f, stamp) = setup_named("blue_djinn", 6);
    let mut o = DamageSpellOwner::default();
    w.facts.attack.visible = false;
    w.facts.attack.target_pz = true;
    assert!(
        o.execute(
            &mut r,
            &f,
            stamp,
            &mut v,
            &s,
            &p,
            &mut w,
            SemanticTimeMicros::from_micros(2_000_000)
        )
        .expect("qualified fixture")
        .targets
        .is_empty()
    );
    let mut profiles = native();
    assert!(
        SpellSource::from_native(
            &Ref {
                family: ProjectV2Family::Creature,
                key: "oteryn:creature.blue_djinn".into(),
                revision: "definition-r1".into()
            },
            6,
            &profiles.0,
            &profiles.1,
            [1; 32]
        )
        .is_err()
    );
    let packet:serde_json::Value=serde_json::from_str(include_str!(concat!(env!("CARGO_MANIFEST_DIR"),"/../../../docs/agents/evidence/monster-full-mechanics-20261004/lanes/conditions/remaining-source-families/dispel/native-fixture.json"))).expect("qualified fixture");
    profiles = (
        serde_json::from_value(packet["records"].clone()).expect("qualified fixture"),
        serde_json::from_value(packet["authoring_profiles"].clone()).expect("qualified fixture"),
    );
    for profile in &mut profiles.1 {
        if profile.target.key == s.ability.key
            && let Data::Ability(a) = &mut profile.data
        {
            a.details.as_mut().expect("qualified fixture").range_tiles = 1;
        }
    }
    assert!(matches!(
        SpellSource::from_native(
            &Ref {
                family: ProjectV2Family::Creature,
                key: "oteryn:creature.blue_djinn".into(),
                revision: "definition-r1".into()
            },
            6,
            &profiles.0,
            &profiles.1,
            [1; 32]
        ),
        Err(AttackError::UnsupportedShape)
    ));
}

#[test]
fn actual_source_schedule_area_damage_real_hp_and_replay() {
    let (mut r, mut v, s, p, mut w, f, stamp) = setup();
    let mut o = DamageSpellOwner::default();
    let hit = o
        .execute(
            &mut r,
            &f,
            stamp,
            &mut v,
            &s,
            &p,
            &mut w,
            SemanticTimeMicros::from_micros(2_000_000),
        )
        .expect("qualified fixture");
    assert_eq!(hit.targets.len(), 1);
    let receipt = hit.targets[0]
        .1
        .as_ref()
        .expect("qualified fixture")
        .damage
        .expect("qualified fixture");
    assert!(receipt.applied > 0);
    assert_eq!(
        o.execute(
            &mut r,
            &f,
            stamp,
            &mut v,
            &s,
            &p,
            &mut w,
            SemanticTimeMicros::from_micros(9_000_000)
        )
        .expect("qualified fixture"),
        hit
    );
    let mut conflict = p.clone();
    conflict.target = p.issuer;
    assert_eq!(
        o.execute(
            &mut r,
            &f,
            stamp,
            &mut v,
            &s,
            &conflict,
            &mut w,
            SemanticTimeMicros::from_micros(9_000_000)
        ),
        Err(AttackError::OccurrenceConflict)
    );
}

#[test]
fn reference_level_spell_uses_player_level_through_damage_dispatch() {
    let (mut runtime, mut states, mut source, proposal, mut world, fence, stamp) = setup();
    source.reference_level = Some(600);
    world.facts.attack.player_level = 499;

    let outcome = DamageSpellOwner::default()
        .execute(
            &mut runtime,
            &fence,
            stamp,
            &mut states,
            &source,
            &proposal,
            &mut world,
            SemanticTimeMicros::from_micros(2_000_000),
        )
        .expect("reference-level source follows the creature spell dispatch");

    let receipt = outcome.targets[0]
        .1
        .as_ref()
        .expect("target is damaged")
        .damage
        .expect("HP damage receipt");
    assert!(receipt.applied > 0);
    assert_eq!(source.reference_level, Some(600));
    assert_eq!(world.facts.attack.player_level, 499);
}
#[test]
fn independently_missing_los_policy_refuses_entire_cast_no_buffer() {
    let (mut r, mut v, s, p, mut w, f, stamp) = setup();
    let mut o = DamageSpellOwner::default();
    w.missing = true;
    assert_eq!(
        o.execute(
            &mut r,
            &f,
            stamp,
            &mut v,
            &s,
            &p,
            &mut w,
            SemanticTimeMicros::from_micros(2_000_000)
        ),
        Err(AttackError::MissingCombatFacts)
    );
    w.missing = false;
    assert_eq!(
        o.execute(
            &mut r,
            &f,
            stamp,
            &mut v,
            &s,
            &p,
            &mut w,
            SemanticTimeMicros::from_micros(4_000_000)
        ),
        Err(AttackError::MissingCombatFacts)
    );
    assert_eq!(
        v.apply_attack_damage(
            &mut r,
            p.target,
            w.facts.attack.session,
            1,
            "independent-spell-probe",
            crate::foundation::owner_timer::SemanticTimeMicros::from_micros(4_000_000)
        )
        .expect("qualified fixture")
        .health_after,
        184
    );
}
#[test]
fn independent_tile_combat_rejection_and_retired_scope() {
    let (mut r, mut v, s, p, mut w, mut f, stamp) = setup();
    w.blocked = true;
    let mut o = DamageSpellOwner::default();
    assert!(
        o.execute(
            &mut r,
            &f,
            stamp,
            &mut v,
            &s,
            &p,
            &mut w,
            SemanticTimeMicros::from_micros(2_000_000)
        )
        .expect("qualified fixture")
        .targets
        .is_empty()
    );
    f.apply_external_grant(
        crate::foundation::ScopeOwnershipGeneration::new(2).expect("qualified fixture"),
    )
    .expect("qualified fixture");
    assert_eq!(
        o.execute(
            &mut r,
            &f,
            stamp,
            &mut v,
            &s,
            &p,
            &mut w,
            SemanticTimeMicros::from_micros(3_000_000)
        ),
        Err(AttackError::StaleOwner)
    );
    assert_eq!(
        v.apply_attack_damage(
            &mut r,
            p.target,
            w.facts.attack.session,
            1,
            "tile-refusal-probe",
            crate::foundation::owner_timer::SemanticTimeMicros::from_micros(3_000_000)
        )
        .expect("qualified fixture")
        .health_after,
        184
    );
}
#[test]
fn actual_source_inline_energy_condition_has_no_fake_primary_hp() {
    let (mut r, mut v, s, p, mut w, f, stamp) = setup_named_at(
        "abyssador",
        1,
        MovementLocalPosition {
            x: 33502,
            y: 32740,
            floor: 13,
        },
    );
    r.install_hazard_level(p.target, w.facts.attack.session, 12)
        .expect("selected level");
    r.install_hazard_world_frame(
        p.target,
        w.facts.attack.session,
        "oteryn:frame/world-bundle-v3",
    )
    .expect("source frame");
    assert_eq!((s.minimum, s.maximum), (0, 0));
    assert!(s.element.is_none());
    assert!(!s.conditions.is_empty());
    w.facts.condition_policy = Some(CurrentConditionPolicy {
        immunities: vec![],
        base_speed: 180,
    });
    let mut o = DamageSpellOwner::default();
    let result = o
        .execute(
            &mut r,
            &f,
            stamp,
            &mut v,
            &s,
            &p,
            &mut w,
            SemanticTimeMicros::from_micros(2_000_000),
        )
        .expect("actual typed condition owner admission");
    assert_eq!(result.targets.len(), 1);
    let target = result.targets[0].1.as_ref().expect("actual store commit");
    assert!(target.condition_only_applied);
    assert!(target.damage.is_none());
    assert_eq!(
        r.last_hazard_critical_us(p.target, w.facts.attack.session),
        None
    );
    assert_eq!(
        o.execute(
            &mut r,
            &f,
            stamp,
            &mut v,
            &s,
            &p,
            &mut w,
            SemanticTimeMicros::from_micros(9_000_000)
        )
        .expect("retained condition-only cast"),
        result
    );
    assert_eq!(
        v.apply_attack_damage(
            &mut r,
            p.target,
            w.facts.attack.session,
            1,
            "condition-no-primary-hp-probe",
            crate::foundation::owner_timer::SemanticTimeMicros::from_micros(9_000_000)
        )
        .expect("real HP store")
        .health_after,
        184
    );
}

#[test]
fn summer_phosphorus_curse_current_owner_preserves_all_delayed_ticks_and_replay() {
    use oteryn_gameplay_foundation::foundation::condition::TickFacts;
    let (mut runtime, _, source, proposal, mut world, _, _) = setup_named("phosphorus_final", 1);
    let mut vitals = ChannelSpellStates::default();
    vitals
        .initialize(
            &runtime,
            proposal.target,
            world.facts.attack.session,
            crate::spell::cast::CharacterCastFacts {
                max_health: 100_000,
                ..FACTS
            },
            (0, 0),
            oteryn_simulation_determinism::SemanticTimeMicros::from_micros(0),
        )
        .expect("living target for the complete source schedule");
    let base_speed = u16::try_from(
        vitals
            .read_owned_player_state_test_snapshot(
                &runtime,
                proposal.target,
                world.facts.attack.session,
            )
            .expect("current player")
            .owned_base_speed(),
    )
    .expect("native speed");
    world.facts.condition_policy = Some(CurrentConditionPolicy {
        immunities: vec![],
        base_speed,
    });
    let stamp = runtime.issue_owner_work().expect("current owner work");
    let mut spells = DamageSpellOwner::default();
    let first = spells
        .execute_current_target_condition(
            &mut runtime,
            stamp,
            &mut vitals,
            &source,
            &proposal,
            &mut world,
            SemanticTimeMicros::from_micros(2_000_000),
        )
        .expect("source under runtime fence");
    let target = first.targets[0].1.as_ref().expect("current target");
    assert!(target.condition_only_applied);
    assert!(target.damage.is_none());
    assert_eq!(
        vitals
            .source_player_health(&runtime, proposal.target, world.facts.attack.session)
            .expect("current health")
            .0,
        100_000
    );
    let tick_facts = TickFacts {
        in_protection_zone: false,
        standing_on_field: None,
    };
    assert_eq!(
        vitals
            .tick_source_player_conditions(
                &mut runtime,
                proposal.target,
                world.facts.attack.session,
                DecisionOccurrenceId::from_bytes([70; 16]),
                tick_facts,
                SemanticTimeMicros::from_micros(3_999_999),
            )
            .expect("before first delayed tick")
            .damage,
        0
    );
    // Crystal spells_phosphorus_curse.lua:8-13; floor each emitted float accumulator,
    // never feed the floored result into the next multiplication.
    let expected = [
        300, 345, 396, 456, 524, 603, 693, 798, 917, 1055, 1213, 1395, 1605, 1845, 2122, 2441,
        2807, 3228, 3712, 4269, 4909,
    ];
    // PHOSPHORUS_NATIVE_REGENERATION_ACCOUNTING: source_take_due advances the
    // same always-on regeneration owner before applying the curse. This hungry
    // Druid credits one health tick per four owner seconds; each tick is the
    // REGEN-PCT-4 Druid share (8 bp of 100_000 max health = 80 HP), above the
    // Global floor of half a point. The early call above
    // credits one second at 3_999_999us; the 4_000_000us call is too early for the
    // next second. Later two-second observations each credit one owner second,
    // so the five health credits occur at these exact times (no catch-up burst).
    let regeneration_due_us = [10_000_000, 18_000_000, 26_000_000, 34_000_000, 42_000_000];
    let mut regenerated = 0;
    let mut total = 0;
    for (index, amount) in expected.into_iter().enumerate() {
        let now = 4_000_000 + u64::try_from(index).expect("bounded tick") * 2_000_000;
        let tick = vitals
            .tick_source_player_conditions(
                &mut runtime,
                proposal.target,
                world.facts.attack.session,
                DecisionOccurrenceId::from_bytes([71; 16]),
                tick_facts,
                SemanticTimeMicros::from_micros(now),
            )
            .expect("existing canonical periodic owner");
        assert_eq!(tick.damage, amount, "source tick {index}");
        total += amount;
        if regeneration_due_us.contains(&now) {
            regenerated += 80;
        }
        assert_eq!(
            vitals
                .source_player_health(&runtime, proposal.target, world.facts.attack.session)
                .expect("current health after source tick")
                .0,
            100_000 - total + regenerated,
            "source tick {index} retains ordinary regeneration"
        );
        if index == 2 {
            assert_eq!(
                spells
                    .execute_current_target_condition(
                        &mut runtime,
                        stamp,
                        &mut vitals,
                        &source,
                        &proposal,
                        &mut world,
                        SemanticTimeMicros::from_micros(now),
                    )
                    .expect("same cast does not restart the schedule"),
                first
            );
        }
    }
    assert_eq!(
        vitals
            .source_player_health(&runtime, proposal.target, world.facts.attack.session)
            .expect("current health")
            .0,
        100_000 - total + regenerated
    );
    assert_eq!(
        vitals
            .tick_source_player_conditions(
                &mut runtime,
                proposal.target,
                world.facts.attack.session,
                DecisionOccurrenceId::from_bytes([72; 16]),
                tick_facts,
                SemanticTimeMicros::from_micros(46_000_000),
            )
            .expect("no extra tick")
            .damage,
        0
    );
    runtime.retire_owner_cycle();
    assert_eq!(
        spells.execute_current_target_condition(
            &mut runtime,
            stamp,
            &mut vitals,
            &source,
            &proposal,
            &mut world,
            SemanticTimeMicros::from_micros(48_000_000),
        ),
        Err(AttackError::StaleOwner)
    );
}

#[test]
fn summer_phosphorus_curse_qualification_preserves_final_stats_and_rejects_drift() {
    let document: crate::content::native_gameplay::CreatureProfilesDocument =
        serde_json::from_slice(include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../content/creatures/definitions/spell-native-profiles.json"
        )))
        .expect("actual pinned Summer provider");
    let mut record = document
        .records
        .into_iter()
        .find(|record| record.profile.target.key == "oteryn:creature.phosphorus_final")
        .expect("final profile");
    let (_, _, source, _, _, _, _) = setup_named("phosphorus_final", 1);
    use oteryn_gameplay_encounters::bosses::summer_2026::is_phosphorus_curse;
    assert!(is_phosphorus_curse(&record, &source));
    assert!(
        record
            .source_qualification
            .as_deref()
            .expect("source limitation")
            .contains("W16_ADMISSION_AND_PHASE_SOURCE_MISSING")
    );
    assert!(matches!(&record.profile.data, Data::Creature(profile)
        if profile.health == Some(90_000) && profile.experience == Some(0)));
    let closure = record.attack_definitions.as_ref().expect("closure");
    assert!(closure.profiles.contains(&record.profile));
    let mut wrong = source.clone();
    wrong.minimum = 1;
    assert!(!is_phosphorus_curse(&record, &wrong));
    let mut wrong = source.clone();
    wrong.conditions.clear();
    assert!(!is_phosphorus_curse(&record, &wrong));
    if let Some(Data::Behavior(behavior)) = record.behavior.as_mut().map(|p| &mut p.data) {
        behavior.attacks[1].interval_ms = 10_000;
    }
    assert!(!is_phosphorus_curse(&record, &source));
}

#[test]
fn ruse_cancels_a_radiant_acolyte_cast_and_replays_the_dodge() -> Result<(), String> {
    use oteryn_gameplay_combat_rules::resolution::equipped_offence::EquippedOffence;
    use sha2::{Digest, Sha256};

    let (mut runtime, mut states, source, mut proposal, mut world, _, _) =
        setup_named("radiant_acolyte", 2);
    qualify_hazard_monster(
        &mut runtime,
        proposal.issuer,
        "oteryn:creature.radiant_acolyte",
    );
    let target = proposal.target;
    let session = world.facts.attack.session;
    let character = crate::foundation::CharacterId::decode(session.as_bytes())
        .map_err(|error| format!("{error:?}"))?;
    let lease = crate::foundation::CharacterLease::new(character, 1)
        .map_err(|error| format!("{error:?}"))?;
    runtime
        .bind_attacker_lease(target, session, lease)
        .map_err(|error| format!("{error:?}"))?;
    let offence = EquippedOffence {
        armor_tier: 6,
        ..Default::default()
    };
    let root = GameplayDecisionRoot::from_bytes(runtime.content_pin().server_artifact_digest());
    let issuer = hex(&proposal.issuer.placement_identity());
    let recipient = hex(&target.placement_identity());
    let cast = (1..1_000)
        .map(|sequence| format!("ai-profile:{issuer}:{sequence}:attack:2"))
        .find(|cast| {
            let digest = Sha256::new()
                .chain_update(b"oteryn:incoming-source-hit:v1")
                .chain_update(target.placement_identity())
                .chain_update(format!("{cast}:target:{recipient}"))
                .finalize();
            let mut bytes = [0; 16];
            bytes.copy_from_slice(&digest[..16]);
            offence.dodges_with_ruse(&root, DecisionOccurrenceId::from_bytes(bytes))
        })
        .ok_or("Ruse occurrence")?;
    proposal.occurrence =
        crate::ability::AbilityOccurrence::new(&cast, proposal.occurrence.revisions().clone())
            .map_err(|error| format!("{error:?}"))?;
    let mut before = states
        .read_owned_player_state_test_snapshot(&runtime, target, session)
        .ok_or("player state")?
        .clone();
    before.install_equipped_offence(offence);
    assert!(states.replace_owned_player_state_test_fixture(
        &runtime,
        target,
        session,
        before.clone(),
    ));
    let stamp = runtime.issue_owner_work().map_err(|error| format!("{error:?}"))?;
    let mut owner = DamageSpellOwner::default();
    let first = states
        .with_source_charm_test(
            &mut runtime,
            proposal.issuer,
            target,
            session,
            "void_inversion",
            |runtime, vitals| {
                owner.execute_current(
                    runtime,
                    stamp,
                    vitals,
                    &source,
                    &proposal,
                    &mut world,
                    SemanticTimeMicros::from_micros(2_000_000),
                )
            },
        )
        .map_err(|error| format!("{error:?}"))?;
    assert!(
        matches!(
            first.targets.as_slice(),
            [(actor, Ok(hit))] if *actor == target && hit.damage.is_none() && !hit.condition_only_applied
        ),
        "{first:?}"
    );
    assert_eq!(
        states.read_owned_player_state_test_snapshot(&runtime, target, session),
        Some(&before)
    );
    before.install_equipped_offence(EquippedOffence::default());
    assert!(states.replace_owned_player_state_test_fixture(
        &runtime,
        target,
        session,
        before.clone(),
    ));
    let replay = owner
        .execute_current(
            &mut runtime,
            stamp,
            &mut states,
            &source,
            &proposal,
            &mut world,
            SemanticTimeMicros::from_micros(9_000_000),
        )
        .map_err(|error| format!("{error:?}"))?;
    assert_eq!(replay, first);
    assert_eq!(
        states.read_owned_player_state_test_snapshot(&runtime, target, session),
        Some(&before)
    );
    Ok(())
}

#[test]
fn summer_current_physical_spell_uses_runtime_fence_and_replays_without_damage() {
    qualify_current_spell_replay("radiant_acolyte", 2);
}

#[test]
fn summer_current_ice_area_uses_runtime_fence_and_replays_without_damage() {
    qualify_current_spell_replay("radiant_acolyte", 1);
}

#[test]
fn summer_current_holy_target_uses_runtime_fence_and_replays_without_damage() {
    qualify_current_spell_replay("radiant_paragon", 2);
}

#[test]
fn summer_current_holy_target_lethal_hit_retains_the_existing_death_receipt() {
    qualify_current_spell_lethal("radiant_paragon", 2);
}

fn qualify_current_spell_replay(name: &str, index: usize) {
    let (mut runtime, mut vitals, source, proposal, mut world, _, _) = setup_named(name, index);
    let execute = if source.element() == Some("undefined") {
        // The production profile cycle uses execute_current for ordinary
        // source-bound casts (monster_profile_cycle/physical_spell.rs:257-262).
        // The narrower target-only elemental helper deliberately excludes
        // Undefined and must retain that contract for its existing callers.
        DamageSpellOwner::execute_current
    } else if source.area.is_some() {
        DamageSpellOwner::execute_current_elemental_area
    } else {
        DamageSpellOwner::execute_current_target_damage
    };
    let stamp = runtime.issue_owner_work().expect("current owner work");
    let mut spells = DamageSpellOwner::default();
    let first = execute(
        &mut spells,
        &mut runtime,
        stamp,
        &mut vitals,
        &source,
        &proposal,
        &mut world,
        SemanticTimeMicros::from_micros(2_000_000),
    )
    .expect("source under the runtime's fence");
    assert!(
        first.targets[0]
            .1
            .as_ref()
            .expect("target")
            .damage
            .is_some()
    );
    let after = crate::gameplay_transport::actor_spell::observe_vitals(
        &runtime,
        &vitals,
        proposal.target,
        world.facts.attack.session,
    )
    .expect("current player");
    assert_eq!(
        execute(
            &mut spells,
            &mut runtime,
            stamp,
            &mut vitals,
            &source,
            &proposal,
            &mut world,
            SemanticTimeMicros::from_micros(9_000_000),
        )
        .expect("same occurrence"),
        first
    );
    assert_eq!(
        crate::gameplay_transport::actor_spell::observe_vitals(
            &runtime,
            &vitals,
            proposal.target,
            world.facts.attack.session,
        )
        .expect("current player"),
        after
    );
    runtime.retire_owner_cycle();
    assert_eq!(
        execute(
            &mut spells,
            &mut runtime,
            stamp,
            &mut vitals,
            &source,
            &proposal,
            &mut world,
            SemanticTimeMicros::from_micros(10_000_000),
        ),
        Err(AttackError::StaleOwner)
    );
}

#[test]
fn w05d_native_cake_poisoned_cake_uses_undefined_hp_and_current_owner_replay() {
    // Crystal cake_golem.lua:79 omits the type: monsters.hpp:244 defaults
    // Undefined. Its poison appearance does not convert the HP family to Earth.
    let (mut runtime, mut vitals, source, proposal, mut world, _, _) = setup_named("cake_golem", 1);
    assert_eq!(source.element(), Some("undefined"));
    assert_eq!((source.minimum, source.maximum, source.range), (0, 40, 7));
    assert!(!source.armor);
    let before = crate::gameplay_transport::actor_spell::observe_vitals(
        &runtime,
        &vitals,
        proposal.target,
        world.facts.attack.session,
    )
    .expect("current player before restricted qualification");
    let stamp = runtime.issue_owner_work().expect("actual owner stamp");
    assert_eq!(
        DamageSpellOwner::default().execute_current_target_damage(
            &mut runtime,
            stamp,
            &mut vitals,
            &source,
            &proposal,
            &mut world,
            SemanticTimeMicros::from_micros(2_000_000),
        ),
        Err(AttackError::UnsupportedShape),
        "restricted elemental-only API retains its Undefined refusal"
    );
    assert_eq!(
        crate::gameplay_transport::actor_spell::observe_vitals(
            &runtime,
            &vitals,
            proposal.target,
            world.facts.attack.session,
        )
        .expect("current player after restricted qualification"),
        before
    );
    qualify_current_spell_replay("cake_golem", 1);
}

#[test]
fn summer_current_physical_spell_lethal_hit_retains_the_existing_death_receipt() {
    qualify_current_spell_lethal("radiant_acolyte", 2);
}

#[test]
fn summer_current_ice_area_lethal_hit_retains_the_existing_death_receipt() {
    qualify_current_spell_lethal("radiant_acolyte", 1);
}

fn qualify_current_spell_lethal(name: &str, index: usize) {
    let (mut runtime, mut vitals, source, proposal, mut world, _, _) = setup_named(name, index);
    let execute = if source.area.is_some() {
        DamageSpellOwner::execute_current_elemental_area
    } else {
        DamageSpellOwner::execute_current_target_damage
    };
    let stamp = runtime.issue_owner_work().expect("current owner work");
    vitals
        .apply_attack_damage(
            &mut runtime,
            proposal.target,
            world.facts.attack.session,
            184,
            "pre-spell-hit",
            SemanticTimeMicros::from_micros(1_000_000),
        )
        .expect("one HP remains");
    let mut spells = DamageSpellOwner::default();
    let first = execute(
        &mut spells,
        &mut runtime,
        stamp,
        &mut vitals,
        &source,
        &proposal,
        &mut world,
        SemanticTimeMicros::from_micros(2_000_000),
    )
    .expect("source");
    let damage = first.targets[0]
        .1
        .as_ref()
        .expect("target")
        .damage
        .as_ref()
        .expect("damage");
    assert_eq!(damage.health_after, 0);
    assert!(damage.death.is_some());
    assert!(vitals.is_dead(proposal.target));
    assert!(
        vitals
            .player_death(&runtime, proposal.target, world.facts.attack.session)
            .is_some()
    );
    assert_eq!(
        execute(
            &mut spells,
            &mut runtime,
            stamp,
            &mut vitals,
            &source,
            &proposal,
            &mut world,
            SemanticTimeMicros::from_micros(3_000_000),
        )
        .expect("lethal replay"),
        first
    );
    assert!(vitals.is_dead(proposal.target));
    assert!(
        vitals
            .player_death(&runtime, proposal.target, world.facts.attack.session)
            .is_some()
    );
}

#[test]
fn native_hunter_armor_only_blocks_real_arrow_without_vital_commit() {
    let (mut r, mut v, s, p, mut w, f, stamp) = setup_named("hunter", 1);
    assert!(s.armor);
    w.facts.attack.armor = 10_000;
    let mut o = DamageSpellOwner::default();
    let result = o
        .execute(
            &mut r,
            &f,
            stamp,
            &mut v,
            &s,
            &p,
            &mut w,
            SemanticTimeMicros::from_micros(2_000_000),
        )
        .expect("native arrow source");
    assert!(result.armor_only_attack1_approximation);
    assert_eq!(result.targets.len(), 1);
    assert!(
        result.targets[0]
            .1
            .as_ref()
            .expect("qualified fixture")
            .damage
            .is_none()
    );
    assert!(
        !result.targets[0]
            .1
            .as_ref()
            .expect("qualified fixture")
            .condition_only_applied
    );
    assert_eq!(
        v.apply_attack_damage(
            &mut r,
            p.target,
            w.facts.attack.session,
            1,
            "armor-arrow-probe",
            crate::foundation::owner_timer::SemanticTimeMicros::from_micros(2_000_000)
        )
        .expect("qualified fixture")
        .health_after,
        184
    );
}
#[test]
fn primary_native_immunity_skips_source_curse_secondary_condition() {
    let (mut r, mut v, s, p, mut w, f, stamp) = setup_named("blightwalker", 3);
    assert!(s.element.is_some());
    assert!(!s.conditions.is_empty());
    w.facts.immune = true;
    w.facts.condition_policy = Some(CurrentConditionPolicy {
        immunities: vec![],
        base_speed: 180,
    });
    let mut o = DamageSpellOwner::default();
    let result = o
        .execute(
            &mut r,
            &f,
            stamp,
            &mut v,
            &s,
            &p,
            &mut w,
            SemanticTimeMicros::from_micros(2_000_000),
        )
        .expect("source combat immunity admission");
    assert_eq!(result.targets.len(), 1);
    let target = result.targets[0].1.as_ref().expect("qualified fixture");
    assert!(target.damage.is_none());
    assert!(!target.condition_only_applied);
    assert_eq!(
        v.apply_attack_damage(
            &mut r,
            p.target,
            w.facts.attack.session,
            1,
            "immune-curse-probe",
            crate::foundation::owner_timer::SemanticTimeMicros::from_micros(2_000_000)
        )
        .expect("qualified fixture")
        .health_after,
        184
    );
}

#[test]
fn all_target_amounts_preflight_before_first_real_hp_even_when_second_overflows() {
    let (mut r, mut v, mut s, p, mut w, f, stamp) = setup();
    let second_session = GameSessionId::decode(&test_uuid(0x72)).expect("qualified fixture");
    let reserve = r
        .reserve_fresh_session(second_session)
        .expect("qualified fixture");
    let second = r.commit_fresh_session(reserve).expect("qualified fixture");
    r.initialize_source_pinned_lab_player_position(
        second,
        second_session,
        MovementLocalPosition {
            x: 102,
            y: 100,
            floor: 7,
        },
    )
    .expect("qualified fixture");
    v.initialize(
        &r,
        second,
        second_session,
        FACTS,
        (0, 0),
        oteryn_simulation_determinism::SemanticTimeMicros::from_micros(0),
    )
    .expect("qualified fixture");
    if p.target.placement_identity() < second.placement_identity() {
        w.extra.push((second, second_session, 10_000_000));
    } else {
        w.facts.multiplier_ppm = 10_000_000;
        w.extra.push((second, second_session, 1_000_000));
    }
    // Adversarial private descriptor bounds test, not a claim that the donor uses this damage.
    // Both victims remain genuine ChannelSpellStates185HP; no model-health substitute.
    s.minimum = u32::MAX;
    s.maximum = u32::MAX;
    let mut o = DamageSpellOwner::default();
    assert_eq!(
        o.execute(
            &mut r,
            &f,
            stamp,
            &mut v,
            &s,
            &p,
            &mut w,
            SemanticTimeMicros::from_micros(2_000_000)
        ),
        Err(AttackError::NumericOverflow)
    );
    assert_eq!(
        v.apply_attack_damage(
            &mut r,
            p.target,
            w.facts.attack.session,
            1,
            "overflow-A-probe",
            crate::foundation::owner_timer::SemanticTimeMicros::from_micros(2_000_000)
        )
        .expect("qualified fixture")
        .health_after,
        184
    );
    assert_eq!(
        v.apply_attack_damage(
            &mut r,
            second,
            second_session,
            1,
            "overflow-B-probe",
            crate::foundation::owner_timer::SemanticTimeMicros::from_micros(2_000_000)
        )
        .expect("qualified fixture")
        .health_after,
        184
    );
}

#[test]
fn native_glyph_mana_drain_actual_mp_clamp_revision_no_hp_and_replay() {
    let (mut r, mut v, s, p, mut w, f, stamp) = setup_named("an_astral_glyph", 3);
    assert_eq!(s.element.as_deref(), Some("mana_drain"));
    let mut o = DamageSpellOwner::default();
    let hit = o
        .execute(
            &mut r,
            &f,
            stamp,
            &mut v,
            &s,
            &p,
            &mut w,
            SemanticTimeMicros::from_micros(2_000_000),
        )
        .expect("qualified fixture");
    let t = hit.targets[0].1.as_ref().expect("qualified fixture");
    assert!(t.damage.is_none());
    assert!(!t.condition_only_applied);
    let mp = t.mana.expect("qualified fixture");
    assert_eq!(
        (
            mp.applied,
            mp.mana_before,
            mp.mana_after,
            mp.vitals_revision
        ),
        (90, 90, 0, 2)
    );
    let (revision, current) = crate::gameplay_transport::actor_spell::observe_vitals(
        &r,
        &v,
        p.target,
        w.facts.attack.session,
    )
    .expect("qualified fixture");
    assert_eq!((revision, current.health, current.mana), (2, 185, 0));
    assert_eq!(
        o.execute(
            &mut r,
            &f,
            stamp,
            &mut v,
            &s,
            &p,
            &mut w,
            SemanticTimeMicros::from_micros(9_000_000)
        )
        .expect("qualified fixture"),
        hit
    );
    let (revision, current) = crate::gameplay_transport::actor_spell::observe_vitals(
        &r,
        &v,
        p.target,
        w.facts.attack.session,
    )
    .expect("qualified fixture");
    assert_eq!((revision, current.health, current.mana), (2, 185, 0));
}
#[test]
fn actual_mana_owner_replay_conflict_session_and_current_death_guards() {
    let (mut r, mut v, _s, p, w, _f, _stamp) = setup_named("an_astral_glyph", 3);
    let session = w.facts.attack.session;
    let first = v
        .apply_attack_mana_drain(
            &mut r,
            p.target,
            session,
            40,
            "mana-owner-1",
            crate::foundation::owner_timer::OwnerClock::now(
                &crate::foundation::owner_timer::VirtualOwnerClock::new(
                    crate::foundation::owner_timer::SemanticTimeMicros::from_micros(0),
                ),
            ),
        )
        .expect("qualified fixture");
    assert_eq!(
        (
            first.applied,
            first.mana_before,
            first.mana_after,
            first.vitals_revision
        ),
        (40, 90, 50, 2)
    );
    assert_eq!(
        v.apply_attack_mana_drain(
            &mut r,
            p.target,
            session,
            40,
            "mana-owner-1",
            crate::foundation::owner_timer::OwnerClock::now(
                &crate::foundation::owner_timer::VirtualOwnerClock::new(
                    crate::foundation::owner_timer::SemanticTimeMicros::from_micros(0)
                )
            )
        ),
        Some(first)
    );
    assert!(
        v.apply_attack_mana_drain(
            &mut r,
            p.target,
            session,
            41,
            "mana-owner-1",
            crate::foundation::owner_timer::OwnerClock::now(
                &crate::foundation::owner_timer::VirtualOwnerClock::new(
                    crate::foundation::owner_timer::SemanticTimeMicros::from_micros(0)
                )
            )
        )
        .is_none()
    );
    assert!(
        v.apply_attack_mana_drain(
            &mut r,
            p.target,
            GameSessionId::decode(&test_uuid(0x79)).expect("qualified fixture"),
            1,
            "wrong-session",
            crate::foundation::owner_timer::OwnerClock::now(
                &crate::foundation::owner_timer::VirtualOwnerClock::new(
                    crate::foundation::owner_timer::SemanticTimeMicros::from_micros(0)
                )
            )
        )
        .is_none()
    );
    let death = v
        .apply_attack_damage(
            &mut r,
            p.target,
            session,
            185,
            "independent-lethal-owner",
            crate::foundation::owner_timer::OwnerClock::now(
                &crate::foundation::owner_timer::VirtualOwnerClock::new(
                    crate::foundation::owner_timer::SemanticTimeMicros::from_micros(0),
                ),
            ),
        )
        .expect("qualified fixture");
    assert_eq!(death.health_after, 0);
    assert!(death.death.is_some());
    assert!(
        v.apply_attack_mana_drain(
            &mut r,
            p.target,
            session,
            1,
            "mana-after-death",
            crate::foundation::owner_timer::OwnerClock::now(
                &crate::foundation::owner_timer::VirtualOwnerClock::new(
                    crate::foundation::owner_timer::SemanticTimeMicros::from_micros(0)
                )
            )
        )
        .is_none()
    );
    assert!(
        v.apply_attack_mana_drain(
            &mut r,
            p.target,
            session,
            40,
            "mana-owner-1",
            crate::foundation::owner_timer::OwnerClock::now(
                &crate::foundation::owner_timer::VirtualOwnerClock::new(
                    crate::foundation::owner_timer::SemanticTimeMicros::from_micros(0)
                )
            )
        )
        .is_none()
    );
    let (revision, current) =
        crate::gameplay_transport::actor_spell::observe_vitals(&r, &v, p.target, session)
            .expect("qualified fixture");
    assert_eq!((revision, current.health, current.mana), (3, 0, 50));
}
#[test]
fn missing_current_world_facts_refuses_mana_without_hp_or_mp_buffer() {
    let (mut r, mut v, s, p, mut w, f, stamp) = setup_named("an_astral_glyph", 3);
    w.missing = true;
    let mut o = DamageSpellOwner::default();
    assert_eq!(
        o.execute(
            &mut r,
            &f,
            stamp,
            &mut v,
            &s,
            &p,
            &mut w,
            SemanticTimeMicros::from_micros(2_000_000)
        ),
        Err(AttackError::MissingCombatFacts)
    );
    w.missing = false;
    assert_eq!(
        o.execute(
            &mut r,
            &f,
            stamp,
            &mut v,
            &s,
            &p,
            &mut w,
            SemanticTimeMicros::from_micros(4_000_000)
        ),
        Err(AttackError::MissingCombatFacts)
    );
    let (revision, current) = crate::gameplay_transport::actor_spell::observe_vitals(
        &r,
        &v,
        p.target,
        w.facts.attack.session,
    )
    .expect("qualified fixture");
    assert_eq!((revision, current.health, current.mana), (1, 185, 90));
}
#[test]
fn actual_exhausted_mp_noop_retains_revision_and_health() {
    let (mut r, mut v, _s, p, w, _f, _stamp) = setup_named("an_astral_glyph", 3);
    let session = w.facts.attack.session;
    v.apply_attack_mana_drain(
        &mut r,
        p.target,
        session,
        900,
        "mana-full-clamp",
        crate::foundation::owner_timer::OwnerClock::now(
            &crate::foundation::owner_timer::VirtualOwnerClock::new(
                crate::foundation::owner_timer::SemanticTimeMicros::from_micros(0),
            ),
        ),
    )
    .expect("qualified fixture");
    let zero = v
        .apply_attack_mana_drain(
            &mut r,
            p.target,
            session,
            1,
            "mana-exhausted",
            crate::foundation::owner_timer::OwnerClock::now(
                &crate::foundation::owner_timer::VirtualOwnerClock::new(
                    crate::foundation::owner_timer::SemanticTimeMicros::from_micros(0),
                ),
            ),
        )
        .expect("qualified fixture");
    assert_eq!(
        (
            zero.applied,
            zero.mana_before,
            zero.mana_after,
            zero.vitals_revision
        ),
        (0, 0, 0, 2)
    );
    let (revision, current) =
        crate::gameplay_transport::actor_spell::observe_vitals(&r, &v, p.target, session)
            .expect("qualified fixture");
    assert_eq!((revision, current.health, current.mana), (2, 185, 0));
}

#[test]
fn newer_mana_occurrence_with_nonadvancing_clock_never_commits_mp() {
    let (mut r, mut v, s, p, mut w, f, stamp) = setup_named("an_astral_glyph", 3);
    let mut o = DamageSpellOwner::default();
    o.execute(
        &mut r,
        &f,
        stamp,
        &mut v,
        &s,
        &p,
        &mut w,
        SemanticTimeMicros::from_micros(2_000_000),
    )
    .expect("qualified fixture");
    // Deliberately inconsistent newer event/current clock input, not a source scheduler fixture.
    let mut forged = p.clone();
    let old = o.casts[0].sequence;
    forged.occurrence = crate::ability::AbilityOccurrence::new(
        &format!(
            "ai-profile:{}:{}:attack:{}",
            hex(&p.issuer.placement_identity()),
            old + 1,
            s.entry_index
        ),
        p.occurrence.revisions().clone(),
    )
    .expect("qualified fixture");
    assert_eq!(
        o.execute(
            &mut r,
            &f,
            stamp,
            &mut v,
            &s,
            &forged,
            &mut w,
            SemanticTimeMicros::from_micros(1_000_000)
        ),
        Err(AttackError::NotDue)
    );
    let (revision, current) = crate::gameplay_transport::actor_spell::observe_vitals(
        &r,
        &v,
        p.target,
        w.facts.attack.session,
    )
    .expect("qualified fixture");
    assert_eq!((revision, current.health, current.mana), (2, 185, 0));
}

struct CurrentChainMap {
    missing: bool,
}
impl crate::creature_chain_attack::ChainMapFacts for CurrentChainMap {
    fn sight(
        &mut self,
        _: &ChannelRuntimeV1,
        _: crate::spell::chain::TilePosition,
        _: crate::spell::chain::TilePosition,
        _: RuntimeWorkStamp,
    ) -> Option<bool> {
        (!self.missing).then_some(true)
    }
    fn path(
        &mut self,
        _: &ChannelRuntimeV1,
        _: crate::spell::chain::TilePosition,
        to: crate::spell::chain::TilePosition,
        _: RuntimeWorkStamp,
    ) -> Option<Vec<crate::spell::chain::TilePosition>> {
        (!self.missing).then_some(vec![to])
    }
}
fn chain_second(
    r: &mut ChannelRuntimeV1,
    v: &mut ChannelSpellStates,
    w: &mut CurrentWorld,
) -> (ExactActorRef, GameSessionId) {
    let session = GameSessionId::decode(&test_uuid(0x72)).expect("qualified fixture");
    let reserve = r.reserve_fresh_session(session).expect("qualified fixture");
    let actor = r.commit_fresh_session(reserve).expect("qualified fixture");
    r.initialize_source_pinned_lab_player_position(
        actor,
        session,
        MovementLocalPosition {
            x: 102,
            y: 100,
            floor: 7,
        },
    )
    .expect("qualified fixture");
    v.initialize(
        r,
        actor,
        session,
        FACTS,
        (0, 0),
        oteryn_simulation_determinism::SemanticTimeMicros::from_micros(0),
    )
    .expect("qualified fixture");
    w.extra.push((actor, session, 1_000_000));
    (actor, session)
}
#[test]
fn chain_native_hp_two_targets_not_before_fifty_ms_and_retry_once() {
    use crate::creature_chain_attack::ChainOwner;
    use crate::foundation::owner_timer::VirtualOwnerClock;
    let (mut r, mut v, s, p, mut w, mut f, stamp) = setup_named("bony_sea_devil", 5);
    let (second, session) = chain_second(&mut r, &mut v, &mut w);
    let mut map = CurrentChainMap { missing: false };
    let mut chain = ChainOwner::new(&r, &f).expect("qualified fixture");
    let damage = DamageSpellOwner::default();
    let clock = VirtualOwnerClock::new(SemanticTimeMicros::from_micros(0));
    let token = chain
        .schedule(
            &r,
            &f,
            stamp,
            &s,
            &p,
            &mut w,
            &mut map,
            SemanticTimeMicros::from_micros(0),
        )
        .expect("qualified fixture");
    assert_eq!(
        chain
            .schedule(
                &r,
                &f,
                stamp,
                &s,
                &p,
                &mut w,
                &mut map,
                SemanticTimeMicros::from_micros(0)
            )
            .expect("qualified fixture"),
        token
    );
    let first = chain
        .run_due(&mut r, &mut f, &mut v, &damage, &mut w, &mut map, &clock)
        .expect("qualified fixture");
    assert_eq!(first.len(), 1);
    assert!(
        first[0].2.as_ref().expect("qualified fixture").targets[0]
            .1
            .as_ref()
            .expect("qualified fixture")
            .damage
            .expect("qualified fixture")
            .applied
            > 0
    );
    let (_, before) =
        crate::gameplay_transport::actor_spell::observe_vitals(&r, &v, second, session)
            .expect("qualified fixture");
    assert_eq!(before.health, 185);
    clock.advance(49_000);
    assert!(
        chain
            .run_due(&mut r, &mut f, &mut v, &damage, &mut w, &mut map, &clock)
            .expect("qualified fixture")
            .is_empty()
    );
    clock.advance(1_000);
    let next = chain
        .run_due(&mut r, &mut f, &mut v, &damage, &mut w, &mut map, &clock)
        .expect("qualified fixture");
    assert_eq!(next.len(), 1);
    assert!(
        next[0].2.as_ref().expect("qualified fixture").targets[0]
            .1
            .as_ref()
            .expect("qualified fixture")
            .damage
            .expect("qualified fixture")
            .applied
            > 0
    );
    assert_eq!(chain.receipts(token).expect("qualified fixture").len(), 2);
    assert!(
        chain
            .run_due(&mut r, &mut f, &mut v, &damage, &mut w, &mut map, &clock)
            .expect("qualified fixture")
            .is_empty()
    );
}
#[test]
fn chain_native_mana_two_actual_player_stores_no_hp() {
    use crate::creature_chain_attack::ChainOwner;
    use crate::foundation::owner_timer::VirtualOwnerClock;
    let (mut r, mut v, s, p, mut w, mut f, stamp) = setup_named("timira_the_many_headed", 3);
    let (second, session) = chain_second(&mut r, &mut v, &mut w);
    let mut map = CurrentChainMap { missing: false };
    let mut chain = ChainOwner::new(&r, &f).expect("qualified fixture");
    let clock = VirtualOwnerClock::new(SemanticTimeMicros::from_micros(0));
    let damage = DamageSpellOwner::default();
    chain
        .schedule(
            &r,
            &f,
            stamp,
            &s,
            &p,
            &mut w,
            &mut map,
            SemanticTimeMicros::from_micros(0),
        )
        .expect("qualified fixture");
    let first = chain
        .run_due(&mut r, &mut f, &mut v, &damage, &mut w, &mut map, &clock)
        .expect("qualified fixture");
    let receipt = first[0].2.as_ref().expect("qualified fixture").targets[0]
        .1
        .as_ref()
        .expect("qualified fixture");
    assert!(receipt.damage.is_none());
    assert!(receipt.mana.expect("qualified fixture").applied > 0);
    clock.advance(49_000);
    assert!(
        chain
            .run_due(&mut r, &mut f, &mut v, &damage, &mut w, &mut map, &clock)
            .expect("qualified fixture")
            .is_empty()
    );
    let (_, before) =
        crate::gameplay_transport::actor_spell::observe_vitals(&r, &v, second, session)
            .expect("qualified fixture");
    assert_eq!((before.health, before.mana), (185, 90));
    clock.advance(1_000);
    let next = chain
        .run_due(&mut r, &mut f, &mut v, &damage, &mut w, &mut map, &clock)
        .expect("qualified fixture");
    assert!(
        next[0].2.as_ref().expect("qualified fixture").targets[0]
            .1
            .as_ref()
            .expect("qualified fixture")
            .mana
            .expect("qualified fixture")
            .applied
            > 0
    );
    let (_, after) =
        crate::gameplay_transport::actor_spell::observe_vitals(&r, &v, second, session)
            .expect("qualified fixture");
    assert_eq!(after.health, 185);
    assert!(after.mana < 90);
}
#[test]
fn chain_due_missing_current_los_retains_failure_and_never_retries_step() {
    use crate::creature_chain_attack::ChainOwner;
    use crate::foundation::owner_timer::VirtualOwnerClock;
    let (mut r, mut v, s, p, mut w, mut f, stamp) = setup_named("bony_sea_devil", 5);
    let (second, session) = chain_second(&mut r, &mut v, &mut w);
    let mut map = CurrentChainMap { missing: false };
    let mut chain = ChainOwner::new(&r, &f).expect("qualified fixture");
    let clock = VirtualOwnerClock::new(SemanticTimeMicros::from_micros(0));
    let damage = DamageSpellOwner::default();
    let token = chain
        .schedule(
            &r,
            &f,
            stamp,
            &s,
            &p,
            &mut w,
            &mut map,
            SemanticTimeMicros::from_micros(0),
        )
        .expect("qualified fixture");
    chain
        .run_due(&mut r, &mut f, &mut v, &damage, &mut w, &mut map, &clock)
        .expect("qualified fixture");
    clock.advance(50_000);
    map.missing = true;
    let next = chain
        .run_due(&mut r, &mut f, &mut v, &damage, &mut w, &mut map, &clock)
        .expect("qualified fixture");
    assert_eq!(next[0].2, Err(AttackError::MissingCombatFacts));
    assert_eq!(chain.receipts(token).expect("qualified fixture").len(), 2);
    map.missing = false;
    assert!(
        chain
            .run_due(&mut r, &mut f, &mut v, &damage, &mut w, &mut map, &clock)
            .expect("qualified fixture")
            .is_empty()
    );
    let (_, after) =
        crate::gameplay_transport::actor_spell::observe_vitals(&r, &v, second, session)
            .expect("qualified fixture");
    assert_eq!(after.health, 185);
    f.apply_external_grant(
        crate::foundation::ScopeOwnershipGeneration::new(2).expect("qualified fixture"),
    )
    .expect("qualified fixture");
    assert_eq!(
        chain.run_due(&mut r, &mut f, &mut v, &damage, &mut w, &mut map, &clock),
        Err(AttackError::StaleOwner)
    );
}

#[test]
fn chain_retired_target_generation_refuses_frozen_second_step() {
    use crate::creature_chain_attack::ChainOwner;
    use crate::foundation::owner_timer::VirtualOwnerClock;
    let (mut r, mut v, s, p, mut w, mut f, stamp) = setup_named("bony_sea_devil", 5);
    let (second, _) = chain_second(&mut r, &mut v, &mut w);
    let mut map = CurrentChainMap { missing: false };
    let mut chain = ChainOwner::new(&r, &f).expect("qualified fixture");
    let clock = VirtualOwnerClock::new(SemanticTimeMicros::from_micros(0));
    let damage = DamageSpellOwner::default();
    let token = chain
        .schedule(
            &r,
            &f,
            stamp,
            &s,
            &p,
            &mut w,
            &mut map,
            SemanticTimeMicros::from_micros(0),
        )
        .expect("qualified fixture");
    chain
        .run_due(&mut r, &mut f, &mut v, &damage, &mut w, &mut map, &clock)
        .expect("qualified fixture");
    r.remove_test_actor(second).expect("qualified fixture");
    clock.advance(50_000);
    let result = chain
        .run_due(&mut r, &mut f, &mut v, &damage, &mut w, &mut map, &clock)
        .expect("qualified fixture");
    assert_eq!(result[0].2, Err(AttackError::StaleTarget));
    assert_eq!(chain.receipts(token).expect("qualified fixture").len(), 2);
    assert!(
        chain
            .run_due(&mut r, &mut f, &mut v, &damage, &mut w, &mut map, &clock)
            .expect("qualified fixture")
            .is_empty()
    );
}
#[test]
fn native_presentation_only_produces_source_cues_geometry_without_hp_mp_commit() {
    let (mut r, mut v, s, p, mut w, f, stamp) = setup_named("apocalypse", 3);
    assert_eq!((s.minimum, s.maximum), (0, 0));
    let mut owner = DamageSpellOwner::default();
    let result = owner
        .execute(
            &mut r,
            &f,
            stamp,
            &mut v,
            &s,
            &p,
            &mut w,
            SemanticTimeMicros::from_micros(0),
        )
        .expect("qualified fixture");
    let event = result.presentation.as_ref().expect("qualified fixture");
    assert!(!event.tiles.is_empty());
    assert!(event.source.impact_cue.is_some());
    assert!(event.source.effects.iter().all(|e|matches!(e,ProjectV2AbilityEffect::Inline(i)if matches!(i.operation,crate::content::ProjectV2InlineEffectOperation::PresentationOnly))));
    let (revision, before) = crate::gameplay_transport::actor_spell::observe_vitals(
        &r,
        &v,
        p.target,
        w.facts.attack.session,
    )
    .expect("qualified fixture");
    assert_eq!((revision, before.health, before.mana), (1, 185, 90));
    assert_eq!(
        owner
            .execute(
                &mut r,
                &f,
                stamp,
                &mut v,
                &s,
                &p,
                &mut w,
                SemanticTimeMicros::from_micros(999)
            )
            .expect("qualified fixture"),
        result
    );
}
#[test]
fn fairy_combat_none_source_preserves_presentation_does_not_invent_ice_damage() {
    for index in [1, 2] {
        let (mut r, mut v, s, p, mut w, f, stamp) = setup_named("angry_sugar_fairy", index);
        assert!(s.source_none_correction);
        assert!(s.element.is_none());
        assert_eq!((s.minimum, s.maximum), (0, 0));
        let result = DamageSpellOwner::default()
            .execute(
                &mut r,
                &f,
                stamp,
                &mut v,
                &s,
                &p,
                &mut w,
                SemanticTimeMicros::from_micros(0),
            )
            .expect("qualified fixture");
        assert_eq!(result.requested, 0);
        let event = result.presentation.expect("qualified fixture");
        assert!(
            event
                .qualification
                .contains("SOURCE_COMBAT_NONE_NO_HP_CORRECTION")
        );
        assert!(event.source.effects.iter().all(|e|matches!(e,ProjectV2AbilityEffect::Inline(i)if matches!(i.operation,crate::content::ProjectV2InlineEffectOperation::PresentationOnly))));
        let (revision, current) = crate::gameplay_transport::actor_spell::observe_vitals(
            &r,
            &v,
            p.target,
            w.facts.attack.session,
        )
        .expect("qualified fixture");
        assert_eq!((revision, current.health, current.mana), (1, 185, 90));
    }
}
#[test]
fn presentation_current_tile_policy_unavailable_refuses_and_no_vital_commit() {
    let (mut r, mut v, s, p, mut w, f, stamp) = setup_named("apocalypse", 3);
    w.missing = true;
    let mut owner = DamageSpellOwner::default();
    assert_eq!(
        owner.execute(
            &mut r,
            &f,
            stamp,
            &mut v,
            &s,
            &p,
            &mut w,
            SemanticTimeMicros::from_micros(0)
        ),
        Err(AttackError::MissingCombatFacts)
    );
    let (revision, current) = crate::gameplay_transport::actor_spell::observe_vitals(
        &r,
        &v,
        p.target,
        w.facts.attack.session,
    )
    .expect("qualified fixture");
    assert_eq!((revision, current.health, current.mana), (1, 185, 90));
    w.missing = false;
    assert_eq!(
        owner.execute(
            &mut r,
            &f,
            stamp,
            &mut v,
            &s,
            &p,
            &mut w,
            SemanticTimeMicros::from_micros(2)
        ),
        Err(AttackError::MissingCombatFacts)
    );
}

#[test]
fn summer_current_paragon_fire_area_uses_runtime_fence_and_replays_without_damage() {
    qualify_current_spell_replay("radiant_paragon", 1);
}

#[test]
fn summer_current_paragon_fire_area_lethal_hit_retains_the_existing_death_receipt() {
    qualify_current_spell_lethal("radiant_paragon", 1);
}

#[test]
fn summer_current_templar_energy_area_uses_runtime_fence_and_replays_without_damage() {
    qualify_current_spell_replay("radiant_templar", 1);
}

#[test]
fn summer_current_templar_energy_area_lethal_hit_retains_the_existing_death_receipt() {
    qualify_current_spell_lethal("radiant_templar", 1);
}

#[test]
fn summer_current_templar_holy_target_uses_runtime_fence_and_replays_without_damage() {
    qualify_current_spell_replay("radiant_templar", 2);
}

#[test]
fn summer_current_templar_holy_target_lethal_hit_retains_the_existing_death_receipt() {
    qualify_current_spell_lethal("radiant_templar", 2);
}

#[test]
fn reference_level_party_area_attack_shares_base_roll_and_scales_each_player() {
    use crate::content::{
        ProjectV2Bounds, ProjectV2ReferenceLevelOverride, ProjectV2ReferenceLevelPartyMode as Mode,
    };
    use crate::creature_auto_attack::{
        DAMAGE_MULTIPLIER_SCALE, monster_reference_level_damage_multiplier,
    };
    for (mode, lookup, cap) in [
        (Mode::PerPlayer, true, Some(790)),
        (Mode::LowestMember, true, Some(790)),
        (Mode::LowestMember, false, Some(790)),
        (Mode::LowestMember, true, None),
    ] {
        let (mut runtime, _, mut source, proposal, mut world, fence, stamp) = setup();
        let mut states = ChannelSpellStates::default();
        let mut low_facts = FACTS;
        low_facts.level = 300;
        let mut high_facts = FACTS;
        high_facts.level = 800;
        states
            .initialize(
                &runtime,
                proposal.target,
                world.facts.attack.session,
                low_facts,
                (0, 0),
                oteryn_simulation_determinism::SemanticTimeMicros::from_micros(0),
            )
            .expect("low-level owned state");
        source.minimum = 10;
        source.maximum = 20;
        source.armor = false;
        source.reference_level = Some(900); // Explicit null area must override this default.
        let area = ProjectV2ReferenceLevelOverride {
            bounds: ProjectV2Bounds {
                min_x: 90,
                min_y: 90,
                max_x_exclusive: 111,
                max_y_exclusive: 111,
            },
            floor: 7,
            reference_level: cap,
            party_mode: mode,
            curve: vec![],
        };
        source.reference_level_overrides = vec![area.clone()];
        let session = GameSessionId::decode(&test_uuid(0x75)).expect("second session");
        let reservation = runtime.reserve_fresh_session(session).expect("reserve");
        let second = runtime.commit_fresh_session(reservation).expect("commit");
        let at = runtime
            .read_actor_position(proposal.target)
            .expect("target position")
            .position();
        runtime
            .initialize_source_pinned_lab_player_position(second, session, at)
            .expect("second position");
        states
            .initialize(
                &runtime,
                second,
                session,
                high_facts,
                (0, 0),
                oteryn_simulation_determinism::SemanticTimeMicros::from_micros(0),
            )
            .expect("second vitals");
        world.extra.push((second, session, DAMAGE_MULTIPLIER_SCALE));
        world
            .levels
            .insert(proposal.target.placement_identity(), low_facts.level);
        world
            .levels
            .insert(second.placement_identity(), high_facts.level);
        world.party_members = vec![proposal.target, second];
        world.party_area = lookup.then_some(area);
        let mut owner = DamageSpellOwner::default();
        let hit = owner
            .execute(
                &mut runtime,
                &fence,
                stamp,
                &mut states,
                &source,
                &proposal,
                &mut world,
                SemanticTimeMicros::from_micros(2_000_000),
            )
            .expect("party area hit");
        assert_eq!(hit.targets.len(), 2);
        for (actor, result) in &hit.targets {
            let level = if *actor == proposal.target || mode == Mode::LowestMember && lookup {
                300
            } else {
                800
            };
            let mut target_facts = world.facts.attack;
            target_facts.player_level = level;
            let multiplier = monster_reference_level_damage_multiplier(
                cap,
                &[],
                runtime
                    .read_actor_position(*actor)
                    .expect("position")
                    .position(),
                &target_facts,
            );
            let applied = result
                .as_ref()
                .expect("hit")
                .damage
                .expect("HP receipt")
                .applied;
            assert_eq!(
                u64::from(applied),
                u64::from(hit.requested) * u64::from(multiplier)
                    / u64::from(DAMAGE_MULTIPLIER_SCALE)
            );
        }
        let replay = owner
            .execute(
                &mut runtime,
                &fence,
                stamp,
                &mut states,
                &source,
                &proposal,
                &mut world,
                SemanticTimeMicros::from_micros(3_000_000),
            )
            .expect("replay");
        assert_eq!(hit, replay);
    }
}

#[test]
fn reference_level_observed_area_curves_reach_real_damage_dispatch() {
    use crate::content::{ProjectV2Bounds, ProjectV2ReferenceLevelOverride};
    let examples: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../docs/reference/monster-reference-level-observations.json"
    )))
    .expect("observed calibrations");
    for example in examples.as_array().expect("areas") {
        for observation in example["observations"].as_array().expect("observations") {
            let (mut runtime, mut states, mut source, proposal, mut world, fence, stamp) = setup();
            source.minimum = 100;
            source.maximum = 100;
            source.armor = false;
            source.reference_level_overrides = vec![ProjectV2ReferenceLevelOverride {
                bounds: ProjectV2Bounds {
                    min_x: 90,
                    min_y: 90,
                    max_x_exclusive: 111,
                    max_y_exclusive: 111,
                },
                floor: 7,
                reference_level: Some(
                    serde_json::from_value(example["reference_level"].clone()).expect("cap"),
                ),
                party_mode: Default::default(),
                curve: serde_json::from_value(example["curve"].clone()).expect("curve"),
            }];
            let cap = source.reference_level_overrides[0]
                .reference_level
                .expect("cap");
            let origin = runtime
                .read_actor_position(proposal.issuer)
                .expect("origin")
                .position();
            let at_deficit = |deficit| {
                let mut facts = world.facts.attack;
                facts.player_level = cap - deficit;
                crate::creature_auto_attack::monster_reference_level_damage_multiplier(
                    None,
                    &source.reference_level_overrides,
                    origin,
                    &facts,
                )
            };
            assert!(
                at_deficit(101) - at_deficit(100) > 3 * (at_deficit(100) - at_deficit(99)),
                "observed calibration accelerates at the soft-100 boundary"
            );
            world.facts.attack.player_level =
                serde_json::from_value(observation[0].clone()).expect("level");
            let hit = DamageSpellOwner::default()
                .execute(
                    &mut runtime,
                    &fence,
                    stamp,
                    &mut states,
                    &source,
                    &proposal,
                    &mut world,
                    SemanticTimeMicros::from_micros(2_000_000),
                )
                .expect("calibrated hit");
            assert_eq!(
                hit.targets[0]
                    .1
                    .as_ref()
                    .expect("hit")
                    .damage
                    .expect("HP receipt")
                    .applied,
                100 + observation[1].as_u64().expect("extra ppm") as u32 / 10_000
            );
        }
    }
}

#[test]
fn dmg3_earth_death_target_sources_read_protection_and_replay() {
    use crate::content::{ReferenceRationalPercent, ReferenceResistanceKind as Kind};
    for (name, index, element) in [
        ("branchy_crawler", 1, Kind::Earth),
        ("brachiodemon", 3, Kind::Death),
    ] {
        qualify_current_spell_replay(name, index);
        let (mut runtime, mut vitals, source, proposal, mut world, _, _) = setup_named(name, index);
        let mut state = vitals
            .read_owned_player_state_test_snapshot(
                &runtime,
                proposal.target,
                world.facts.attack.session,
            )
            .expect("state")
            .clone();
        state.install_equipped_element_protection(
            element,
            Some(ReferenceRationalPercent {
                numerator: 100,
                denominator: 1,
            }),
        );
        world.facts.equipment_protection = Some(ReferenceRationalPercent {
            numerator: 3,
            denominator: 1,
        });
        assert_eq!(
            world.facts.mitigate_damage(11),
            Some(11),
            "truncate absorbed damage once"
        );
        assert_eq!(world.facts.mitigate_damage(101), Some(98));
        world.facts.equipment_protection = state.equipped_element_protection(element);
        let stamp = runtime.issue_owner_work().expect("work");
        let mut spells = DamageSpellOwner::default();
        let before = crate::gameplay_transport::actor_spell::observe_vitals(
            &runtime,
            &vitals,
            proposal.target,
            world.facts.attack.session,
        )
        .expect("state");
        spells
            .execute_current_target_damage(
                &mut runtime,
                stamp,
                &mut vitals,
                &source,
                &proposal,
                &mut world,
                SemanticTimeMicros::from_micros(2_000_000),
            )
            .expect("protected source");
        assert_eq!(
            crate::gameplay_transport::actor_spell::observe_vitals(
                &runtime,
                &vitals,
                proposal.target,
                world.facts.attack.session
            )
            .expect("state"),
            before
        );
    }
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

/// A native scheduled cast reaches the real HP owner with the session's durable selection
/// projection. The actual map admission owns frame qualification; this fixture supplies it.
#[test]
fn hazard_monster_spell_uses_current_zone_frame_rounding_and_replay() {
    for (at, frame, expected) in [
        (
            MovementLocalPosition {
                x: 33502,
                y: 32740,
                floor: 13,
            },
            "oteryn:frame/world-bundle-v3",
            5,
        ),
        (
            MovementLocalPosition {
                x: 33502,
                y: 32740,
                floor: 13,
            },
            "engineering-frame",
            4,
        ),
        (
            MovementLocalPosition {
                x: 33640,
                y: 32920,
                floor: 15,
            },
            "oteryn:frame/world-bundle-v3",
            4,
        ),
        (
            MovementLocalPosition {
                x: 33502,
                y: 32740,
                floor: -13,
            },
            "oteryn:frame/world-bundle-v3",
            4,
        ),
    ] {
        let (mut runtime, mut states, mut source, proposal, mut world, fence, stamp) =
            setup_named_at("1st_mate_ratticus", 1, at);
        qualify_hazard_monster(
            &mut runtime,
            proposal.issuer,
            "oteryn:creature.1st_mate_ratticus",
        );
        let session = world.facts.attack.session;
        runtime
            .install_hazard_level(proposal.target, session, 12)
            .expect("selected level");
        runtime
            .install_hazard_world_frame(proposal.target, session, frame)
            .expect("frame projection");
        // A critical from another attack owner suppresses this spell's critical, not its boost.
        runtime
            .record_hazard_critical(proposal.target, session, 1_000_000)
            .expect("shared critical clock");
        source.minimum = 9;
        source.maximum = 9;
        source.reference_level = None;
        source.critical = None;
        world.facts.multiplier_ppm = 500_000;
        let mut owner = DamageSpellOwner::default();
        let hit = owner
            .execute(
                &mut runtime,
                &fence,
                stamp,
                &mut states,
                &source,
                &proposal,
                &mut world,
                SemanticTimeMicros::from_micros(2_000_000),
            )
            .expect("native spell cast");
        let receipt = hit.targets[0]
            .1
            .as_ref()
            .expect("target")
            .damage
            .expect("real HP receipt");
        assert_eq!(receipt.applied, expected);
        assert_eq!(receipt.health_after, FACTS.max_health - expected);
        assert_eq!(
            runtime.last_hazard_critical_us(proposal.target, session),
            Some(1_000_000)
        );
        assert_eq!(
            owner
                .execute(
                    &mut runtime,
                    &fence,
                    stamp,
                    &mut states,
                    &source,
                    &proposal,
                    &mut world,
                    SemanticTimeMicros::from_micros(9_000_000)
                )
                .expect("retry"),
            hit
        );
        assert_eq!(
            runtime.last_hazard_critical_us(proposal.target, session),
            Some(1_000_000)
        );
    }
}

#[test]
fn hazard_critical_window_is_shared_and_bound_to_the_exact_player_session() {
    use oteryn_gameplay_combat::hazard::incoming_damage;
    let at = MovementLocalPosition {
        x: 33502,
        y: 32740,
        floor: 13,
    };
    let (mut runtime, _, _, proposal, world, _, _) = setup_named_at("1st_mate_ratticus", 1, at);
    qualify_hazard_monster(
        &mut runtime,
        proposal.issuer,
        "oteryn:creature.1st_mate_ratticus",
    );
    let session = world.facts.attack.session;
    runtime
        .install_hazard_level(proposal.target, session, 12)
        .expect("selected level");
    runtime
        .install_hazard_world_frame(proposal.target, session, "oteryn:frame/world-bundle-v3")
        .expect("source frame");
    let first =
        incoming_damage(&runtime, &world.facts.attack, 9, 0, 1_000_000, false).expect("first hit");
    assert!(first.critical);
    assert_eq!(first.amount, 18); // ceil(ceil(9 * 1.5275) * 1.24)
    runtime
        .record_hazard_critical(proposal.target, session, 1_000_000)
        .expect("committed hit");
    let next = incoming_damage(&runtime, &world.facts.attack, 9, 0, 2_999_999, false)
        .expect("inside interval");
    assert!(!next.critical);
    assert_eq!(next.amount, 12);
    assert!(
        incoming_damage(&runtime, &world.facts.attack, 9, 0, 3_000_000, false)
            .expect("exact interval")
            .critical
    );
    assert!(
        !incoming_damage(&runtime, &world.facts.attack, 9, 0, 3_000_000, true)
            .expect("already critical")
            .critical
    );
    assert_eq!(
        incoming_damage(&runtime, &world.facts.attack, 0, 0, 3_000_000, false).expect("zero"),
        oteryn_gameplay_combat::hazard::IncomingHazardDamage {
            amount: 0,
            critical: false
        }
    );
    let stale = GameSessionId::decode(&test_uuid(0x72)).expect("different session");
    assert!(
        runtime
            .record_hazard_critical(proposal.target, stale, 4_000_000)
            .is_err()
    );
    assert_eq!(
        runtime.last_hazard_critical_us(proposal.target, stale),
        None
    );
    assert!(!runtime.hazard_world_frame(proposal.target, stale));
    assert_eq!(
        runtime.last_hazard_critical_us(proposal.target, session),
        Some(1_000_000)
    );
}

#[test]
fn hazard_mana_drain_never_gains_hp_damage_or_consumes_critical_window() {
    let at = MovementLocalPosition {
        x: 33502,
        y: 32740,
        floor: 13,
    };
    let (mut runtime, mut states, mut source, proposal, mut world, fence, stamp) =
        setup_named_at("an_astral_glyph", 3, at);
    qualify_hazard_monster(
        &mut runtime,
        proposal.issuer,
        "oteryn:creature.an_astral_glyph",
    );
    let session = world.facts.attack.session;
    runtime
        .install_hazard_level(proposal.target, session, 12)
        .expect("selected level");
    runtime
        .install_hazard_world_frame(proposal.target, session, "oteryn:frame/world-bundle-v3")
        .expect("source frame");
    source.minimum = 9;
    source.maximum = 9;
    source.element = Some("mana_drain".into());
    source.reference_level = None;
    source.critical = None;
    let hit = DamageSpellOwner::default()
        .execute(
            &mut runtime,
            &fence,
            stamp,
            &mut states,
            &source,
            &proposal,
            &mut world,
            SemanticTimeMicros::from_micros(2_000_000),
        )
        .expect("mana drain");
    let target = hit.targets[0].1.as_ref().expect("target");
    assert!(target.damage.is_none());
    assert_eq!(target.mana.expect("MP receipt").applied, 9);
    assert_eq!(
        runtime.last_hazard_critical_us(proposal.target, session),
        None
    );
}

#[test]
fn monster_area_invisible_bystander_keeps_damage_conditions_protections_and_replay() {
    // Crystal 201189f combat.cpp:1626-1658 enumerates area recipients without
    // applying AI target-acquisition visibility to every affected tile occupant.
    for (name, index) in [("1st_mate_ratticus", 1), ("abyssador", 1)] {
        for protection in 0..3 {
            let (mut runtime, mut states, source, proposal, mut world, _, _) =
                setup_named(name, index);
            assert!(source.area.is_some(), "actual source area");
            world.facts.condition_policy = Some(CurrentConditionPolicy {
                immunities: vec![],
                base_speed: 180,
            });
            let (bystander, session) = chain_second(&mut runtime, &mut states, &mut world);
            world.invisible.insert(bystander.placement_identity());
            assert!(
                world.facts.attack.visible,
                "the selected target remains visible"
            );
            match protection {
                1 => world.facts.attack.target_pz = true,
                2 => world.facts.attack.target_protected = true,
                _ => {}
            }
            let stamp = runtime.issue_owner_work().expect("current area work");
            install_recipient_invisibility(&runtime, &mut states, bystander, session, stamp);
            let before = states
                .read_owned_player_state_test_snapshot(&runtime, bystander, session)
                .expect("actual bystander before the cast")
                .clone();
            let mut owner = DamageSpellOwner::default();
            let first = owner
                .execute_current(
                    &mut runtime,
                    stamp,
                    &mut states,
                    &source,
                    &proposal,
                    &mut world,
                    SemanticTimeMicros::from_micros(2_000_000),
                )
                .expect("actual scheduled area source");
            let applied = states
                .read_owned_player_state_test_snapshot(&runtime, bystander, session)
                .expect("actual bystander after the cast")
                .clone();
            if protection == 0 {
                assert_eq!(
                    first.targets.len(),
                    2,
                    "visible target and invisible bystander"
                );
                let hit = first
                    .targets
                    .iter()
                    .find(|(actor, _)| *actor == bystander)
                    .expect("invisible bystander is an area recipient")
                    .1
                    .as_ref()
                    .expect("actual bystander owner receipt");
                if source.conditions.is_empty() {
                    assert!(hit.damage.is_some_and(|damage| damage.applied > 0));
                    assert!(applied.vitals().health < before.vitals().health);
                } else {
                    assert!(hit.condition_only_applied);
                    for condition in &source.conditions {
                        assert!(
                            applied
                                .owned_conditions()
                                .get(condition.condition_type().conflict_key())
                                .is_some()
                        );
                    }
                    assert_eq!(applied.vitals(), before.vitals());
                }
            } else {
                assert!(
                    first.targets.is_empty(),
                    "current combat protection still applies"
                );
                assert_eq!(applied, before);
            }
            assert_eq!(
                owner
                    .execute_current(
                        &mut runtime,
                        stamp,
                        &mut states,
                        &source,
                        &proposal,
                        &mut world,
                        SemanticTimeMicros::from_micros(9_000_000),
                    )
                    .expect("retained area occurrence"),
                first
            );
            assert_eq!(
                states.read_owned_player_state_test_snapshot(&runtime, bystander, session),
                Some(&applied),
                "replay cannot apply area damage or conditions twice"
            );
        }
    }
}

#[test]
fn monster_direct_invisible_target_keeps_visibility_gate_and_replay() {
    let (mut runtime, mut states, source, proposal, mut world, _, _) = setup_named("hunter", 1);
    assert!(source.area.is_none());
    assert!(source.chain.is_none());
    world.invisible.insert(proposal.target.placement_identity());
    let stamp = runtime.issue_owner_work().expect("current direct work");
    install_recipient_invisibility(
        &runtime,
        &mut states,
        proposal.target,
        world.facts.attack.session,
        stamp,
    );
    let before = states
        .read_owned_player_state_test_snapshot(
            &runtime,
            proposal.target,
            world.facts.attack.session,
        )
        .expect("actual direct target before refusal")
        .clone();
    let mut owner = DamageSpellOwner::default();
    let first = owner
        .execute_current(
            &mut runtime,
            stamp,
            &mut states,
            &source,
            &proposal,
            &mut world,
            SemanticTimeMicros::from_micros(2_000_000),
        )
        .expect("invisible direct target is excluded");
    assert!(first.targets.is_empty());
    assert_eq!(
        owner
            .execute_current(
                &mut runtime,
                stamp,
                &mut states,
                &source,
                &proposal,
                &mut world,
                SemanticTimeMicros::from_micros(9_000_000),
            )
            .expect("retained direct-target refusal"),
        first
    );
    assert_eq!(
        states.read_owned_player_state_test_snapshot(
            &runtime,
            proposal.target,
            world.facts.attack.session
        ),
        Some(&before)
    );
}

#[test]
fn monster_direct_current_sources_replay_real_damage_and_owned_conditions() {
    for (name, index) in [
        ("hunter", 1),
        ("radiant_acolyte", 1),
        ("abyssador", 1),
        ("blightwalker", 3),
    ] {
        let (mut runtime, mut vitals, source, proposal, mut world, _, _) = setup_named(name, index);
        world.facing = Some(Facing::West);
        world.facts.condition_policy = Some(CurrentConditionPolicy {
            immunities: vec![],
            base_speed: 180,
        });
        let session = world.facts.attack.session;
        let stamp = runtime.issue_owner_work().expect("current owner work");
        let mut owner = DamageSpellOwner::default();
        let first = owner
            .execute_current(
                &mut runtime,
                stamp,
                &mut vitals,
                &source,
                &proposal,
                &mut world,
                SemanticTimeMicros::from_micros(2_000_000),
            )
            .expect("generic source reaches existing current owners");
        assert_eq!(first.targets.len(), 1, "{name} source target");
        let target = first.targets[0].1.as_ref().expect("real player commit");
        if source.maximum == 0 {
            assert!(
                target.condition_only_applied,
                "{name} condition-only source"
            );
            assert!(target.damage.is_none());
        } else {
            assert!(target.damage.is_some(), "{name} primary source damage");
        }
        let committed = vitals
            .read_owned_player_state_test_snapshot(&runtime, proposal.target, session)
            .expect("committed player")
            .clone();
        for definition in &source.conditions {
            assert!(
                committed
                    .owned_conditions()
                    .get(definition.condition_type().conflict_key())
                    .is_some(),
                "{name} source condition is installed in the actual owned store"
            );
        }
        assert_eq!(
            owner
                .execute_current(
                    &mut runtime,
                    stamp,
                    &mut vitals,
                    &source,
                    &proposal,
                    &mut world,
                    SemanticTimeMicros::from_micros(9_000_000),
                )
                .expect("retained source occurrence"),
            first,
        );
        assert_eq!(
            vitals
                .read_owned_player_state_test_snapshot(&runtime, proposal.target, session)
                .expect("unchanged player on replay"),
            &committed,
        );
        runtime.retire_owner_cycle();
        assert_eq!(
            owner.execute_current(
                &mut runtime,
                stamp,
                &mut vitals,
                &source,
                &proposal,
                &mut world,
                SemanticTimeMicros::from_micros(10_000_000),
            ),
            Err(AttackError::StaleOwner),
        );
    }
}

#[test]
fn monster_current_composite_keeps_typed_death_resistance_conditions_and_replay() {
    let (mut runtime, mut vitals, mut source, proposal, mut world, _, _) =
        setup_named("blightwalker", 3);
    // Explicit numerical fixture: keep the admitted source/condition path, with
    // fixed 101 damage so the existing 1.01% Death resistance has a visible effect.
    source.minimum = 101;
    source.maximum = 101;
    source.armor = false;
    assert_eq!(source.element.as_deref(), Some("death"));
    assert!(!source.conditions.is_empty());
    world.facing = Some(Facing::West);
    world.facts.condition_policy = Some(CurrentConditionPolicy {
        immunities: vec![],
        base_speed: 180,
    });
    let session = world.facts.attack.session;
    let mut player = crate::spell::cast::PlayerSpellState::new(
        crate::spell::cast::CharacterCastFacts {
            level: 500,
            ..FACTS
        },
        0,
        0,
    )
    .expect("eligible numerical fixture");
    player
        .apply_owner_promotion_transition(true, true, Some(10_000_000))
        .expect("current promoted Premium player");
    let mut effects = oteryn_gameplay_progression::wheel_effects::WheelRuntimeEffects::default();
    effects
        .sockets
        .gem_values_milli
        .insert(("Death Resistance".into(), "".into()), 1_010);
    player.install_wheel_effects(effects);
    assert!(player.wheel_effects_at(2_000_000).is_some());
    assert_eq!(
        player.after_player_block(
            101,
            crate::player_lethal::PlayerHitKind::Death,
            0,
            2_000_000
        ),
        Some(99)
    );
    world.facts.attack.player_level = 500;
    world.facts.attack.revision = player.revision();
    let before_revision = player.revision();
    let health = player.vitals().health;
    assert!(vitals.replace_owned_player_state_test_fixture(
        &runtime,
        proposal.target,
        session,
        player
    ));
    let stamp = runtime.issue_owner_work().expect("current work");
    let mut owner = DamageSpellOwner::default();
    let first = owner
        .execute_current(
            &mut runtime,
            stamp,
            &mut vitals,
            &source,
            &proposal,
            &mut world,
            SemanticTimeMicros::from_micros(2_000_000),
        )
        .expect("typed composite through actual damage owner");
    let receipt = first.targets[0]
        .1
        .as_ref()
        .expect("owned target")
        .damage
        .expect("HP receipt");
    assert_eq!(receipt.applied, 99);
    assert_eq!(receipt.vitals_revision, before_revision + 1);
    assert_eq!(receipt.health_after, health - 99);
    let committed = vitals
        .read_owned_player_state_test_snapshot(&runtime, proposal.target, session)
        .expect("committed player")
        .clone();
    assert_eq!(committed.revision(), receipt.vitals_revision);
    for definition in &source.conditions {
        assert!(
            committed
                .owned_conditions()
                .get(definition.condition_type().conflict_key())
                .is_some()
        );
    }
    assert_eq!(
        owner
            .execute_current(
                &mut runtime,
                stamp,
                &mut vitals,
                &source,
                &proposal,
                &mut world,
                SemanticTimeMicros::from_micros(3_000_000),
            )
            .expect("replay"),
        first
    );
    assert_eq!(
        vitals.read_owned_player_state_test_snapshot(&runtime, proposal.target, session),
        Some(&committed)
    );
    runtime.retire_owner_cycle();
    assert_eq!(
        owner.execute_current(
            &mut runtime,
            stamp,
            &mut vitals,
            &source,
            &proposal,
            &mut world,
            SemanticTimeMicros::from_micros(4_000_000),
        ),
        Err(AttackError::StaleOwner)
    );
}

#[test]
fn monster_direct_current_missing_policy_and_protection_do_not_mutate_player() {
    for mode in 0..3 {
        let (mut runtime, mut vitals, source, proposal, mut world, _, _) =
            setup_named("abyssador", 1);
        let session = world.facts.attack.session;
        let before = vitals
            .read_owned_player_state_test_snapshot(&runtime, proposal.target, session)
            .expect("player before refusal")
            .clone();
        match mode {
            0 => world.missing = true,
            1 => world.facts.condition_policy = None,
            _ => world.facts.attack.target_protected = true,
        }
        let stamp = runtime.issue_owner_work().expect("current owner work");
        let result = DamageSpellOwner::default().execute_current(
            &mut runtime,
            stamp,
            &mut vitals,
            &source,
            &proposal,
            &mut world,
            SemanticTimeMicros::from_micros(2_000_000),
        );
        if mode == 2 {
            assert!(
                result
                    .expect("protected target is excluded")
                    .targets
                    .is_empty()
            );
        } else {
            assert_eq!(result, Err(AttackError::MissingCombatFacts));
        }
        assert_eq!(
            vitals
                .read_owned_player_state_test_snapshot(&runtime, proposal.target, session)
                .expect("refused player unchanged"),
            &before,
        );
    }
}

#[test]
fn monster_source_geometry_shares_target_caster_and_direction_centers() {
    use crate::content::ProjectV2AbilityArea;
    let (_, _, mut source, _, _, _, _) = setup();
    let from = MovementLocalPosition {
        x: 100,
        y: 100,
        floor: 7,
    };
    let to = MovementLocalPosition {
        x: 104,
        y: 101,
        floor: 7,
    };
    // Geometry probes retain no authority and commit no source effects.
    source.area = None;
    assert_eq!(
        source.target_tiles(from, to, None).expect("direct tile"),
        vec![(104, 101, 7)]
    );
    source.area = Some(ProjectV2AbilityArea::Circle { radius_tiles: 2 });
    source.needs_target = true;
    source.needs_direction = false;
    assert_eq!(
        source.cast_center(from, to, None).expect("target center"),
        to
    );
    let mut tiles = source.target_tiles(from, to, None).expect("source radius2");
    tiles.sort_unstable();
    assert_eq!(
        tiles,
        vec![
            (103, 101, 7),
            (104, 100, 7),
            (104, 101, 7),
            (104, 102, 7),
            (105, 101, 7)
        ]
    );
    source.needs_target = false;
    assert_eq!(
        source.cast_center(from, to, None).expect("caster center"),
        from
    );
    source.needs_direction = true;
    source.area = Some(ProjectV2AbilityArea::Beam {
        length_tiles: 3,
        spread_tiles: 0,
    });
    let mut tiles = source
        .target_tiles(from, to, Some(Facing::East))
        .expect("source beam");
    tiles.sort_unstable();
    assert_eq!(tiles, vec![(101, 100, 7), (102, 100, 7), (103, 100, 7)]);
    assert_eq!(
        source.target_tiles(from, to, None),
        Err(AttackError::MissingCombatFacts)
    );
    assert_eq!(
        source.target_tiles(
            from,
            MovementLocalPosition { floor: 8, ..to },
            Some(Facing::East)
        ),
        Err(AttackError::OutOfRange)
    );
    assert_eq!(
        source.cast_center(
            MovementLocalPosition {
                x: i32::MAX,
                ..from
            },
            to,
            Some(Facing::East)
        ),
        Err(AttackError::NumericOverflow)
    );
}

#[test]
fn monster_current_variant_uses_one_source_child_for_geometry_commit_and_replay() {
    let packet = native_variant_packet();
    let case = packet["cases"]
        .as_array()
        .expect("native variant cases")
        .iter()
        .find(|case| case["creature"]["key"] == "oteryn:creature.barbarian_brutetamer")
        .expect("native barbarian variant");
    let index = case["entry"].as_u64().expect("source entry") as usize;
    let (mut runtime, mut vitals, source, proposal, mut world, _, _) =
        setup_named("barbarian_brutetamer", index);
    world.facing = Some(Facing::West);
    world.facts.condition_policy = Some(CurrentConditionPolicy {
        immunities: vec![],
        base_speed: 180,
    });
    let (selected, child) = source
        .selected_variant(&proposal)
        .expect("source selector")
        .expect("variant selected");
    let child_identity = child.variant_child.clone().expect("source child identity");
    let from = runtime
        .read_actor_position(proposal.issuer)
        .expect("issuer position")
        .position();
    let to = runtime
        .read_actor_position(proposal.target)
        .expect("target position")
        .position();
    let tiles = child
        .target_tiles(from, to, world.facing)
        .expect("selected child geometry");
    assert!(tiles.contains(&(to.x, to.y, to.floor)));
    let stamp = runtime.issue_owner_work().expect("current owner work");
    let mut owner = DamageSpellOwner::default();
    let first = owner
        .execute_current(
            &mut runtime,
            stamp,
            &mut vitals,
            &source,
            &proposal,
            &mut world,
            SemanticTimeMicros::from_micros(2_000_000),
        )
        .expect("current variant owner");
    let receipt = first
        .source_variant
        .as_ref()
        .expect("retained selector receipt");
    assert_eq!((receipt.index, &receipt.child), (selected, &child_identity));
    assert_eq!(receipt.parent, proposal.ability);
    assert_eq!(first.targets.len(), 1);
    assert!(
        first.targets[0]
            .1
            .as_ref()
            .expect("current player condition")
            .condition_only_applied
    );
    let session = world.facts.attack.session;
    let committed = vitals
        .read_owned_player_state_test_snapshot(&runtime, proposal.target, session)
        .expect("committed variant condition")
        .clone();
    assert_eq!(
        owner
            .execute_current(
                &mut runtime,
                stamp,
                &mut vitals,
                &source,
                &proposal,
                &mut world,
                SemanticTimeMicros::from_micros(9_000_000),
            )
            .expect("variant replay"),
        first
    );
    assert_eq!(
        vitals
            .read_owned_player_state_test_snapshot(&runtime, proposal.target, session)
            .expect("same condition state"),
        &committed
    );
}

#[test]
fn monster_current_windup_uses_due_owner_and_revalidates_policy() {
    for mode in 0..4 {
        let (mut runtime, mut vitals, source, proposal, mut world, _, _) = windup_setup();
        let stamp = runtime.issue_owner_work().expect("current windup work");
        let session = world.facts.attack.session;
        let before = vitals
            .read_owned_player_state_test_snapshot(&runtime, proposal.target, session)
            .expect("owned player before windup")
            .clone();
        let mut owner = DamageSpellOwner::default();
        let start = owner
            .execute_current(
                &mut runtime,
                stamp,
                &mut vitals,
                &source,
                &proposal,
                &mut world,
                SemanticTimeMicros::from_micros(2_000_000),
            )
            .expect("current source windup");
        assert!(start.targets.is_empty());
        assert_eq!(
            owner.next_windup_due_time().expect("actual timer").get(),
            4_000_000
        );
        let pending = owner.pending_windups();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].1.target, proposal.target);
        assert_eq!(pending[0].2, session);
        assert_eq!(pending[0].3.get(), 4_000_000);
        assert_eq!(
            owner
                .execute_current(
                    &mut runtime,
                    stamp,
                    &mut vitals,
                    &source,
                    &proposal,
                    &mut world,
                    SemanticTimeMicros::from_micros(3_000_000),
                )
                .expect("start replay"),
            start
        );
        let clock = crate::foundation::owner_timer::VirtualOwnerClock::new(
            SemanticTimeMicros::from_micros(3_999_999),
        );
        assert!(
            owner
                .run_windup_due_current(&mut runtime, stamp, &mut vitals, &mut world, &clock)
                .expect("not due")
                .is_empty()
        );
        match mode {
            1 => world.facts.attack.target_pz = true,
            2 => world.missing = true,
            3 => {
                runtime
                    .remove_test_actor(proposal.issuer)
                    .expect("source removed before due");
            }
            _ => {}
        }
        clock.advance(1);
        let fired = owner
            .run_windup_due_current(&mut runtime, stamp, &mut vitals, &mut world, &clock)
            .expect("current due lane");
        assert_eq!(fired.len(), 1);
        match mode {
            0 => assert!(
                fired[0].1.as_ref().expect("due cast").targets[0]
                    .1
                    .as_ref()
                    .expect("current condition")
                    .condition_only_applied
            ),
            1 => assert!(
                fired[0]
                    .1
                    .as_ref()
                    .expect("protected target skip")
                    .targets
                    .is_empty()
            ),
            2 => assert_eq!(fired[0].1, Err(AttackError::MissingCombatFacts)),
            _ => assert_eq!(fired[0].1, Err(AttackError::StaleIssuer)),
        }
        assert_eq!(owner.next_windup_due_time(), None);
        assert!(owner.pending_windups().is_empty());
        let committed = vitals
            .read_owned_player_state_test_snapshot(&runtime, proposal.target, session)
            .expect("owned player after windup")
            .clone();
        if mode == 0 {
            assert_eq!(committed.revision(), before.revision() + 1);
            assert_eq!(committed.vitals(), before.vitals());
        } else {
            assert_eq!(committed, before);
        }
        assert!(
            owner
                .run_windup_due_current(&mut runtime, stamp, &mut vitals, &mut world, &clock)
                .expect("due replay empty")
                .is_empty()
        );
        assert_eq!(
            vitals
                .read_owned_player_state_test_snapshot(&runtime, proposal.target, session)
                .expect("replayed store"),
            &committed
        );
    }
}

fn install_recipient_invisibility(
    runtime: &ChannelRuntimeV1,
    vitals: &mut ChannelSpellStates,
    actor: ExactActorRef,
    session: GameSessionId,
    stamp: RuntimeWorkStamp,
) {
    let root = GameplayDecisionRoot::from_bytes(runtime.content_pin().server_artifact_digest());
    let invisible = oteryn_gameplay_foundation::foundation::condition::ConditionDefinition::new(
        "test.source.recipient.invisible",
        1,
        oteryn_gameplay_domain::domain::condition::ConditionValues::Invisible { duration_ms: 5000 },
    )
    .expect("qualified invisibility");
    let facts = oteryn_gameplay_foundation::foundation::condition::ApplicationFacts {
        now: 1_000_000,
        base_speed: 180,
        mana_shield_capacity: 0,
        target_reentry_protected: false,
        source_reentry_protected: false,
        target_is_player: true,
        decision_root: &root,
        occurrence: DecisionOccurrenceId::from_bytes([92; 16]),
    };
    assert!(vitals.install_owned_player_self_use_test_condition(
        runtime,
        runtime.owner_fence().expect("current owner"),
        stamp,
        actor,
        session,
        &invisible,
        &facts,
    ));
    assert_eq!(
        vitals.native_actor_invisible(
            runtime,
            actor,
            Some(session),
            oteryn_simulation_determinism::SemanticTimeMicros::from_micros(2_000_000),
        ),
        Some(true)
    );
}

#[test]
fn monster_current_chain_still_requires_visible_initial_target() {
    use crate::creature_chain_attack::ChainOwner;
    let (mut runtime, mut vitals, source, proposal, mut world, _, _) =
        setup_named("bony_sea_devil", 5);
    let session = world.facts.attack.session;
    let stamp = runtime.issue_owner_work().expect("current chain work");
    install_recipient_invisibility(&runtime, &mut vitals, proposal.target, session, stamp);
    world.invisible.insert(proposal.target.placement_identity());
    let before = vitals
        .read_owned_player_state_test_snapshot(&runtime, proposal.target, session)
        .expect("invisible initial player")
        .clone();
    let mut map = CurrentChainMap { missing: false };
    let mut chain = ChainOwner::new_current(&runtime).expect("current chain owner");
    let now = SemanticTimeMicros::from_micros(2_000_000);
    assert_eq!(
        chain.schedule_current(
            &runtime, stamp, &source, &proposal, &mut world, &mut map, now,
        ),
        Err(AttackError::StaleTarget)
    );
    // Acquiring visibility later cannot turn the refused occurrence into a cast.
    world.invisible.clear();
    assert_eq!(
        chain.schedule_current(
            &runtime, stamp, &source, &proposal, &mut world, &mut map, now,
        ),
        Err(AttackError::StaleTarget)
    );
    assert_eq!(chain.next_due_time(), None);
    assert!(chain.pending_sources().expect("no pending cast").is_empty());
    assert_eq!(
        vitals
            .read_owned_player_state_test_snapshot(&runtime, proposal.target, session)
            .expect("unchanged invisible initial player"),
        &before
    );
}

#[test]
fn monster_current_chain_keeps_exact_recipients_due_time_and_live_policy() {
    use crate::creature_chain_attack::ChainOwner;
    use crate::foundation::owner_timer::{OwnerClock, VirtualOwnerClock};
    for mode in 0..3 {
        let (mut runtime, mut vitals, source, proposal, mut world, _, _) =
            setup_named("bony_sea_devil", 5);
        let (second, session) = chain_second(&mut runtime, &mut vitals, &mut world);
        let mut map = CurrentChainMap { missing: false };
        let stamp = runtime.issue_owner_work().expect("current chain work");
        // Crystal combat.cpp:1980-1984 does not require a visible secondary hop.
        // Install the real owned condition, then project its independent combat fact.
        install_recipient_invisibility(&runtime, &mut vitals, second, session, stamp);
        world.invisible.insert(second.placement_identity());
        let mut chain = ChainOwner::new_current(&runtime).expect("current chain owner");
        let damage = DamageSpellOwner::default();
        let clock = VirtualOwnerClock::new(SemanticTimeMicros::from_micros(2_000_000));
        let token = chain
            .schedule_current(
                &runtime,
                stamp,
                &source,
                &proposal,
                &mut world,
                &mut map,
                clock.now(),
            )
            .expect("current source chain");
        assert_eq!(
            chain
                .schedule_current(
                    &runtime,
                    stamp,
                    &source,
                    &proposal,
                    &mut world,
                    &mut map,
                    clock.now(),
                )
                .expect("schedule replay"),
            token
        );
        assert_eq!(chain.next_due_time(), Some(clock.now()));
        let first = chain
            .run_due_current(
                &mut runtime,
                stamp,
                &mut vitals,
                &damage,
                &mut world,
                &mut map,
                &clock,
            )
            .expect("first exact target");
        assert_eq!(first.len(), 1);
        assert!(
            first[0].2.as_ref().expect("first hit").targets[0]
                .1
                .as_ref()
                .expect("first damage")
                .damage
                .expect("damage receipt")
                .applied
                > 0
        );
        assert_eq!(
            chain.next_due_time().expect("second deadline").get(),
            2_050_000
        );
        let pending = chain.pending_sources().expect("next source metadata");
        assert_eq!(pending.len(), 1);
        assert_eq!(
            (pending[0].proposal.target, pending[0].session),
            (second, session)
        );
        assert_eq!(pending[0].due.get(), 2_050_000);
        let before = vitals
            .read_owned_player_state_test_snapshot(&runtime, second, session)
            .expect("second store before due")
            .clone();
        clock.advance(49_999);
        assert!(
            chain
                .run_due_current(
                    &mut runtime,
                    stamp,
                    &mut vitals,
                    &damage,
                    &mut world,
                    &mut map,
                    &clock,
                )
                .expect("second not yet due")
                .is_empty()
        );
        if mode == 1 {
            map.missing = true;
        }
        if mode == 2 {
            world.facts.attack.target_protected = true;
        }
        clock.advance(1);
        let next = chain
            .run_due_current(
                &mut runtime,
                stamp,
                &mut vitals,
                &damage,
                &mut world,
                &mut map,
                &clock,
            )
            .expect("due step");
        assert_eq!(next.len(), 1);
        match mode {
            0 => assert!(
                next[0].2.as_ref().expect("second hit").targets[0]
                    .1
                    .as_ref()
                    .expect("second damage")
                    .damage
                    .expect("second receipt")
                    .applied
                    > 0
            ),
            1 => assert_eq!(next[0].2, Err(AttackError::MissingCombatFacts)),
            _ => assert!(
                next[0]
                    .2
                    .as_ref()
                    .expect("protected skip")
                    .targets
                    .is_empty()
            ),
        }
        assert_eq!(
            chain.receipts(token).expect("retained step receipts").len(),
            2
        );
        assert_eq!(chain.next_due_time(), None);
        assert!(
            chain
                .pending_sources()
                .expect("finished metadata")
                .is_empty()
        );
        let committed = vitals
            .read_owned_player_state_test_snapshot(&runtime, second, session)
            .expect("second store after due")
            .clone();
        if mode == 0 {
            assert_ne!(committed, before);
        } else {
            assert_eq!(committed, before);
        }
        map.missing = false;
        world.facts.attack.target_protected = false;
        assert!(
            chain
                .run_due_current(
                    &mut runtime,
                    stamp,
                    &mut vitals,
                    &damage,
                    &mut world,
                    &mut map,
                    &clock,
                )
                .expect("no repeated step")
                .is_empty()
        );
        assert_eq!(
            vitals
                .read_owned_player_state_test_snapshot(&runtime, second, session)
                .expect("same retained state"),
            &committed
        );
    }
}

#[test]
fn monster_current_chain_retired_owner_cannot_consume_pending_step() {
    use crate::creature_chain_attack::ChainOwner;
    use crate::foundation::owner_timer::{OwnerClock, VirtualOwnerClock};
    let (mut runtime, mut vitals, source, proposal, mut world, _, _) =
        setup_named("bony_sea_devil", 5);
    let mut map = CurrentChainMap { missing: false };
    let stamp = runtime.issue_owner_work().expect("current work");
    let mut chain = ChainOwner::new_current(&runtime).expect("owner");
    let clock = VirtualOwnerClock::new(SemanticTimeMicros::from_micros(0));
    chain
        .schedule_current(
            &runtime,
            stamp,
            &source,
            &proposal,
            &mut world,
            &mut map,
            clock.now(),
        )
        .expect("pending current cast");
    runtime.retire_owner_cycle();
    assert_eq!(
        chain.next_due_time_current(&runtime),
        Err(AttackError::StaleOwner)
    );
    assert_eq!(
        chain.run_due_current(
            &mut runtime,
            stamp,
            &mut vitals,
            &DamageSpellOwner::default(),
            &mut world,
            &mut map,
            &clock,
        ),
        Err(AttackError::StaleOwner)
    );
    assert_eq!(chain.next_due_time(), Some(clock.now()));
    assert_eq!(
        chain
            .pending_sources()
            .expect("pending source retained")
            .len(),
        1
    );
}

#[test]
fn monster_windup_cutoff_retains_original_due_and_uses_actual_condition_time() {
    use crate::foundation::owner_timer::VirtualOwnerClock;
    let (mut runtime, mut vitals, source, proposal, mut world, _, _) = windup_setup();
    let stamp = runtime.issue_owner_work().expect("actual windup admission");
    let session = world.facts.attack.session;
    let mut owner = DamageSpellOwner::default();
    owner
        .execute_current(
            &mut runtime,
            stamp,
            &mut vitals,
            &source,
            &proposal,
            &mut world,
            SemanticTimeMicros::from_micros(2_000_000),
        )
        .expect("native fear schedules its real windup");
    let original = owner.pending_windups().remove(0);
    let before = vitals
        .read_owned_player_state_test_snapshot(&runtime, proposal.target, session)
        .expect("current Player before the due callback")
        .clone();
    let clock = VirtualOwnerClock::new(SemanticTimeMicros::from_micros(10_000_000));
    let due_stamp = runtime.issue_owner_work().expect("actual due work");
    let mut reads = 0;
    assert!(
        owner
            .run_windup_due_current_through_with(
                &mut runtime,
                due_stamp,
                &mut vitals,
                &clock,
                SemanticTimeMicros::from_micros(3_999_999),
                |_, _, _, _| {
                    reads += 1;
                    Some(Box::new(world.clone()) as Box<dyn SpellWorldReader>)
                },
            )
            .expect("later original deadline stays queued")
            .is_empty()
    );
    assert_eq!(reads, 0);
    let retained = owner.pending_windups().remove(0);
    assert_eq!(retained.0.fingerprint, original.0.fingerprint);
    assert_eq!(retained.1, original.1);
    assert_eq!(retained.2, original.2);
    assert_eq!(retained.3, original.3);
    assert_eq!(
        owner.next_windup_due_time_current(&runtime),
        Ok(Some(SemanticTimeMicros::from_micros(4_000_000)))
    );
    assert_eq!(
        vitals
            .read_owned_player_state_test_snapshot(&runtime, proposal.target, session)
            .expect("cutoff did not change Player"),
        &before
    );
    let fired = owner
        .run_windup_due_current_through_with(
            &mut runtime,
            due_stamp,
            &mut vitals,
            &clock,
            SemanticTimeMicros::from_micros(4_000_000),
            |actual_source, actual_proposal, actual_session, actual_stamp| {
                reads += 1;
                assert_eq!(actual_source.fingerprint, original.0.fingerprint);
                assert_eq!(actual_proposal, &original.1);
                assert_eq!(actual_session, original.2);
                assert_eq!(actual_stamp, due_stamp);
                Some(Box::new(world.clone()) as Box<dyn SpellWorldReader>)
            },
        )
        .expect("selected original deadline executes now");
    assert_eq!(reads, 1);
    assert_eq!(fired.len(), 1);
    assert!(
        fired[0].1.as_ref().expect("fear callback").targets[0]
            .1
            .as_ref()
            .expect("real condition receipt")
            .condition_only_applied
    );
    assert!(!vitals.native_condition_movement_allowed(
        &runtime,
        proposal.target,
        session,
        oteryn_simulation_determinism::SemanticTimeMicros::from_micros(12_999_999),
    ));
    assert!(vitals.native_condition_movement_allowed(
        &runtime,
        proposal.target,
        session,
        oteryn_simulation_determinism::SemanticTimeMicros::from_micros(13_000_000),
    ));
    assert!(owner.pending_windups().is_empty());
    runtime.retire_owner_cycle();
    assert_eq!(
        owner.next_windup_due_time_current(&runtime),
        Err(AttackError::StaleOwner)
    );
}

#[test]
fn monster_chain_cutoff_keeps_next_recipient_and_observes_current_condition_time() {
    use crate::creature_chain_attack::{ChainMapFacts, ChainOwner};
    use crate::foundation::owner_timer::VirtualOwnerClock;
    let (mut runtime, mut vitals, source, proposal, mut world, _, _) =
        setup_named("bony_sea_devil", 5);
    let (second, session) = chain_second(&mut runtime, &mut vitals, &mut world);
    let mut map = CurrentChainMap { missing: false };
    let stamp = runtime.issue_owner_work().expect("actual chain admission");
    let mut chain = ChainOwner::new_current(&runtime).expect("current chain owner");
    let token = chain
        .schedule_current(
            &runtime,
            stamp,
            &source,
            &proposal,
            &mut world,
            &mut map,
            SemanticTimeMicros::from_micros(0),
        )
        .expect("native chain freezes actual recipients");
    let damage = DamageSpellOwner::default();
    let first_clock = VirtualOwnerClock::new(SemanticTimeMicros::from_micros(0));
    let first = chain
        .run_due_current_through_with(
            &mut runtime,
            stamp,
            &mut vitals,
            &damage,
            &first_clock,
            SemanticTimeMicros::from_micros(0),
            |_, _, _, _, _| {
                Some((
                    Box::new(world.clone()) as Box<dyn SpellWorldReader>,
                    Box::new(CurrentChainMap { missing: false }) as Box<dyn ChainMapFacts>,
                ))
            },
        )
        .expect("first original step");
    assert_eq!(first.len(), 1);
    assert!(first[0].2.is_ok());
    let original = chain.pending_sources().expect("frozen next step").remove(0);
    assert_eq!(original.due.get(), 50_000);
    assert_eq!(
        (original.proposal.target, original.session),
        (second, session)
    );

    // The real current Player now owns a condition from after the original
    // deadline. A fake cutoff clock would reject its HP owner as time-travelling;
    // an invisible secondary chain recipient remains source-permitted.
    let due_stamp = runtime.issue_owner_work().expect("current secondary work");
    install_recipient_invisibility(&runtime, &mut vitals, second, session, due_stamp);
    world.invisible.insert(second.placement_identity());
    let before = vitals
        .read_owned_player_state_test_snapshot(&runtime, second, session)
        .expect("current secondary Player")
        .clone();
    let clock = VirtualOwnerClock::new(SemanticTimeMicros::from_micros(2_000_000));
    let mut reads = 0;
    assert!(
        chain
            .run_due_current_through_with(
                &mut runtime,
                due_stamp,
                &mut vitals,
                &damage,
                &clock,
                SemanticTimeMicros::from_micros(49_999),
                |_, _, _, _, _| {
                    reads += 1;
                    None
                },
            )
            .expect("secondary deadline remains beyond cutoff")
            .is_empty()
    );
    assert_eq!(reads, 0);
    let retained = chain
        .pending_sources()
        .expect("same pending step")
        .remove(0);
    assert_eq!(retained.source.fingerprint, original.source.fingerprint);
    assert_eq!(retained.proposal, original.proposal);
    assert_eq!(retained.session, original.session);
    assert_eq!(retained.from, original.from);
    assert_eq!(retained.due, original.due);
    assert_eq!(
        chain.next_due_time_current(&runtime),
        Ok(Some(original.due))
    );
    assert_eq!(
        vitals
            .read_owned_player_state_test_snapshot(&runtime, second, session)
            .expect("unselected step kept HP"),
        &before
    );
    let fired = chain
        .run_due_current_through_with(
            &mut runtime,
            due_stamp,
            &mut vitals,
            &damage,
            &clock,
            original.due,
            |actual_source, actual_proposal, actual_session, actual_from, actual_stamp| {
                reads += 1;
                assert_eq!(actual_source.fingerprint, original.source.fingerprint);
                assert_eq!(actual_proposal, &original.proposal);
                assert_eq!(actual_session, original.session);
                assert_eq!(actual_from, original.from);
                assert_eq!(actual_stamp, due_stamp);
                Some((
                    Box::new(world.clone()) as Box<dyn SpellWorldReader>,
                    Box::new(CurrentChainMap { missing: false }) as Box<dyn ChainMapFacts>,
                ))
            },
        )
        .expect("selected step uses current observation time");
    assert_eq!(reads, 1);
    assert_eq!(fired.len(), 1);
    assert_eq!((fired[0].0, fired[0].1), (token, 1));
    assert!(
        fired[0].2.as_ref().expect("actual secondary hit").targets[0]
            .1
            .as_ref()
            .expect("canonical HP receipt")
            .damage
            .expect("damage")
            .applied
            > 0
    );
    assert!(
        chain
            .pending_sources()
            .expect("completed source cast")
            .is_empty()
    );
    assert_eq!(
        chain.receipts(token).expect("one receipt per step").len(),
        2
    );
}

#[test]
fn monster_windup_factory_receives_exact_source_target_and_supplied_work() {
    use crate::foundation::owner_timer::VirtualOwnerClock;
    let (mut runtime, mut vitals, source, proposal, mut world, _, _) = windup_setup();
    let stamp = runtime.issue_owner_work().expect("scheduled work");
    let session = world.facts.attack.session;
    let mut owner = DamageSpellOwner::default();
    owner
        .execute_current(
            &mut runtime,
            stamp,
            &mut vitals,
            &source,
            &proposal,
            &mut world,
            SemanticTimeMicros::from_micros(2_000_000),
        )
        .expect("pending windup");
    let due_stamp = runtime
        .issue_owner_work()
        .expect("prepared current due work");
    let binding = runtime.binding();
    let (_, wrong_stamp) = crate::foundation::crystal_timer_fixture(
        binding.runtime_scope(),
        crate::foundation::ScopeOwnershipGeneration::new(binding.scope_generation().get() + 1)
            .expect("different generation"),
    )
    .expect("independent stale work");
    let clock = VirtualOwnerClock::new(SemanticTimeMicros::from_micros(4_000_000));
    let mut called = 0;
    assert_eq!(
        owner.run_windup_due_current_with(
            &mut runtime,
            wrong_stamp,
            &mut vitals,
            &clock,
            |_, _, _, _| {
                called += 1;
                None
            },
        ),
        Err(AttackError::StaleOwner)
    );
    assert_eq!(called, 0);
    assert_eq!(owner.pending_windups().len(), 1);
    let fired = owner
        .run_windup_due_current_with(
            &mut runtime,
            due_stamp,
            &mut vitals,
            &clock,
            |actual_source, actual_proposal, actual_session, actual_stamp| {
                called += 1;
                assert_eq!(actual_source.fingerprint, source.fingerprint);
                assert_eq!(actual_proposal, &proposal);
                assert_eq!(actual_session, session);
                assert_eq!(actual_stamp, due_stamp);
                Some(Box::new(world.clone()) as Box<dyn SpellWorldReader>)
            },
        )
        .expect("source-specific due reader");
    assert_eq!(called, 1);
    assert_eq!(fired.len(), 1);
    assert!(
        fired[0].1.as_ref().expect("due result").targets[0]
            .1
            .as_ref()
            .expect("owned condition")
            .condition_only_applied
    );
    assert!(
        owner
            .run_windup_due_current_with(
                &mut runtime,
                due_stamp,
                &mut vitals,
                &clock,
                |_, _, _, _| {
                    called += 1;
                    None
                },
            )
            .expect("spent pulse cannot ask for another reader")
            .is_empty()
    );
    assert_eq!(called, 1);
}

#[test]
fn monster_chain_factory_receives_frozen_origin_and_exact_step_under_supplied_work() {
    use crate::creature_chain_attack::{ChainMapFacts, ChainOwner};
    use crate::foundation::owner_timer::{OwnerClock, VirtualOwnerClock};
    let (mut runtime, mut vitals, source, proposal, mut world, _, _) =
        setup_named("bony_sea_devil", 5);
    chain_second(&mut runtime, &mut vitals, &mut world);
    let mut map = CurrentChainMap { missing: false };
    let stamp = runtime.issue_owner_work().expect("schedule work");
    let mut chain = ChainOwner::new_current(&runtime).expect("current owner");
    let clock = VirtualOwnerClock::new(SemanticTimeMicros::from_micros(0));
    let token = chain
        .schedule_current(
            &runtime,
            stamp,
            &source,
            &proposal,
            &mut world,
            &mut map,
            clock.now(),
        )
        .expect("source chain");
    let damage = DamageSpellOwner::default();
    let mut called = 0;
    for step in 0..2 {
        let expected = chain
            .pending_sources()
            .expect("prepared metadata")
            .remove(0);
        let due_stamp = runtime
            .issue_owner_work()
            .expect("prepared current step work");
        let result = chain
            .run_due_current_with(
                &mut runtime,
                due_stamp,
                &mut vitals,
                &damage,
                &clock,
                |actual_source, actual_proposal, actual_session, actual_from, actual_stamp| {
                    called += 1;
                    assert_eq!(actual_source.fingerprint, expected.source.fingerprint);
                    assert_eq!(actual_proposal, &expected.proposal);
                    assert_eq!(actual_session, expected.session);
                    assert_eq!(actual_from, expected.from);
                    assert_eq!(actual_stamp, due_stamp);
                    Some((
                        Box::new(world.clone()) as Box<dyn SpellWorldReader>,
                        Box::new(CurrentChainMap { missing: false }) as Box<dyn ChainMapFacts>,
                    ))
                },
            )
            .expect("source-specific current readers");
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].1, step);
        assert!(
            result[0].2.as_ref().expect("actual step").targets[0]
                .1
                .as_ref()
                .expect("actual damage")
                .damage
                .expect("receipt")
                .applied
                > 0
        );
        clock.advance(50_000);
    }
    assert_eq!(called, 2);
    assert_eq!(chain.receipts(token).expect("step receipts").len(), 2);
    assert!(
        chain
            .run_due_current_with(
                &mut runtime,
                stamp,
                &mut vitals,
                &damage,
                &clock,
                |_, _, _, _, _| {
                    called += 1;
                    None
                },
            )
            .expect("spent chain pulses")
            .is_empty()
    );
    assert_eq!(called, 2);
}

#[test]
fn srx2_charm_native_glyph_resolver_inverts_empty_mana_and_replays() {
    let (mut runtime, mut states, source, proposal, mut world, fence, stamp) =
        setup_named("an_astral_glyph", 3);
    qualify_hazard_monster(
        &mut runtime,
        proposal.issuer,
        "oteryn:creature.an_astral_glyph",
    );
    let session = world.facts.attack.session;
    runtime
        .bind_attacker_lease(
            proposal.target,
            session,
            crate::foundation::CharacterLease::new(
                crate::foundation::CharacterId::decode(&test_uuid(0x72)).expect("character"),
                1,
            )
            .expect("lease"),
        )
        .expect("bind actual charm principal");
    states
        .apply_attack_mana_drain(
            &mut runtime,
            proposal.target,
            session,
            90,
            "srx2:glyph-empty",
            SemanticTimeMicros::from_micros(0),
        )
        .expect("empty native MP");
    let mut owner = DamageSpellOwner::default();
    let hit = states
        .with_source_charm_test(
            &mut runtime,
            proposal.issuer,
            proposal.target,
            session,
            "void_inversion",
            |runtime, vitals| {
                owner.execute(
                    runtime,
                    &fence,
                    stamp,
                    vitals,
                    &source,
                    &proposal,
                    &mut world,
                    SemanticTimeMicros::from_micros(2_000_000),
                )
            },
        )
        .expect("native glyph resolver");
    let mana = hit.targets[0]
        .1
        .as_ref()
        .expect("target")
        .mana
        .expect("MP receipt");
    assert_eq!((mana.mana_before, mana.mana_after), (0, 90));
    let replay = states
        .with_source_charm_test(
            &mut runtime,
            proposal.issuer,
            proposal.target,
            session,
            "void_inversion",
            |runtime, vitals| {
                owner.execute(
                    runtime,
                    &fence,
                    stamp,
                    vitals,
                    &source,
                    &proposal,
                    &mut world,
                    SemanticTimeMicros::from_micros(9_000_000),
                )
            },
        )
        .expect("native glyph replay");
    assert_eq!(replay, hit);
    let (_, vitals) = crate::gameplay_transport::actor_spell::observe_vitals(
        &runtime,
        &states,
        proposal.target,
        session,
    )
    .expect("native client vitals");
    assert_eq!((vitals.health, vitals.mana), (185, 90));
}
