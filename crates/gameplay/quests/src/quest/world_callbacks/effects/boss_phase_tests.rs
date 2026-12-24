use super::*;

// The filled examples of the content contract, with the donor values.
const DUKE_KRULE: &str = r#"{"minimum_level":250,"players":[{"from":{"x":33455,"y":31493,"floor":-13},"to":{"x":33455,
"y":31464,"floor":-13}},{"from":{"x":33456,"y":31493,"floor":-13},"to":{"x":33455,"y":31464,
"floor":-13}},{"from":{"x":33457,"y":31493,"floor":-13},"to":{"x":33455,"y":31464,"floor":-13}},
{"from":{"x":33458,"y":31493,"floor":-13},"to":{"x":33455,"y":31464,"floor":-13}},
{"from":{"x":33459,"y":31493,"floor":-13},"to":{"x":33455,"y":31464,"floor":-13}}],
"monsters":[{"creature":"oteryn:creature.duke_krule","position":{"x":33456,"y":31473,
"floor":-13}}],"room_min":{"x":33447,"y":31464,"floor":-13},"room_max":{"x":33464,"y":31481,
"floor":-13},"phase":{"grave_danger":{"exit":{"x":32347,"y":32167,"floor":-12},
"limit_ms":1200000,"after_kill_ms":60000,"fight":{"duke_krule":{"first_cycle_ms":3000,
"cycle_ms":16000,"active_ms":6000,"pulse_ms":2000,"pulses":3,"radius_squared":10,
"min_damage":1100,"max_damage":2000,"fire_look":49,"water_look":286}}}}}"#;
const EARL_OSAM: &str = r#"{"minimum_level":250,"players":[{"from":{"x":33516,"y":31444,"floor":-13},"to":{"x":33488,
"y":31430,"floor":-13}},{"from":{"x":33517,"y":31444,"floor":-13},"to":{"x":33488,"y":31430,
"floor":-13}},{"from":{"x":33518,"y":31444,"floor":-13},"to":{"x":33488,"y":31430,"floor":-13}},
{"from":{"x":33519,"y":31444,"floor":-13},"to":{"x":33488,"y":31430,"floor":-13}},
{"from":{"x":33520,"y":31444,"floor":-13},"to":{"x":33488,"y":31430,"floor":-13}}],
"monsters":[{"creature":"oteryn:creature.earl_osam","position":{"x":33488,"y":31441,
"floor":-13}}],"room_min":{"x":33479,"y":31429,"floor":-13},"room_max":{"x":33497,"y":31446,
"floor":-13},"phase":{"grave_danger":{"exit":{"x":33261,"y":31986,"floor":-8},
"limit_ms":1200000,"after_kill_ms":60000,"fight":{"earl_osam":{"center":{"x":33488,"y":31438,
"floor":-13},"channel_creature":"oteryn:creature.channeling_earl_osam",
"sphere_creature":"oteryn:creature.magical_sphere","spheres":[{"x":33480,"y":31438,"floor":-13},
{"x":33488,"y":31430,"floor":-13},{"x":33496,"y":31438,"floor":-13},{"x":33488,"y":31446,
"floor":-13}],"threshold_percent":15,"step_ms":4000,"sphere_heal":80000,"return_after_ms":3000,
"scatter_radius":4}}}}}"#;
const LORD_AZARAM: &str = r#"{"minimum_level":250,"players":[{"from":{"x":33422,"y":31493,"floor":-13},"to":{"x":33423,
"y":31465,"floor":-13}},{"from":{"x":33423,"y":31493,"floor":-13},"to":{"x":33423,"y":31465,
"floor":-13}},{"from":{"x":33424,"y":31493,"floor":-13},"to":{"x":33423,"y":31465,"floor":-13}},
{"from":{"x":33425,"y":31493,"floor":-13},"to":{"x":33423,"y":31465,"floor":-13}},
{"from":{"x":33426,"y":31493,"floor":-13},"to":{"x":33423,"y":31465,"floor":-13}}],
"monsters":[{"creature":"oteryn:creature.lord_azaram","position":{"x":33424,"y":31473,
"floor":-13}}],"room_min":{"x":33416,"y":31463,"floor":-13},"room_max":{"x":33432,"y":31481,
"floor":-13},"phase":{"grave_danger":{"exit":{"x":32192,"y":31819,"floor":-8},
"limit_ms":1200000,"after_kill_ms":60000,
"fight":{"lord_azaram":{"soul_creature":"oteryn:creature.azaram_s_soul",
"splinter_creature":"oteryn:creature.tainted_soul_splinter","splinters":[{"x":33422,"y":31470,
"floor":-13},{"x":33427,"y":31470,"floor":-13},{"x":33422,"y":31476,"floor":-13},{"x":33427,
"y":31476,"floor":-13}],"threshold_percent":20,"soul_health_percent":30,"absorbs":3,
"return_after_ms":500}}}}}"#;
const SCARLETT_ETZEL: &str = r#"{"minimum_level":0,"players":[{"from":{"x":33395,"y":32661,"floor":-6},"to":{"x":33396,
"y":32651,"floor":-6}},{"from":{"x":33394,"y":32662,"floor":-6},"to":{"x":33396,"y":32651,
"floor":-6}},{"from":{"x":33396,"y":32662,"floor":-6},"to":{"x":33396,"y":32651,"floor":-6}},
{"from":{"x":33395,"y":32662,"floor":-6},"to":{"x":33396,"y":32651,"floor":-6}},
{"from":{"x":33395,"y":32663,"floor":-6},"to":{"x":33396,"y":32651,"floor":-6}}],
"monsters":[{"creature":"oteryn:creature.scarlett_etzel","position":{"x":33396,"y":32643,
"floor":-6}}],"room_min":{"x":33385,"y":32638,"floor":-6},"room_max":{"x":33406,"y":32660,
"floor":-6},"phase":{"grave_danger":{"exit":{"x":33395,"y":32665,"floor":-6},"limit_ms":1200000,
"after_kill_ms":60000,"fight":{"scarlett_etzel":{"armor":{"x":33398,"y":32640,"floor":-6},
"armor_item":31482,"armor_cooldown_ms":20000,"window_ms":2000,"shuffle_after_ms":10000,
"squares_min":{"x":33390,"y":32642,"floor":-6},"square_size":4,"squares":3,"mirrors":[31474,
31475,31476,31477],"reduction_percent":99,"lock_ms":4000,"burst_health_percent":25,
"blast_damage":7500}}}}}"#;
const CRACKLER: &str = r#"{"minimum_level":0,"players":[{"from":{"x":32079,"y":31313,"floor":-13},"to":{"x":32219,
"y":31325,"floor":-14}},{"from":{"x":32079,"y":31314,"floor":-13},"to":{"x":32219,"y":31325,
"floor":-14}},{"from":{"x":32079,"y":31315,"floor":-13},"to":{"x":32219,"y":31325,"floor":-14}},
{"from":{"x":32079,"y":31316,"floor":-13},"to":{"x":32219,"y":31325,"floor":-14}},
{"from":{"x":32079,"y":31317,"floor":-13},"to":{"x":32219,"y":31325,"floor":-14}}],
"monsters":[{"creature":"oteryn:creature.crackler","position":{"x":32200,"y":31322,
"floor":-14}},{"creature":"oteryn:creature.crackler","position":{"x":32202,"y":31327,
"floor":-14}},{"creature":"oteryn:creature.crackler","position":{"x":32199,"y":31330,
"floor":-14}},{"creature":"oteryn:creature.crackler","position":{"x":32201,"y":31334,
"floor":-14}},{"creature":"oteryn:creature.crackler","position":{"x":32207,"y":31335,
"floor":-14}},{"creature":"oteryn:creature.crackler","position":{"x":32211,"y":31334,
"floor":-14}},{"creature":"oteryn:creature.crackler","position":{"x":32215,"y":31332,
"floor":-14}},{"creature":"oteryn:creature.crackler","position":{"x":32208,"y":31327,
"floor":-14}},{"creature":"oteryn:creature.crackler","position":{"x":32207,"y":31323,
"floor":-14}},{"creature":"oteryn:creature.crackler","position":{"x":32213,"y":31323,
"floor":-14}}],"room_min":{"x":32192,"y":31311,"floor":-14},"room_max":{"x":32225,"y":31343,
"floor":-14},"phase":{"crackler_vortex":{"exit":{"x":32078,"y":31320,"floor":-13},
"limit_ms":900000,"minimum_players":4,"rotation_ms":10000,"pad_sets":[[{"x":32197,"y":31322,
"floor":-14},{"x":32202,"y":31328,"floor":-14},{"x":32208,"y":31324,"floor":-14},{"x":32210,
"y":31334,"floor":-14}],[{"x":32202,"y":31325,"floor":-14},{"x":32201,"y":31334,"floor":-14},
{"x":32215,"y":31332,"floor":-14},{"x":32208,"y":31320,"floor":-14}],[{"x":32199,"y":31329,
"floor":-14},{"x":32207,"y":31335,"floor":-14},{"x":32208,"y":31327,"floor":-14},{"x":32213,
"y":31322,"floor":-14}],[{"x":32203,"y":31319,"floor":-14},{"x":32205,"y":31325,"floor":-14},
{"x":32212,"y":31330,"floor":-14},{"x":32219,"y":31328,"floor":-14}]],"pad_active_item":23471,
"pad_idle_item":23051,"polarized_creature":"oteryn:creature.depolarized_crackler","kills":10,
"transition":"oteryn:quest-transition/heart-destruction/crackler-charges"}}}"#;

/// The verdict on a lever's encounter; a JSON the schema refuses is invalid.
fn accepted(encounter: serde_json::Value) -> bool {
    let Ok(encounter) = serde_json::from_value::<Encounter>(encounter) else {
        return false;
    };
    let (min, max) = (encounter.room_min, encounter.room_max);
    let inside = |at: Position| {
        at.floor == min.floor && (min.x..=max.x).contains(&at.x) && (min.y..=max.y).contains(&at.y)
    };
    match &encounter.phase {
        Some(EncounterPhase::GraveDanger(plan)) => plan.valid(&encounter, inside),
        Some(EncounterPhase::CracklerVortex(plan)) => plan.valid(&encounter, inside),
        _ => false,
    }
}

fn refuses(example: &str, field: &str, bad: &str) -> Result<(), serde_json::Error> {
    let mut encounter: serde_json::Value = serde_json::from_str(example)?;
    assert!(accepted(encounter.clone()), "{field}: the example is valid");
    if let Some(value) = encounter.pointer_mut(field) {
        *value = serde_json::from_str(bad)?;
    }
    assert!(!accepted(encounter), "{field} = {bad} is refused");
    Ok(())
}

#[test]
fn each_boss_phase_example_loads_and_refuses_a_bad_value() -> Result<(), serde_json::Error> {
    refuses(
        DUKE_KRULE,
        "/phase/grave_danger/fight/duke_krule/min_damage",
        r#"2001"#,
    )?;
    refuses(
        EARL_OSAM,
        "/phase/grave_danger/fight/earl_osam/spheres",
        r#"[{"x":33488,"y":31438,"floor":-13}]"#,
    )?;
    refuses(
        LORD_AZARAM,
        "/phase/grave_danger/fight/lord_azaram/absorbs",
        r#"5"#,
    )?;
    refuses(
        SCARLETT_ETZEL,
        "/phase/grave_danger/fight/scarlett_etzel/mirrors",
        r#"[31474,31474,31476,31477]"#,
    )?;
    refuses(CRACKLER, "/phase/crackler_vortex/pad_idle_item", r#"23471"#)?;
    Ok(())
}
