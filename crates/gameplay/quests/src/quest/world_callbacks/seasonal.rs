use super::{Callback, Position, Selector};

use crate::quest::native_facts::facts;
facts! {
    "../../../../../../content/quests/native-facts/tinder-box-entry.json",
    ENTRY_KEY: text,
    ACTION: u16,
    X: u16,
    Y: u16,
    FLOOR: i8,
    REFUSAL: text,
}

#[test]
fn loads_tinder_box_entry() -> Result<(), serde_json::Error> {
    let parsed: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/quests/native-facts/tinder-box-entry.json"
    ))?;
    assert_eq!(
        parsed,
        serde_json::json!({"ENTRY_KEY":ENTRY_KEY,"ACTION":ACTION,"X":X,"Y":Y,"FLOOR":FLOOR,"REFUSAL":REFUSAL})
    );
    Ok(())
}

/// Crystal movements_prohibit_entry.lua, action 50000. The separate gate
/// permits passage inside the season even when the personal stage is complete.
pub(super) fn tinder_box_entry(summit: &Callback) -> Callback {
    let mut entry = summit.clone();
    entry.key = ENTRY_KEY.into();
    entry.selector = Selector {
        action: Some(ACTION),
        appearance: None,
        target_definition: None,
        native: None,
        ordinal: None,
        position: None,
        position_aliases: Vec::new(),
        unique: None,
    };
    entry.premium_required = false;
    entry.storage.clear();
    entry.return_on_failure = true;
    entry.failure_teleport = Some(Position {
        x: X,
        y: Y,
        floor: FLOOR,
    });
    entry.failure_message = Some(REFUSAL.into());
    entry.sources = vec!["crystal:201189f871d23597b82caf88fd611454a2ddefb8:data-global/scripts/quests/tinder_box_quest_chyllfroest/movements_prohibit_entry.lua".into()];
    entry
}
