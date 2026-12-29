use super::*;
use oteryn_client_runtime::animus_mastery::encode_page;
use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};

#[test]
fn animus_pages_require_selection_and_advance_only_after_confirmed_replies()
-> Result<(), &'static str> {
    let mut panel = AnimusPanel::default();
    assert!(request(&mut panel, Intent::Refresh).is_none());
    panel.selected = true;
    assert!(request(&mut panel, Intent::Next).is_none());
    assert_eq!(
        request(&mut panel, Intent::Refresh),
        Some(vec![0, 0, 0, 50])
    );
    assert!(request(&mut panel, Intent::Refresh).is_none());
    let first = (0..50)
        .map(|index| format!("oteryn:creature.{index:02}"))
        .collect::<Vec<_>>();
    assert!(panel.finish(true, &encode_page(51, &first).ok_or("first page")?));
    assert_eq!(panel.keys, first);
    assert!(!panel.has_previous());
    assert!(panel.has_next());
    assert_eq!(request(&mut panel, Intent::Next), Some(vec![0, 50, 0, 50]));
    let last = vec!["oteryn:creature.dragon".into()];
    assert!(panel.finish(true, &encode_page(51, &last).ok_or("last page")?));
    assert_eq!(panel.offset, 50);
    assert_eq!(panel.keys, last);
    assert!(!panel.has_next());
    assert!(request(&mut panel, Intent::Next).is_none());
    assert!(panel_text(&panel).contains("Species 51-51 of 51"));
    assert!(panel_text(&panel).contains("dragon"));
    assert_eq!(
        request(&mut panel, Intent::Previous),
        Some(vec![0, 0, 0, 50])
    );
    assert!(panel.finish(true, &encode_page(51, &first).ok_or("previous page")?));
    assert_eq!(panel.offset, 0);
    Ok(())
}

#[test]
fn animus_refusal_or_malformed_reply_preserves_confirmed_page_and_allows_refresh()
-> Result<(), &'static str> {
    let mut panel = AnimusPanel {
        selected: true,
        ..AnimusPanel::default()
    };
    assert!(request(&mut panel, Intent::Refresh).is_some());
    let bytes = encode_page(1, &["oteryn:creature.rat".into()]).ok_or("page")?;
    assert!(panel.finish(true, &bytes));
    for (accepted, reply) in [(false, bytes.as_slice()), (true, &[1, 0, 1][..])] {
        assert!(request(&mut panel, Intent::Refresh).is_some());
        assert!(!panel.finish(accepted, reply));
        assert_eq!(panel.keys, ["oteryn:creature.rat"]);
        assert_eq!(panel.total, 1);
        assert!(panel.pending.is_none());
        assert!(panel.error.is_some());
    }
    assert!(!panel.finish(true, &bytes));
    assert!(request(&mut panel, Intent::Refresh).is_some());
    assert!(panel.finish(true, &bytes));
    assert!(panel.error.is_none());
    Ok(())
}

#[test]
fn animus_empty_page_and_requested_offset_are_bounded() {
    let mut panel = AnimusPanel {
        selected: true,
        ..AnimusPanel::default()
    };
    assert!(request(&mut panel, Intent::Refresh).is_some());
    assert!(panel.finish(true, &[0, 0, 0]));
    assert!(panel_text(&panel).contains("No completed species"));
    assert!(!panel.has_next());
    assert!(!panel.has_previous());
    panel.pending = Some(AnimusPage {
        offset: u16::MAX,
        limit: 50,
    });
    assert!(!panel.finish(true, &[1, 0, 1, 1, b'a']));
    assert_eq!(panel.total, 0);
}

#[test]
fn animus_hotkey_requires_the_exact_nonrepeating_registered_chord()
-> Result<(), Box<dyn std::error::Error>> {
    let event = |code, state, repeat, modifiers| -> Result<_, Box<dyn std::error::Error>> {
        Ok(NormalizedInputEvent::Key {
            code: KeyCode::new(code)?,
            state,
            modifiers,
            repeat,
        })
    };
    let chord = Modifiers::one(Modifier::Control)
        .with(Modifier::Alt)
        .with(Modifier::Shift);
    assert!(open_key(&[event(4, ButtonState::Pressed, false, chord)?]));
    assert!(!open_key(&[event(4, ButtonState::Pressed, true, chord)?]));
    assert!(!open_key(&[event(4, ButtonState::Released, false, chord)?]));
    assert!(!open_key(&[event(5, ButtonState::Pressed, false, chord)?]));
    assert!(!open_key(&[event(
        4,
        ButtonState::Pressed,
        false,
        Modifiers::one(Modifier::Alt)
    )?]));
    // Ctrl+A alone selects the text of an input and does not open the page.
    assert!(!open_key(&[event(
        4,
        ButtonState::Pressed,
        false,
        Modifiers::one(Modifier::Control)
    )?]));
    Ok(())
}

#[test]
fn animus_xp_page_keeps_the_last_confirmed_bonus_after_a_refusal() -> Result<(), &'static str> {
    use oteryn_client_runtime::animus_mastery::encode_xp_page;
    let mut panel = AnimusPanel {
        selected: true,
        xp_selected: true,
        ..AnimusPanel::default()
    };
    let keys = ["oteryn:creature.toad".into()];
    let reply = encode_xp_page(230, 1, &keys).ok_or("XP page")?;
    assert_eq!(
        request(&mut panel, Intent::Refresh),
        Some(vec![0, 0, 0, 50])
    );
    assert!(panel.finish(true, &reply));
    assert_eq!(panel.keys, keys);
    assert_eq!(panel.xp_bonus_basis_points, Some(230));
    assert!(panel_text(&panel).contains("+2.30% XP for each mastered species"));

    assert!(request(&mut panel, Intent::Refresh).is_some());
    let legacy_reply = encode_page(1, &keys).ok_or("legacy page")?;
    assert!(!panel.finish(true, &legacy_reply));
    assert_eq!(panel.xp_bonus_basis_points, Some(230));
    assert_eq!(panel.keys, keys);
    Ok(())
}
