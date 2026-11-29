use super::*;

// Replay owner: `ExivaPanel::apply` in
// `crates/client-ui/src/features/0147-exiva-settings/state.rs`, which decodes the
// command-result payload with `PlayerList::decode` and projects it through
// `panel_text` in `crates/client-ui/src/features/0147-exiva-settings/view.rs`.
// The server journey changes the allow modes (empty list), then adds a named player; both List
// payloads are replayed in that order and the expected modes, id and name are the server's.

type Expectation = (u8, [u8; 16], String);

#[test]
fn exiva_panel_applies_list_and_rejects_malformed_payloads() {
    let modes = 21;
    let players = vec![([7; 16], "Vaelor Quin".to_owned())];
    let modes_payload = PlayerList {
        modes,
        players: Vec::new(),
    }
    .encode();
    let list_payload = PlayerList { modes, players }.encode();
    let (Some(modes_payload), Some(list_payload)) = (modes_payload, list_payload) else {
        unreachable!("valid Exiva fixture");
    };
    let mut panel = assert_replay(
        &modes_payload,
        &list_payload,
        (modes, [7; 16], "Vaelor Quin".to_owned()),
    );

    assert_preserves_authority(&mut panel);
}

fn assert_preserves_authority(panel: &mut ExivaPanel) {
    let accepted = panel.list.clone();
    assert!(!panel.apply(&[0]));
    assert_eq!(panel.list, accepted);
    assert_eq!(panel.error, Some("Exiva request refused; refresh the list"));
    assert!(!panel.apply(&[2, 0xe0, 0]));
    assert_eq!(panel.list, accepted);
}

fn assert_replay(
    modes_payload: &[u8],
    list_payload: &[u8],
    (modes, id, name): Expectation,
) -> ExivaPanel {
    let mut panel = ExivaPanel {
        selected: true,
        ..ExivaPanel::default()
    };
    // Step 1: the mode change arrives with an empty allow list.
    assert!(panel.apply(modes_payload));
    assert_eq!(
        panel.list,
        Some(PlayerList {
            modes,
            players: Vec::new()
        })
    );
    assert_eq!(panel_text(&panel), "Exiva allow list (0/100)\r\n");

    // Step 2: the named player is added; the panel shows exactly the server's name.
    assert!(panel.apply(list_payload));
    assert_eq!(
        panel.list,
        Some(PlayerList {
            modes,
            players: vec![(id, name.clone())]
        })
    );
    assert_eq!(
        panel_text(&panel),
        format!("Exiva allow list (1/100)\r\n{name}")
    );

    panel
}
