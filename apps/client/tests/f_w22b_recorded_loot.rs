//! Analyser facts recorded after the dispatch W22b Double Loot and Wealth Duplex kill.
use oteryn_client_runtime::analyser::decode_analyser_facts;
use oteryn_client_ui::analyser;

const RECORDED_KILL: &[u8] = &[
    10, 8, 34, 6, 8, 1, 16, 4, 24, 1, 10, 8, 34, 6, 8, 1, 16, 14, 24, 1, 10, 8, 34, 6, 8, 1, 16, 1,
    24, 1, 10, 8, 34, 6, 8, 1, 16, 1, 24, 1, 10, 5, 58, 3, 8, 238, 4, 10, 127, 18, 125, 8, 238, 4,
    18, 6, 8, 244, 138, 1, 16, 1, 18, 6, 8, 244, 138, 1, 16, 1, 18, 6, 8, 244, 138, 1, 16, 1, 18,
    6, 8, 244, 138, 1, 16, 1, 18, 6, 8, 244, 138, 1, 16, 1, 18, 6, 8, 244, 138, 1, 16, 1, 18, 6, 8,
    244, 138, 1, 16, 1, 18, 6, 8, 244, 138, 1, 16, 1, 18, 6, 8, 244, 138, 1, 16, 1, 18, 6, 8, 244,
    138, 1, 16, 1, 18, 6, 8, 244, 138, 1, 16, 1, 18, 6, 8, 244, 138, 1, 16, 1, 18, 6, 8, 244, 138,
    1, 16, 1, 18, 6, 8, 244, 138, 1, 16, 1, 18, 6, 8, 244, 138, 1, 16, 1, 24, 15,
];

#[test]
fn f_w22b_recorded_boosted_kill_displays_one_death_and_all_loot() -> Result<(), String> {
    let facts = decode_analyser_facts(RECORDED_KILL).map_err(|error| format!("{error:?}"))?;
    let mut hunt = analyser::Panel {
        selected: true,
        tool: analyser::Tool::Loot,
        ..Default::default()
    };
    analyser::protocol::apply_at(&mut hunt, &facts, 0);
    assert_eq!(hunt.kills, 1);
    assert_eq!(hunt.gold, 15);
    assert_eq!(hunt.loot_items, 15);
    assert!(analyser::panel_text(&hunt).contains("Gold: 15 | Looted items: 15"));
    Ok(())
}
