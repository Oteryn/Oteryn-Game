//! Domain payloads captured from the dispatch W22b combined-modifier kill and corpse open.
use oteryn_client_runtime::analyser::decode_analyser_facts;
use oteryn_client_ui::{analyser, container_tree};
use oteryn_protocol_oteryn::item_view::decode_open_container;

const RECORDED_KILL: &[&[u8]] = &[&[
    10, 8, 34, 6, 8, 1, 16, 4, 24, 1, 10, 8, 34, 6, 8, 1, 16, 14, 24, 1, 10, 8, 34, 6, 8, 1, 16, 1,
    24, 1, 10, 8, 34, 6, 8, 1, 16, 1, 24, 1, 10, 5, 58, 3, 8, 238, 4, 10, 127, 18, 125, 8, 238, 4,
    18, 6, 8, 244, 138, 1, 16, 1, 18, 6, 8, 244, 138, 1, 16, 1, 18, 6, 8, 244, 138, 1, 16, 1, 18,
    6, 8, 244, 138, 1, 16, 1, 18, 6, 8, 244, 138, 1, 16, 1, 18, 6, 8, 244, 138, 1, 16, 1, 18, 6, 8,
    244, 138, 1, 16, 1, 18, 6, 8, 244, 138, 1, 16, 1, 18, 6, 8, 244, 138, 1, 16, 1, 18, 6, 8, 244,
    138, 1, 16, 1, 18, 6, 8, 244, 138, 1, 16, 1, 18, 6, 8, 244, 138, 1, 16, 1, 18, 6, 8, 244, 138,
    1, 16, 1, 18, 6, 8, 244, 138, 1, 16, 1, 18, 6, 8, 244, 138, 1, 16, 1, 24, 15,
]];
const RECORDED_CORPSE: &[u8] = &[
    8, 5, 18, 8, 8, 7, 16, 244, 138, 1, 24, 1, 18, 8, 8, 8, 16, 244, 138, 1, 24, 1, 18, 8, 8, 9,
    16, 244, 138, 1, 24, 1, 18, 8, 8, 10, 16, 244, 138, 1, 24, 1, 18, 8, 8, 11, 16, 244, 138, 1,
    24, 1, 18, 8, 8, 12, 16, 244, 138, 1, 24, 1, 18, 8, 8, 13, 16, 244, 138, 1, 24, 1, 18, 8, 8,
    14, 16, 244, 138, 1, 24, 1, 18, 8, 8, 15, 16, 244, 138, 1, 24, 1, 18, 8, 8, 16, 16, 244, 138,
    1, 24, 1, 18, 8, 8, 17, 16, 244, 138, 1, 24, 1, 18, 8, 8, 18, 16, 244, 138, 1, 24, 1, 18, 8, 8,
    19, 16, 244, 138, 1, 24, 1, 18, 8, 8, 20, 16, 244, 138, 1, 24, 1, 18, 8, 8, 21, 16, 244, 138,
    1, 24, 1,
];

#[test]
fn f_w22b_recorded_boosted_kill_and_corpse_display_the_same_quantities()
-> Result<(), Box<dyn std::error::Error>> {
    let mut hunt = analyser::Panel {
        selected: true,
        tool: analyser::Tool::Loot,
        ..Default::default()
    };
    for batch in RECORDED_KILL {
        let facts = decode_analyser_facts(batch).map_err(|error| format!("{error:?}"))?;
        analyser::protocol::apply_at(&mut hunt, &facts, 0);
    }
    assert_eq!(hunt.kills, 1);
    assert_eq!(hunt.gold, 15);
    assert_eq!(hunt.loot_items, 15);
    assert!(analyser::panel_text(&hunt).contains("Gold: 15 | Looted items: 15"));

    let contents = decode_open_container(RECORDED_CORPSE).map_err(|error| format!("{error:?}"))?;
    let handle = contents.container_handle.ok_or("open corpse handle")?;
    let mut panel = container_tree::ContainerPanel::default();
    assert!(panel.corpse().is_none());
    panel.apply_corpse(contents);
    let corpse = panel.corpse().ok_or("visible corpse")?;
    assert_eq!(corpse.container_handle, Some(handle));
    assert_eq!(
        corpse
            .entries
            .iter()
            .map(|entry| entry.count.get())
            .collect::<Vec<_>>(),
        [1; 15]
    );
    assert!(
        corpse
            .entries
            .iter()
            .all(|entry| entry.item_definition_ref.get() == 17_780)
    );
    Ok(())
}
