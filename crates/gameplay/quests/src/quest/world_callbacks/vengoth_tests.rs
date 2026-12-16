use super::{
    ActorKind, Callback, Position, Trigger, embedded_callbacks, feaster_routes, parse,
    resolved_callbacks,
};
use crate::quest::loader::load_embedded_quest_state;
use serde_json::{Value, json};

const KEYS: [&str; 2] = [
    "oteryn:quest-callback/q115-feaster-zarganash-32962",
    "oteryn:quest-callback/q115-feaster-zarganash-32963",
];
const MINIMUM_LEVEL: u32 = 250;
const OTHER_KEY: &str = "oteryn:quest-callback/vengoth-parser-control";
const PROGRAMME: &str = "oteryn:quest-progress/questpc7/feaster/programme";

fn expected_records() -> Result<[Value; 2], String> {
    let evidence: Value = serde_json::from_str(include_str!(
        "../../../../../../tools/content-schema/quest-authoring/samples/data-reconcile/feaster_of_souls_quest.json"
    ))
    .map_err(|error| error.to_string())?;
    let entrances = evidence
        .pointer("/resolutions/0/value/entries")
        .and_then(Value::as_array)
        .and_then(|entries| {
            entries.iter().find(|entry| {
                entry["interaction_id"] == "canary:interaction/feaster_of_souls/actions_entrances"
            })
        })
        .ok_or("missing Feaster entrance reconciliation")?;
    let position = |value: &Value| -> Result<Position, String> {
        let (x, y, z): (u16, u16, i8) =
            serde_json::from_value(value.clone()).map_err(|error| error.to_string())?;
        Ok(Position { x, y, floor: -z })
    };
    let record = |index: usize| -> Result<Value, String> {
        let route = &entrances["semantics"]["routes"][index];
        let source = &entrances["additional_sources"][index];
        let revision = source["revision"].as_str().ok_or("entrance revision")?;
        let path = source["path"].as_str().ok_or("entrance source path")?;
        let line = source["line"].as_u64().ok_or("entrance source line")?;
        Ok(json!({
            "key": KEYS[index],
            "quest": evidence["quest_key"],
            "actor_kind": "player",
            "trigger": "step_in",
            "selector": {"position": position(&route["from"])?, "appearance": ([977, 976][index])},
            "lever": null,
            "reversible": false,
            "passages": [],
            "teleport": position(&route["to"])?,
            "minimum_level": MINIMUM_LEVEL,
            "storage": [],
            "offerings": [],
            "return_on_failure": true,
            "sources": [
                format!("crystal:{revision}:{path}:{line}"),
                "https://www.tibiawiki.com.br/index.php?title=Feaster_of_Souls_Quest&oldid=421868"
            ]
        }))
    };
    Ok([record(0)?, record(1)?])
}

fn position_steps(callbacks: &[Callback], position: Position) -> impl Iterator<Item = &Callback> {
    callbacks.iter().filter(move |callback| {
        callback.trigger == Trigger::StepIn
            && callback.actor_kind == ActorKind::Player
            && callback.selector.position.is_some()
            && callback.selector.matches_position(position)
    })
}

#[test]
fn vengoth_entrances_resolve_as_exact_stateless_player_steps() -> Result<(), String> {
    let [west, east] = expected_records()?.map(serde_json::from_value::<Callback>);
    let west = west.map_err(|error| error.to_string())?;
    let east = east.map_err(|error| error.to_string())?;
    let west_tile = west.selector.position.ok_or("west source tile")?;
    let east_tile = east.selector.position.ok_or("east source tile")?;
    assert_eq!(west.teleport, east.teleport);

    let loaded = load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
    let catalogue = loaded.catalogue();
    assert!(catalogue.authored_world_callbacks().is_some());
    for (registry, callbacks) in [
        ("embedded", embedded_callbacks()?),
        ("catalogue", resolved_callbacks(catalogue)?),
    ] {
        for (tile, expected) in [(west_tile, &west), (east_tile, &east)] {
            let matches: Vec<_> = position_steps(callbacks, tile).collect();
            let [actual] = matches.as_slice() else {
                return Err(format!(
                    "{registry}: expected one player StepIn at {tile:?}, found {matches:?}"
                ));
            };
            assert_eq!(*actual, expected, "{registry}: {tile:?}");
            assert_eq!(actual.level_only_step(), Some(MINIMUM_LEVEL));
            assert!(!actual.requires_durable_commit(), "{}", actual.key);
            assert!(
                catalogue.transition(&actual.key).is_none(),
                "{}",
                actual.key
            );
        }
        let end_tiles = [
            (west_tile.x - 1, west_tile.y, west_tile.floor),
            (east_tile.x + 1, east_tile.y, east_tile.floor),
        ];
        let neighbors = [west_tile, east_tile]
            .into_iter()
            .flat_map(|Position { x, y, floor }| {
                [
                    (x, y - 1, floor),
                    (x, y + 1, floor),
                    (x, y, floor - 1),
                    (x, y, floor + 1),
                ]
            });
        for (x, y, floor) in end_tiles.into_iter().chain(neighbors) {
            let tile = Position { x, y, floor };
            assert!(
                position_steps(callbacks, tile).next().is_none(),
                "{registry}: {tile:?}"
            );
        }
    }
    Ok(())
}

fn parse_record(record: &Value) -> Result<Vec<Callback>, String> {
    parse(&json!({"schema": 1, "callbacks": [record]}).to_string())
}

#[test]
fn vengoth_parser_rejects_mutations_to_either_reserved_record() -> Result<(), String> {
    let records = expected_records()?;
    for (record, other) in [(&records[0], &records[1]), (&records[1], &records[0])] {
        let key = record["key"].as_str().ok_or("entrance key")?;
        let mut missing = record.to_owned();
        assert!(
            missing
                .as_object_mut()
                .ok_or("entrance record")?
                .remove("minimum_level")
                .is_some()
        );
        assert!(
            parse_record(&missing).is_err(),
            "{key}: missing minimum_level"
        );

        for (field, value) in [
            ("key", json!(OTHER_KEY)),
            ("quest", json!("oteryn:quest.adventures_of_galthen_quest")),
            ("trigger", json!("step_out")),
            ("actor_kind", json!("monster")),
            ("sources", other["sources"].to_owned()),
            ("teleport", other["selector"]["position"].to_owned()),
            ("minimum_level", Value::Null),
            ("minimum_level", json!(MINIMUM_LEVEL - 1)),
            ("minimum_level", json!(MINIMUM_LEVEL + 1)),
            ("minimum_level", json!(MINIMUM_LEVEL.to_string())),
            ("return_on_failure", json!(false)),
            (
                "failure_teleport",
                record["selector"]["position"].to_owned(),
            ),
            ("failure_message", json!("Entrance refused.")),
            ("success_message", json!("Entrance accepted.")),
            ("effects", json!({"teleport_effect": 11})),
            ("unexpected", json!(true)),
        ] {
            let mut mutated = record.to_owned();
            mutated[field] = value;
            assert!(
                parse_record(&mutated).is_err(),
                "{key}: {field} = {}",
                mutated[field]
            );
        }
        for (field, value) in [
            ("position", other["selector"]["position"].to_owned()),
            ("position_aliases", json!([other["selector"]["position"]])),
            ("ordinal", json!(0)),
            ("appearance", json!(231)),
            ("unique", json!(1)),
            ("action", json!(1)),
        ] {
            let mut mutated = record.to_owned();
            mutated["selector"][field] = value;
            assert!(parse_record(&mutated).is_err(), "{key}: selector.{field}");
        }

        let operation = json!([{
            "track": PROGRAMME, "from": {"kind": "any"}, "effect": {"kind": "add", "value": 1}
        }]);
        for (field, value) in [
            (
                "storage",
                json!([{"track": PROGRAMME, "minimum": 0, "maximum": 0, "set": 1}]),
            ),
            ("state_ops", operation.to_owned()),
            ("state_operations", operation),
        ] {
            let mut durable = record.to_owned();
            durable[field] = value;
            assert!(parse_record(&durable).is_err(), "{key}: admitted {field}");
            durable["key"] = json!(OTHER_KEY);
            let control = parse_record(&durable)
                .map_err(|error| format!("durable control for {field}: {error}"))?;
            assert!(matches!(control.as_slice(), [callback] if callback.requires_durable_commit()));
        }
        assert!(matches!(parse_record(record)?.as_slice(), [callback] if callback.key == key));
    }
    Ok(())
}

#[test]
fn vengoth_does_not_displace_galthen_or_the_existing_feaster_phase_gates() -> Result<(), String> {
    let loaded = load_embedded_quest_state("content-1").map_err(|error| format!("{error:?}"))?;
    let catalogue = loaded.catalogue();
    let resolved = resolved_callbacks(catalogue)?;
    let base = embedded_callbacks()?;
    for (key, durable) in [
        ("oteryn:quest-callback/galthen-forest-entry", false),
        ("oteryn:quest-callback/galthen-forest-return", false),
        ("oteryn:quest-callback/questpc7-feaster-entry", true),
        (
            "oteryn:quest-callback/questpc7-feaster-purification-entry",
            true,
        ),
    ] {
        let callback = base
            .iter()
            .find(|callback| callback.key == key)
            .ok_or(key)?;
        let tile = callback.selector.position.ok_or(key)?;
        assert_eq!(
            position_steps(resolved, tile).find(|candidate| candidate.key == key),
            Some(callback)
        );
        assert_eq!(callback.minimum_level, Some(MINIMUM_LEVEL), "{key}");
        assert_eq!(callback.requires_durable_commit(), durable, "{key}");
        assert_eq!(catalogue.transition(key).is_some(), durable, "{key}");
        if durable {
            assert!(feaster_routes::admitted(callback), "{key}");
        } else {
            assert!(callback.return_on_failure, "{key}");
        }
    }
    Ok(())
}
