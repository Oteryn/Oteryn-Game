//! The perks of the wheel in the words of the game: what the spent points give together, both
//! levels of a spell augment, the gains of the gems and the explanations beside the pointer.
use super::*;
use oteryn_client_runtime::gem_presentation as gem_wire;

const SPLIT: &str = "Augmented Front Sweep";

fn hovers(app: &mut App) -> Vec<String> {
    app.world_mut()
        .query::<&parts::HoverText>()
        .iter(app.world())
        .map(|hint| hint.0.clone())
        .collect()
}
fn explains(app: &mut App, part: &str) -> bool {
    hovers(app).iter().any(|hint| hint.contains(part))
}
/// The colour of the text that starts so.
fn colour(app: &mut App, start: &str) -> Result<Color, Box<dyn std::error::Error>> {
    app.world_mut()
        .query::<(&Text, &TextColor)>()
        .iter(app.world())
        .find_map(|(text, color)| text.0.starts_with(start).then_some(color.0))
        .ok_or_else(|| start.to_owned().into())
}
fn resistance(name: &str, values: [i64; 4]) -> gem_wire::Effect {
    gem_wire::Effect {
        name: name.into(),
        target: String::new(),
        unit: 0,
        values,
    }
}
fn gems(modifiers: Vec<gem_wire::Modifier>) -> gem_wire::Reply {
    gem_wire::Reply {
        request: gem_wire::Request {
            nonce: 4,
            revision: 3,
        },
        catalogue: "fixture".into(),
        vocation: "knight".into(),
        grades_current: true,
        qualified_gems: vec![],
        modifiers,
    }
}

#[test]
fn a_slice_tells_the_sum_of_its_points_and_what_one_gives() -> TestResult {
    let mut p = model();
    p.points[14] = 20;
    let node = &mut p.diagram.reply.as_mut().ok_or("reply")?.nodes[14];
    node.per_point = vec![
        "Maximum health: +2".into(),
        "Mitigation multiplier: +0.03 percentage points".into(),
    ];
    node.full_slot = vec!["Maximum health: +100".into(), "weapon skill: +1".into()];
    let (mut app, _commands, _outbox) = fixture(p)?;
    point_at(&mut app, 14)?;
    app.update();
    assert!(says(&mut app, "+40 Hit Points") && says(&mut app, "+0.6% Mitigation Multiplier"));
    click(&mut app, 14, PointerButton::Primary)?;
    app.update();
    assert!(says(&mut app, "+1 Sword, Axe and Club Fighting"));
    assert!(explains(
        &mut app,
        "Each point: +2 Hit Points, +0.03% Mitigation Multiplier"
    ));
    for raw in ["Maximum health", "percentage points", "weapon skill"] {
        assert!(!says(&mut app, raw), "{raw}");
    }
    Ok(())
}

#[test]
fn a_spell_augment_lights_the_levels_its_full_slices_reach() -> TestResult {
    let mut p = model();
    for index in [14, 15] {
        p.diagram.reply.as_mut().ok_or("reply")?.nodes[index].name = SPLIT.into();
    }
    p.points[14] = 50;
    let mut both = p.clone();
    both.points[15] = 50;
    let (mut app, _commands, outbox) = fixture(p)?;
    // The chosen slice is empty; the other one of the same spell gives level I.
    click(&mut app, 15, PointerButton::Primary)?;
    app.update();
    let lit = colour(&mut app, ": +40% Base Damage")?;
    assert_ne!(lit, colour(&mut app, ": Expanded Shape")?);
    publish(&outbox, both);
    app.update();
    assert_eq!(lit, colour(&mut app, ": Expanded Shape")?);
    Ok(())
}

#[test]
fn the_lists_have_four_gains_of_points_and_name_every_perk() -> TestResult {
    let mut p = model();
    let reply = p.diagram.reply.as_mut().ok_or("reply")?;
    reply.revelations[0].name = "Gift of Life".into();
    reply.current = vec![
        "Maximum health: +40".into(),
        "Life leech: +0.75 percentage points".into(),
        "distance skill: +1".into(),
        "Conditional perk available: battle instinct".into(),
        "augmented front sweep: augment stage 2; Front Sweep".into(),
        "Gem Vessel nodes: 2 (+2 damage and healing)".into(),
        "gift of life: revelation stage 2".into(),
        "gift of life · flat damage bonus: 9 flat".into(),
        "gift of life · flat healing bonus: 9 flat".into(),
    ];
    let (mut app, _commands, _outbox) = fixture(p)?;
    for (name, shown) in [
        ("Hit Points", "+40"),
        ("Mana", "0"),
        ("Capacity", "0"),
        ("Mitigation Mult.", "0%"),
        ("Life Leech", "+0.75%"),
        ("Distance Fighting", "+1"),
        ("Augmented Front Sweep", "II"),
        ("Damage and Healing", "+9"),
        ("Gift of Life", "Stage 2"),
    ] {
        assert_eq!(value(&mut app, name), [shown], "{name}");
    }
    // The vessels tell their own part.
    for line in ["Battle Instinct", "Damage and Healing +2"] {
        assert!(texts(&mut app).iter().any(|text| text == line), "{line}");
    }
    for raw in [
        "Conditional perk",
        "augment stage",
        "Gem Vessel nodes",
        "flat",
    ] {
        assert!(!says(&mut app, raw), "{raw}");
    }
    for help in [
        "when 5 creatures are on adjacent squares",
        "I: +40% Base Damage\nII: Expanded Shape",
        "Allows you to survive an otherwise fatal blow.",
        "A conviction perk is active when its slice is full.",
        "increases your mitigation multiplicatively",
    ] {
        assert!(explains(&mut app, help), "{help}");
    }
    Ok(())
}

#[test]
fn the_vessels_and_the_summary_add_up_the_mods_of_all_gems() -> TestResult {
    let mut p = model();
    p.vessels = [Some([1; 16]), Some([2; 16]), None, None];
    p.confirmed_wheel.as_mut().ok_or("wheel")?.vessels = Some(p.vessels);
    p.diagram.reply.as_mut().ok_or("diagram")?.request.vessels = p.vessels;
    let atelier = p.confirmed_atelier.as_mut().ok_or("atelier")?;
    atelier.gems = [(1, 0, 9), (2, 1, 10)]
        .map(|(id, domain, modifier)| atelier::GemView {
            domain,
            vessel: true,
            ..loose_gem(id, vec![modifier])
        })
        .to_vec();
    atelier.grades = vec![atelier::GradeView {
        kind: 0,
        mod_id: 10,
        grade: 3,
    }];
    let modifier = |id, effects| gem_wire::Modifier {
        kind: 0,
        id,
        name: format!("Mod {id}"),
        effects,
    };
    p.gems.reply = Some(gems(vec![
        modifier(
            9,
            vec![resistance("Fire Resistance", [1000, 1100, 1200, 1500])],
        ),
        modifier(
            10,
            vec![
                resistance("Fire Resistance", [1000, 1100, 1200, 1500]),
                resistance("Ice Resistance", [2000, 2200, 2400, 3000]),
            ],
        ),
    ]));
    let (mut app, _commands, _outbox) = fixture(p)?;
    for _ in 0..2 {
        for line in ["+2.5% Fire Resistance", "+3% Ice Resistance"] {
            assert!(texts(&mut app).iter().any(|text| text == line), "{line}");
        }
        activate_kind(&mut app, Kind::Fold)?;
    }
    Ok(())
}

#[test]
fn a_revelation_perk_reads_as_a_sentence_and_named_values() -> TestResult {
    let mut p = model();
    let perk = &mut p.diagram.reply.as_mut().ok_or("reply")?.revelations[3];
    perk.name = "Avatar of Steel".into();
    perk.stages[0].effects = [
        "avatar of steel: revelation stage 1",
        "avatar of steel · cooldown: 7200 seconds",
        "avatar of steel · damage reduction: 5 percent points",
        "avatar of steel · flat damage bonus: 4 flat",
        "avatar of steel · flat healing bonus: 4 flat",
        "avatar of steel · reference spell mana cost: 800 mana",
    ]
    .map(str::to_owned)
    .to_vec();
    let (mut app, _commands, _outbox) = fixture(p)?;
    activate_kind(&mut app, Kind::Perk(3))?;
    for line in [
        "Transforms you into a powerful form that reduces damage taken and increases damage dealt.",
        "Cooldown: 120 min",
        "Damage reduction: 5%",
        "Damage and Healing +4",
        "Mana Cost: 800",
    ] {
        assert!(texts(&mut app).iter().any(|text| text == line), "{line}");
    }
    assert!(!says(&mut app, " · ") && !says(&mut app, "revelation stage"));
    Ok(())
}

#[test]
fn the_window_tells_the_keys_and_why_points_stay() -> TestResult {
    let refusal = "You cannot remove promotion points while you are in a fight.";
    let mut p = model();
    p.points[14] = 1;
    let mut fighting = p.clone();
    let reply = fighting.diagram.reply.as_mut().ok_or("reply")?;
    reply.removal_permitted = false;
    let (mut app, _commands, outbox) = fixture(p)?;
    assert!(explains(
        &mut app,
        "Hold Alt to add 1 point, Shift to add 50 or Ctrl to add 100."
    ));
    click(&mut app, 14, PointerButton::Primary)?;
    app.update();
    assert!(!explains(&mut app, refusal));
    publish(&outbox, fighting);
    app.update();
    assert!(explains(&mut app, refusal));
    Ok(())
}

/// The texts of the client follow the pinned rules of the server.
#[test]
fn every_perk_of_the_rules_has_its_words() -> TestResult {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let rules = root.join("rulesets/progression/wheel-of-destiny/wheel.json");
    let rules: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(rules)?)?;
    let vocations = rules["data"]["vocations"].as_object().ok_or("vocations")?;
    let list = |value: &serde_json::Value| value.as_array().cloned().unwrap_or_default();
    for (vocation, rules) in vocations {
        for slot in list(&rules["slots"]) {
            let perk = &slot["conviction"];
            let name = perk["name"].as_str().ok_or("name")?;
            let stages: Vec<_> = list(&perk["augment_stages"])
                .iter()
                .filter_map(|stage| Some(stage["reference_text"].as_str()?.to_owned()))
                .collect();
            let known = perks::AUGMENTS
                .iter()
                .find(|(known, _)| *known == name)
                .map(|(_, stages)| stages.map(|(english, _)| english.to_owned()).to_vec());
            assert_eq!(known.unwrap_or_default(), stages, "{vocation} {name}");
            if perk["category"] == "unique" {
                assert!(!perks::about(name).is_empty(), "{vocation} {name}");
            }
        }
        for perk in list(&rules["revelations"]) {
            let name = perk["name"].as_str().ok_or("name")?;
            assert!(!perks::about(name).is_empty(), "{vocation} {name}");
            for stage in list(&perk["stages"]) {
                for effect in list(&stage["numeric_effects"]) {
                    let text = |key: &str| effect[key].as_str().map(|text| text.replace('_', " "));
                    let line = format!(
                        "perk · {}: {} {}",
                        text("kind").ok_or("kind")?,
                        effect["value"],
                        text("unit").ok_or("unit")?
                    );
                    let shown = perks::stage_effects(std::slice::from_ref(&line));
                    assert!(!shown.contains(&line), "{vocation} {name}: {line}");
                }
            }
        }
    }
    Ok(())
}
