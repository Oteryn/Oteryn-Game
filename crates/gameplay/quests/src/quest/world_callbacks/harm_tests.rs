use super::{ChanceBand, Harm, HarmElement, LifeShare, PlayerVitals, parse, validate_registry};
use serde_json::{Value, json};

fn row(key: &str, effects: Value) -> Value {
    let at = json!({"x": 33116, "y": 32768, "floor": -14});
    json!({
        "key": key,
        "quest": "oteryn:quest.the_ancient_tombs",
        "trigger": "use",
        "selector": {
            "position": at.clone(),
            "native": {"position": at, "appearance": 2772, "ordinal": 1}
        },
        "lever": null, "reversible": false, "passages": [], "teleport": null,
        "storage": [], "offerings": [], "return_on_failure": false,
        "effects": effects,
        "sources": ["crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/quests/the_ancient_tombs/actions_oasis_lever_door.lua:17-47"]
    })
}

/// Crystal actions_oasis_lever_door.lua:28,44-45: one hat in three holds the carrot, the
/// others cost 200 life.
#[test]
fn oasis_hats_share_one_lever_through_separate_bands() -> Result<(), String> {
    let hats = |win_to: u8| {
        json!({"schema": 1, "callbacks": [
            row("oteryn:quest-callback/ancient-tombs/oasis-hat-carrot",
                json!({"chance_band": {"from": 1, "to": win_to, "of": 3}})),
            row("oteryn:quest-callback/ancient-tombs/oasis-hat-wrong", json!({
                "chance_band": {"from": 2, "to": 3, "of": 3},
                "vitals": {"harm": {"element": "physical", "minimum": 200, "maximum": 200, "effect": 3}}
            })),
        ]})
        .to_string()
    };
    let rows = parse(&hats(1))?;
    validate_registry(&rows)?;
    assert_eq!(
        rows[1].effects.vitals,
        Some(PlayerVitals::Harm(Harm {
            element: HarmElement::Physical,
            minimum: 200,
            maximum: 200,
            effect: Some(3)
        }))
    );
    let chosen = |draw| {
        rows.iter()
            .filter(|row| {
                row.effects
                    .chance_band
                    .is_some_and(|band| band.contains(draw))
            })
            .map(|row| row.key.rsplit('-').next().unwrap_or_default())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        [chosen(1), chosen(2), chosen(3)],
        [["carrot"], ["wrong"], ["wrong"]]
    );
    // Two rows one draw could both choose stay a refused duplicate.
    assert!(validate_registry(&parse(&hats(2))?).is_err());
    Ok(())
}

#[test]
fn a_share_of_the_current_life_never_takes_the_last_point() {
    let share = |percent| LifeShare {
        element: HarmElement::Death,
        percent,
        effect: None,
    };
    assert_eq!(share(50).of(501), 250);
    assert_eq!(share(99).of(1), 0);
    assert!((1..200).all(|life| share(99).of(life) < life));
    assert_eq!(share(99).of(u32::MAX), 4_252_017_622);
}

#[test]
fn impossible_bands_and_hits_are_refused() {
    let accepted = |effects: Value| {
        let rows = [row("oteryn:quest-callback/t18/harm", effects)];
        parse(&json!({"schema": 1, "callbacks": rows}).to_string()).is_ok()
    };
    let harm = |minimum: u32, maximum: u32| json!({"vitals": {"harm": {"element": "fire", "minimum": minimum, "maximum": maximum}}});
    assert!(accepted(json!({"vitals": {"refill": true}})));
    assert!(!accepted(json!({"vitals": {"refill": false}})));
    assert!(accepted(harm(10, 30)));
    assert!(!accepted(harm(0, 30)));
    assert!(!accepted(harm(31, 30)));
    let share = |percent: u8, effect: u16| json!({"vitals": {"harm_current": {"element": "death", "percent": percent, "effect": effect}}});
    assert!(accepted(share(1, 1)) && accepted(share(99, 255)));
    for (percent, effect) in [(0, 1), (100, 1), (50, 0), (50, 256)] {
        assert!(!accepted(share(percent, effect)));
    }
    for (from, to, of) in [(0, 1, 3), (2, 1, 3), (1, 4, 3), (1, 1, 1)] {
        assert!(!accepted(
            json!({"chance_band": {"from": from, "to": to, "of": of}})
        ));
    }
    assert!(
        !ChanceBand {
            from: 2,
            to: 3,
            of: 3
        }
        .contains(1)
    );
}
