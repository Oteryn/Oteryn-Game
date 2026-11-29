//! Mission 02 binds the barn piles and roof-mounted catapults in the retained World.
use super::super::{Callback, parse};
use serde_json::{Value, json};

const QUEST: &str = "oteryn:quest.the_rookie_guard_quest";
const MISSION: &str = "oteryn:quest-progress/quest/u9_1/the_rookie_guard/mission02";
const TIMER: &str = "oteryn:quest-progress/quest/u9_1/the_rookie_guard/stone_pile_timer";
const STONE: &str = "oteryn:item.tibia.i12724";

type Placement = (u16, u16, i8, u8, u16);

pub(in super::super) fn callbacks() -> Result<Vec<Callback>, String> {
    let mut callbacks = Vec::new();
    for (key, x, y) in [
        ("stone-pile", 32080, 32183),
        ("stone-pile-west", 32080, 32184),
        ("stone-pile-east", 32081, 32184),
    ] {
        let mut row = source(key, (x, y, -8, 1, 12725));
        row["storage"] = json!([
            {"track": MISSION, "minimum": 1, "maximum": 3, "set": 2, "at_least": true}
        ]);
        // TibiaWiki Heavy Stone records the exact per-player wait.
        row["state_operations"] = json!([{
            "track": TIMER,
            "from": {"kind": "elapsed_at_least", "seconds": 60},
            "effect": {"kind": "set_now"}
        }]);
        row["effects"] = json!({
            "item_reward": {"item": STONE, "count": 1, "contents": []},
            "item_reward_cycle": TIMER
        });
        row["failure_message"] = json!("You cannot take another heavy stone yet.");
        callbacks.push(row);
    }

    // Each native stack part of a catapult uses the same personal loaded flag.
    let catapults: [(&str, &[Placement]); 4] = [
        (
            "bar",
            &[
                (32098, 32176, -5, 2, 5597),
                (32099, 32176, -5, 1, 5598),
                (32098, 32177, -5, 2, 5599),
                (32099, 32177, -5, 2, 5600),
            ],
        ),
        (
            "academy-north",
            &[
                (32105, 32189, -5, 1, 5609),
                (32105, 32190, -5, 1, 5611),
                (32106, 32190, -5, 1, 5612),
            ],
        ),
        (
            "academy-south",
            &[(32105, 32194, -5, 1, 5609), (32105, 32195, -5, 1, 5611)],
        ),
        (
            "shop",
            &[
                (32109, 32200, -5, 1, 5597),
                (32110, 32200, -5, 1, 5598),
                (32109, 32201, -5, 2, 5599),
                (32110, 32201, -5, 1, 5600),
            ],
        ),
    ];
    for (catapult, parts) in catapults {
        let flag = format!("oteryn:quest-progress/rookgaard/loaded-{catapult}");
        for &part in parts {
            let mut row = source(&format!("load-{catapult}-{}", part.4), part);
            row["track_initials"] = json!({(&flag): 0});
            row["storage"] = json!([
                {"track": MISSION, "minimum": 2, "maximum": 3, "set": 1, "increment": true},
                {"track": flag, "minimum": 0, "maximum": 0, "set": 1}
            ]);
            row["item_on_target"] = json!({"item": STONE, "count": 1, "selected_instance": true});
            row["experience"] = json!(5);
            row["failure_message"] = json!("You cannot load this catapult.");
            callbacks.push(row);
        }
    }
    parse(&json!({"schema": 1, "callbacks": callbacks}).to_string())
}

fn source(key: &str, (x, y, floor, ordinal, appearance): Placement) -> Value {
    json!({
        "key": format!("oteryn:quest-callback/m09-rookie-{key}"),
        "quest": QUEST,
        "trigger": "use",
        "selector": {"native": {"position": {"x": x, "y": y, "floor": floor}, "ordinal": ordinal, "appearance": appearance}},
        "lever": null, "reversible": false, "passages": [], "teleport": null,
        "storage": [], "offerings": [], "return_on_failure": false, "failure_message": null,
        "requires_world_admission": true,
        "sources": [
            "crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/quests/the_rookie_guard/mission02_defence.lua:81-145",
            "crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/startup/tables/item.lua:2391-2438",
            "https://tibia.fandom.com/wiki/Heavy_Stone",
            "https://www.tibiawiki.com.br/index.php?title=The_Rookie_Guard_Quest&oldid=433575"
        ]
    })
}
