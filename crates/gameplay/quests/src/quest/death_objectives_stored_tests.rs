//! The stored kill counters of a character open a shared portal, not only the kills of today.
use super::super::source_deaths::Rule;
use super::*;
use serde_json::json;

const QUEST: &str = "oteryn:quest.forgotten_knowledge_quest";
const DIAMOND: &str = "oteryn:quest-progress/diamond";
const GOLDEN: &str = "oteryn:quest-progress/golden";

fn rule(creature: &str, track: &str, change: (&str, i64)) -> Result<Rule, String> {
    let mut effect = json!({"track": track, "default": 0, "from": {"kind": "any"}});
    effect[change.0] = json!(change.1);
    let mut rule: Rule = serde_json::from_value(json!({
        "creature": creature, "transition": format!("oteryn:quest-transition/{track}"),
        "define_transition": true, "top_damage_only": true, "effects": [effect]}))
    .map_err(|error| error.to_string())?;
    rule.quest = QUEST.into();
    Ok(rule)
}

#[test]
fn stored_kills_count_for_each_creature_of_the_same_quest() -> Result<(), String> {
    let gate = shared()?
        .iter()
        .find(|gate| gate.required == 5)
        .ok_or("gate")?;
    let [diamond, golden] = &gate.creatures;
    let rules = [
        rule(diamond, DIAMOND, ("add", 1))?,
        rule(golden, GOLDEN, ("add", 1))?,
        // A flag of the same creature is no count.
        rule(golden, "oteryn:quest-progress/flag", ("set", 9))?,
    ];
    let kills = |diamond: i64, golden: i64| {
        BTreeMap::from([
            (DIAMOND.to_owned(), diamond),
            (GOLDEN.to_owned(), golden),
            ("oteryn:quest-progress/flag".to_owned(), 9),
        ])
    };
    assert_eq!(gate.stored(&rules, QUEST, &kills(5, 4)), [true, false]);
    assert_eq!(gate.stored(&rules, QUEST, &kills(7, 5)), [true, true]);
    assert_eq!(
        gate.stored(&rules, QUEST, &BTreeMap::new()),
        [false, false],
        "a new character has no kills"
    );
    assert_eq!(
        gate.stored(&rules, "oteryn:quest.other", &kills(7, 7)),
        [false, false]
    );
    Ok(())
}
