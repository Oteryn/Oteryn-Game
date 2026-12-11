use super::{Panel, panel_text, protocol::apply};
use oteryn_client_runtime::spell_catalog::{SpellCatalog, SpellCatalogEntry};
#[test]
fn confirmed_state_is_visible() {
    let mut panel = Panel {
        selected: true,
        ..Panel::default()
    };
    apply(
        &mut panel,
        SpellCatalog {
            revision: 1,
            entries: vec![SpellCatalogEntry {
                cast_index: 71,
                name: "Healing".into(),
                words: "exura".into(),
                level: 8,
                mana: 20,
                mana_percent: false,
                soul: 0,
                learned: true,
                available: false,
                cooldown_groups: vec![1],
                rune_item: None,
                needs_direction: None,
                target_or_direction: None,
            }],
        },
    );
    assert!(panel_text(&panel).contains("71: Healing"));
    assert!(panel_text(&panel).contains("Available false"));
    panel.filter = "missing".into();
    assert!(!panel_text(&panel).contains("71: Healing"));
    apply(
        &mut panel,
        SpellCatalog {
            revision: 2,
            entries: vec![],
        },
    );
    assert!(panel.catalog.entries().is_empty());
}

#[test]
fn filtered_paging_stops_at_the_last_matching_page() {
    use super::protocol::navigate;
    let mut panel = Panel {
        selected: true,
        ..Default::default()
    };
    let entries = (1..=35)
        .map(|cast_index| SpellCatalogEntry {
            cast_index,
            name: if cast_index <= 17 { "Healing" } else { "Light" }.into(),
            words: "".into(),
            level: 8,
            mana: 20,
            mana_percent: false,
            soul: 0,
            learned: true,
            available: true,
            cooldown_groups: vec![],
            rune_item: Some(123),
            needs_direction: None,
            target_or_direction: None,
        })
        .collect();
    apply(
        &mut panel,
        SpellCatalog {
            revision: 1,
            entries,
        },
    );
    navigate(&mut panel, "healing", 2);
    navigate(&mut panel, "healing", 2);
    assert_eq!(panel.page, 1);
    assert!(panel_text(&panel).contains("Page 2/2"));
    navigate(&mut panel, "healing", 1);
    assert_eq!(panel.page, 0);
    navigate(&mut panel, "missing", 2);
    assert_eq!(panel.page, 0);
}

#[test]
fn n003_toggle_spell_list_widget_is_alt_l_only() -> Result<(), Box<dyn std::error::Error>> {
    use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
    let code = KeyCode::new(15)?;
    let key = |modifiers: Modifiers, repeat: bool| {
        [NormalizedInputEvent::Key {
            code,
            state: ButtonState::Pressed,
            modifiers,
            repeat,
        }]
    };
    assert!(crate::spell_catalog::toggle_key(&key(
        Modifiers::NONE.with(Modifier::Alt),
        false
    )));
    assert!(!crate::spell_catalog::toggle_key(&key(
        Modifiers::NONE.with(Modifier::Alt),
        true
    )));
    assert!(!crate::spell_catalog::toggle_key(&key(
        Modifiers::NONE,
        false
    )));
    assert!(!crate::spell_catalog::toggle_key(&key(
        Modifiers::NONE.with(Modifier::Alt).with(Modifier::Shift),
        false
    )));
    Ok(())
}
