use crate::play::play_channel;
#[test]
fn hotkey_equip_panel_opens_and_sends() {
    let (link, mut rx, outbox) = play_channel();
    outbox.hotkey_equip_initialize(true);
    link.hotkey_equip_request(vec![]);
    assert!(matches!(
        rx.try_recv(),
        Ok(crate::combat_input::PlayCommand::ServerMechanic(_))
    ));
}

#[test]
fn assigned_item_key_sends_the_definition_and_waits_for_the_server()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_input_actions::{ButtonState, KeyCode, Modifiers, NormalizedInputEvent};
    let (link, mut commands, outbox) = play_channel();
    outbox.hotkey_equip_initialize(true);
    outbox.hotkey_equip_items(vec![256, 512]);
    assert!(link.hotkey_equip_assign(0, 256));
    let event = NormalizedInputEvent::Key {
        code: KeyCode::new(58)?,
        state: ButtonState::Pressed,
        modifiers: Modifiers::NONE,
        repeat: false,
    };
    assert!(link.hotkey_equip_input(std::slice::from_ref(&event)));
    let crate::combat_input::PlayCommand::ServerMechanic(command) = commands.try_recv()? else {
        return Err("missing assigned hotkey".into());
    };
    assert_eq!((command.capability, command.command_type), (179, 348));
    assert_eq!(command.payload, [0, 0, 1, 0]);
    // Pending equipment results lock repeated input without inventing a local outcome.
    assert!(link.hotkey_equip_input(std::slice::from_ref(&event)));
    assert!(commands.try_recv().is_err());
    assert!(link.hotkey_equip_panel().outcome.is_none());
    outbox.hotkey_equip_result(
        &oteryn_client_runtime::server_mechanic::ServerMechanicResponse {
            command_id: 1,
            status: oteryn_session::CommandStatus::Accepted,
            server_sequence: 1,
            payload: vec![8, 1],
        },
    );
    assert!(link.hotkey_equip_input(std::slice::from_ref(&event)));
    let crate::combat_input::PlayCommand::ServerMechanic(toggle) = commands.try_recv()? else {
        return Err("missing toggle".into());
    };
    assert_eq!(toggle.payload, command.payload);
    outbox.hotkey_equip_result(
        &oteryn_client_runtime::server_mechanic::ServerMechanicResponse {
            command_id: 2,
            status: oteryn_session::CommandStatus::Accepted,
            server_sequence: 2,
            payload: vec![8, 9],
        },
    );
    assert_eq!(
        link.hotkey_equip_panel().outcome,
        Some(oteryn_session::ItemMoveOutcome::Rejected)
    );
    assert!(link.hotkey_equip_assign(0, 0));
    assert!(!link.hotkey_equip_input(&[event]));
    assert!(!link.hotkey_equip_assign(12, 256));
    assert!(!link.hotkey_equip_assign(0, 999));
    Ok(())
}

use crate::play::feature_0179_hotkey_equip::view::native;

#[test]
fn native_hotkey_configuration_and_visible_refusal() -> Result<(), Box<dyn std::error::Error>> {
    let mut p = oteryn_client_ui::hotkey_equip::HotkeyEquipPanel {
        selected: true,
        ..Default::default()
    };
    assert!(native::submit(&mut p, "bad").is_none());
    let c = native::submit(&mut p, "256").ok_or("missing equip")?;
    assert_eq!(c.payload, [0, 0, 1, 0]);
    assert!(native::submit(&mut p, "512").is_none());
    assert_eq!(p.item_definition, 256);
    oteryn_client_ui::hotkey_equip::apply_result(
        &mut p,
        &oteryn_client_runtime::server_mechanic::ServerMechanicResponse {
            command_id: 1,
            status: oteryn_client_runtime::server_mechanic::CommandStatus::Accepted,
            server_sequence: 1,
            payload: vec![8, 1],
        },
    );
    assert!(native::panel_text(&p).contains("Equip result:"));
    assert!(!p.pending);
    assert!(native::submit(&mut p, "0").is_none());
    oteryn_client_ui::hotkey_equip::apply_result(
        &mut p,
        &oteryn_client_runtime::server_mechanic::ServerMechanicResponse {
            command_id: 1,
            status: oteryn_client_runtime::server_mechanic::CommandStatus::Rejected,
            server_sequence: 1,
            payload: vec![],
        },
    );
    assert!(native::panel_text(&p).contains("refused"));
    Ok(())
}

#[test]
fn item_hotkeys_persist_per_character_and_negotiate_smart_sources()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::play::feature_0179_hotkey_equip::view::supported_capabilities;
    use crate::play::{PreferenceStore, SettingsState};
    let fixture = tempfile::tempdir()?;
    let root = fixture.path().join("item-hotkeys");
    std::fs::create_dir_all(&root)?;
    let base = root.join("preferences.json");
    let mut settings = SettingsState::new(Some(base.clone()));
    settings.select_character(Some([41; 16]));
    let (link, _, outbox) = play_channel();
    outbox.hotkey_equip_items(vec![256]);
    settings.sync_item_hotkeys(&link);
    assert!(link.hotkey_equip_assign(11, 256));
    link.set_smart_equip(false);
    settings.sync_item_hotkeys(&link);
    let saved = PreferenceStore::load(PreferenceStore::character_path(&base, [41; 16]))?;
    assert_eq!(
        saved.preferences().item_hotkeys.bindings[11].map(|id| id.get()),
        Some(256)
    );
    assert!(!saved.preferences().item_hotkeys.smart);
    assert!(!supported_capabilities([41; 16], Some(&base)).contains(&180));
    assert!(supported_capabilities([42; 16], Some(&base)).contains(&180));
    settings.select_character(Some([42; 16]));
    settings.sync_item_hotkeys(&link);
    assert!(
        link.hotkey_equip_panel()
            .bindings
            .iter()
            .all(Option::is_none)
    );
    settings.select_character(Some([41; 16]));
    settings.sync_item_hotkeys(&link);
    assert_eq!(
        link.hotkey_equip_panel().bindings[11].map(|id| id.get()),
        Some(256)
    );
    assert!(!link.hotkey_equip_panel().smart);
    let capabilities = supported_capabilities([41; 16], Some(&base));
    assert!(capabilities.windows(2).all(|pair| pair[0] < pair[1]));
    assert_eq!(
        capabilities.len() + 1,
        oteryn_session::CLIENT_SUPPORTED_CAPABILITIES.len()
    );
    Ok(())
}

#[test]
fn t041_object_selector_and_smart_option_persist() -> Result<(), Box<dyn std::error::Error>> {
    let (link, _commands, outbox) = play_channel();
    outbox.hotkey_equip_initialize(true);
    outbox.hotkey_equip_items(vec![256, 512]);
    // The selector only offers carried items and a slot clears with 0.
    assert!(link.hotkey_equip_assign(3, 512));
    assert_eq!(
        link.hotkey_equip_panel().bindings[3].map(std::num::NonZeroU32::get),
        Some(512)
    );
    assert!(!link.hotkey_equip_assign(4, 999));
    link.set_smart_equip(false);
    let fixture = tempfile::tempdir()?;
    let path = fixture.path().join("t041-item-hotkeys.json");
    let mut settings = crate::play::SettingsState::new(Some(path.clone()));
    settings.sync_item_hotkeys(&link);
    let saved = crate::play::SettingsState::new(Some(path.clone()));
    assert!(!saved.preferences.item_hotkeys.smart);
    assert_eq!(
        saved.preferences.item_hotkeys.bindings[3].map(std::num::NonZeroU32::get),
        Some(512)
    );
    assert!(link.hotkey_equip_assign(3, 0));
    assert!(link.hotkey_equip_panel().bindings[3].is_none());
    let _ = std::fs::remove_file(path);
    Ok(())
}

#[test]
fn an_item_key_equips_a_nested_carried_item_over_the_carried_capability()
-> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| oteryn_client_runtime::ClientRuntime::new()?.block_on(nested_equip())?)?
        .join()
        .map_err(|_| "nested equip test thread panicked")?
}

async fn nested_equip() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    use crate::play::tests::tests_audit::wire_admission;
    use oteryn_input_actions::{ButtonState, KeyCode, Modifiers, NormalizedInputEvent};
    use oteryn_protocol_oteryn::{self as wire, container_tree, item_view};
    use oteryn_session::item_movement::{EquipmentSlot, EquippedItem};
    use std::time::Duration;
    const LIMIT: Duration = Duration::from_secs(10);
    const HELMET: u32 = 3351;
    let item = |handle: u64, definition: u32| -> Result<_, std::num::TryFromIntError> {
        Ok(oteryn_session::ItemEntry {
            handle: handle.try_into()?,
            item_definition_ref: definition.try_into()?,
            count: std::num::NonZeroU32::MIN,
            sub_type: 0,
            appearance_id: 0,
        })
    };
    let views = |entries| container_tree::ContainerViews {
        views: vec![container_tree::ContainerView {
            view_id: 0,
            container_handle: std::num::NonZeroU64::MIN,
            parent_handle: None,
            capacity: 8,
            entries,
            browse: None,
        }],
    };
    let (session, mut peer) = wire_admission(1, &[4, 6, 12, 14, 179, 180], None).await?;
    let (link, commands, outbox) = play_channel();
    let task = tokio::spawn(crate::play::run_session(session?, commands, outbox));
    // The helmet lies in the opened backpack, which the character carries.
    let backpack = Some(item(1, 2854)?);
    let carried = item_view::CharacterInventory {
        main_backpack: backpack,
        ..Default::default()
    };
    let carried = item_view::encode_character_inventory_with_equip_drop(&carried, true)
        .map_err(|error| format!("{error:?}"))?;
    let frame = wire::encode_state_delta(
        1, 41, item_view::STATE_DOMAIN_CHARACTER_INVENTORY, 1, 2,
        item_view::DELTA_TYPE_CHARACTER_INVENTORY_V1, &carried,
    )?;
    oteryn_session::write_frame(&mut peer, &frame).await?;
    let nested = container_tree::encode_container_views(&views(vec![item(2, HELMET)?]))
        .map_err(|error| format!("{error:?}"))?;
    let frame = wire::encode_state_delta(
        1, 42, container_tree::STATE_DOMAIN_CONTAINER_VIEWS, 1, 2,
        container_tree::DELTA_TYPE_CONTAINER_VIEWS_V1, &nested,
    )?;
    oteryn_session::write_frame(&mut peer, &frame).await?;
    tokio::time::timeout(LIMIT, async {
        while !link.hotkey_equip_assign(0, HELMET) {
            tokio::task::yield_now().await;
        }
    })
    .await
    .map_err(|_| "the nested item was never offered")?;
    assert!(link.hotkey_equip_panel().smart_active);
    assert!(link.hotkey_equip_input(&[NormalizedInputEvent::Key {
        code: KeyCode::new(58)?,
        state: ButtonState::Pressed,
        modifiers: Modifiers::NONE,
        repeat: false,
    }]));
    let sent = tokio::time::timeout(LIMIT, oteryn_session::read_frame(&mut peer)).await??;
    let sent = wire::decode_wire_envelope(&sent)?;
    let sent = sent.client_command(1)?;
    assert_eq!((sent.command_type, sent.payload), (348, &HELMET.to_be_bytes()[..]));
    // The server takes the nested helmet and puts it on.
    let worn = item_view::CharacterInventory {
        main_backpack: backpack,
        equipment: vec![EquippedItem { slot: EquipmentSlot::Head, item: item(2, HELMET)? }],
        ..Default::default()
    };
    let worn = item_view::encode_character_inventory_with_equip_drop(&worn, true)
        .map_err(|error| format!("{error:?}"))?;
    let emptied = container_tree::encode_container_views(&views(vec![]))
        .map_err(|error| format!("{error:?}"))?;
    let moved = item_view::encode_item_move_result(oteryn_session::ItemMoveOutcome::Moved)
        .map_err(|error| format!("{error:?}"))?;
    for frame in [
        wire::encode_state_delta(
            1, 43, item_view::STATE_DOMAIN_CHARACTER_INVENTORY, 2, 3,
            item_view::DELTA_TYPE_CHARACTER_INVENTORY_V1, &worn,
        )?,
        wire::encode_state_delta(
            1, 44, container_tree::STATE_DOMAIN_CONTAINER_VIEWS, 2, 3,
            container_tree::DELTA_TYPE_CONTAINER_VIEWS_V1, &emptied,
        )?,
        wire::encode_command_result(
            1, 45, sent.command_id, oteryn_session::CommandStatus::Accepted, &moved,
        )?,
    ] {
        oteryn_session::write_frame(&mut peer, &frame).await?;
    }
    tokio::time::timeout(LIMIT, async {
        while link.hotkey_equip_panel().outcome != Some(oteryn_session::ItemMoveOutcome::Moved)
            || link.inventory_panel().inventory.is_none_or(|carried| {
                carried
                    .equipment
                    .iter()
                    .all(|worn| worn.item.item_definition_ref.get() != HELMET)
            })
        {
            tokio::task::yield_now().await;
        }
    })
    .await
    .map_err(|_| "the equipped helmet was never shown")?;
    drop(link);
    tokio::time::timeout(LIMIT, task).await??;
    Ok(())
}

#[cfg(bevy_shell)]
#[test]
fn a_refused_item_key_shows_the_reason_on_screen() -> Result<(), Box<dyn std::error::Error>> {
    use oteryn_input_actions::{ButtonState, KeyCode, Modifiers, NormalizedInputEvent};
    let (link, _commands, outbox) = play_channel();
    outbox.hotkey_equip_initialize(true);
    outbox.hotkey_equip_items(vec![256]);
    assert!(link.hotkey_equip_assign(0, 256));
    assert!(link.hotkey_equip_input(&[NormalizedInputEvent::Key {
        code: KeyCode::new(58)?,
        state: ButtonState::Pressed,
        modifiers: Modifiers::NONE,
        repeat: false,
    }]));
    outbox.hotkey_equip_result(
        &oteryn_client_runtime::server_mechanic::ServerMechanicResponse {
            command_id: 1,
            status: oteryn_session::CommandStatus::Accepted,
            server_sequence: 1,
            payload: vec![8, 9],
        },
    );
    let mailbox = crate::play::mailbox::lock(&link.mailbox);
    assert_eq!(
        mailbox
            .window_notices
            .iter()
            .map(|notice| notice.text.as_str())
            .collect::<Vec<_>>(),
        ["The server refused the equip action"]
    );
    Ok(())
}
