use super::*;

#[test]
fn wheel_presentation_applies_workshop_upgrades_without_socketed_gems() -> Result<(), &'static str>
{
    use oteryn_gameplay_dispatch_core::gameplay_transport::atelier::dispatch_atelier;
    use oteryn_gameplay_progression::atelier::{AtelierAction, AtelierState, FragmentKind};

    let data = WheelGemData::embedded().map_err(|_| "data")?;
    let rules = data.wheel_ruleset().map_err(|_| "rules")?;
    let allocation = WheelAllocation {
        wheel_ruleset_revision: Some(data.revision().into()),
        wheel_revision: 0,
        slots: WheelSlots::new([0; 36]).map_err(|_| "slots")?,
        current: true,
    };
    let facts = effects::Facts {
        vocation: "knight",
        level: 100,
        promoted: true,
        premium: true,
    };
    let mut atelier = AtelierState {
        vocation: "knight".into(),
        gold: u64::MAX,
        fragments: [(FragmentKind::Basic, 50)].into(),
        ..AtelierState::default()
    };
    let project = |facts, atelier: &AtelierState| {
        effects::configured(&data, &rules, &allocation, facts, Some(atelier)).ok_or("effects")
    };
    let base = project(facts, &atelier)?;
    for bonus in [5, 10, 15] {
        let revision = atelier.revision;
        dispatch_atelier(
            &mut atelier,
            revision,
            AtelierAction::GradeUp {
                kind: FragmentKind::Basic,
                mod_id: 0,
            },
        )
        .map_err(|_| "upgrade")?;
        let lines = project(facts, &atelier)?;
        for stat in ["Maximum health", "Maximum mana", "Capacity"] {
            let expected = format!("{stat}: +{bonus}");
            assert!(lines.contains(&expected), "missing {expected}: {lines:?}");
        }
    }
    assert_eq!(
        project(
            effects::Facts {
                premium: false,
                ..facts
            },
            &atelier
        )?,
        base
    );
    atelier.grade_ruleset_revision = Some("old-ruleset".into());
    assert_eq!(project(facts, &atelier)?, base);
    Ok(())
}

#[test]
fn wheel_presentation_all_canonical_vocations_preserve_exact_graph_and_executed_perks()
-> Result<(), &'static str> {
    let data = WheelGemData::embedded().map_err(|_| "data")?;
    let rules = data.wheel_ruleset().map_err(|_| "rules")?;
    for vocation in ["knight", "paladin", "sorcerer", "druid", "monk"] {
        let (nodes, revelations) = project(&data, &rules, vocation).ok_or("project")?;
        assert_eq!(nodes.len(), 36);
        assert_eq!(revelations.len(), 4);
        for (n, r) in nodes.iter().zip(rules.slots()) {
            assert_eq!(n.capacity, r.capacity);
            assert_eq!(n.minimum_points, r.minimum_points);
            let mut expected = r.unlock_from.iter().map(|v| v - 1).collect::<Vec<_>>();
            expected.sort_unstable();
            assert_eq!(n.unlock_from, expected);
        }
        let p = rules.capacities();
        let a = WheelAllocation {
            wheel_ruleset_revision: Some(data.revision().into()),
            wheel_revision: 1,
            slots: WheelSlots::new(p).map_err(|_| "points")?,
            current: true,
        };
        let current = effects::configured(
            &data,
            &rules,
            &a,
            effects::Facts {
                vocation,
                level: u32::MAX,
                promoted: true,
                premium: true,
            },
            None,
        )
        .ok_or("effects")?;
        let effects = oteryn_gameplay_progression::wheel_effects::derive_runtime_effects(
            data.wheel(),
            &a,
            vocation,
            u32::MAX,
            true,
            true,
        )
        .ok_or("runtime effects")?;
        let damage = effects.flat_damage_bonus().ok_or("damage")?;
        let healing = effects.flat_healing_bonus().ok_or("healing")?;
        let expected = if damage == healing {
            format!("Damage and healing: +{damage}")
        } else {
            format!("Damage: +{damage}, healing: +{healing}")
        };
        assert!(current.contains(&expected), "{vocation}: {current:?}");
        let reply = wire::Reply {
            request: wire::Request {
                nonce: 1,
                wheel_revision: 1,
                atelier_revision: 0,
                points: p,
                vessels: [Some([1; 16]), Some([2; 16]), Some([3; 16]), Some([4; 16])],
            },
            catalogue: format!("{}@{}", data.revision(), data.source_candidate_sha256()),
            vocation: vocation.into(),
            available: 10000,
            unlock_points: 10000,
            removal_permitted: true,
            eligible: true,
            draft_valid: true,
            reason: String::new(),
            nodes,
            revelations,
            current: current.clone(),
            draft: current,
        };
        let bytes = reply.encode().ok_or("all real nodes/perks must fit")?;
        assert!(bytes.len() <= wire::MAX_REPLY_BYTES);
        assert_eq!(wire::Reply::decode(&bytes), Some(reply));
    }
    Ok(())
}
#[test]
fn wheel_presentation_single_point_and_full_slot_use_existing_executable_projection()
-> Result<(), &'static str> {
    let data = WheelGemData::embedded().map_err(|_| "data")?;
    let rules = data.wheel_ruleset().map_err(|_| "rules")?;
    let nodes = project(&data, &rules, "knight").ok_or("nodes")?.0;
    assert!(nodes[13].per_point.iter().any(|s| s == "Maximum mana: +1"));
    assert_eq!(nodes[13].capacity, 75);
    assert_eq!(nodes[8].name, "Revelation Mastery");
    assert!(
        nodes[8]
            .full_slot
            .iter()
            .any(|line| line == "Domain Revelation progress: +125")
    );
    assert!(
        nodes[8]
            .per_point
            .iter()
            .all(|line| !line.contains("Revelation progress"))
    );
    assert!(nodes[13].full_slot.iter().any(|s| s == "Maximum mana: +75"));
    assert!(nodes[13].full_slot.iter().any(|s| s == "weapon skill: +1"));
    Ok(())
}
