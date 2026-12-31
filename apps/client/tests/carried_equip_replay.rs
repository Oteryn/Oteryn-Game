//! Q02 native play replay. Regenerate the fixture with the routed
//! `q02_carried_equip_postgres` case and `OTERYN_Q02_CAPTURE` set to its path.
use oteryn_client::play::{play_channel, run_session};
use oteryn_input_actions::{ButtonState, KeyCode, Modifiers, NormalizedInputEvent};
use oteryn_protocol_oteryn::{self as wire, item_view::EquipmentSlot};
use oteryn_session::{Admission, ItemMoveOutcome, Session, hotkey_equip};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

type Error = Box<dyn std::error::Error + Send + Sync>;
const CAPTURE: &str = include_str!(
    "../../../crates/client-play/src/features/0179-hotkey-equip/tests/carried_equip_capture.txt"
);

#[test]
fn q02_native_replays_nested_carried_equip() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async { tokio::time::timeout(Duration::from_secs(5), replay()).await? })
        })?
        .join()
        .map_err(|_| "Q02 replay thread panicked")?
}

async fn replay() -> Result<(), Error> {
    let definition = field("definition")?.parse::<std::num::NonZeroU32>()?;
    let (stream, mut recorded_peer) = tokio::io::duplex(256 * 1024);
    let peer = async {
        let size = usize::try_from(recorded_peer.read_u32().await?)?;
        let mut bootstrap = vec![0; size];
        recorded_peer.read_exact(&mut bootstrap).await?;
        assert_eq!(
            wire::decode_wire_envelope(&bootstrap)?.message_type(),
            wire::MessageType::ClientBootstrap
        );
        recorded_peer.write_all(&bytes("admission")?).await?;
        for (request, response) in [
            ("main_request", "main_open"),
            ("bag_request", "bag_open"),
            ("equip_request", "equipped"),
        ] {
            let expected = bytes(request)?;
            let mut actual = vec![0; expected.len()];
            recorded_peer.read_exact(&mut actual).await?;
            assert_eq!(actual, expected, "{request}");
            recorded_peer.write_all(&bytes(response)?).await?;
        }
        Ok::<_, Error>(())
    };
    let player = async {
        let session = Session::admit(
            stream,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&[
                    41, 2, 3, 4, 5, 6, 0x70, 8, 0x80, 10, 11, 12, 13, 14, 15, 41,
                ])?,
                admission_material: b"Q02 replay fixture",
                client_build_id: "q02-carried-equip",
                supported_capabilities: oteryn_session::CLIENT_SUPPORTED_CAPABILITIES,
                deadline: Duration::from_secs(5),
            },
        )
        .await?;
        assert!(session.is_selected(hotkey_equip::CAPABILITY_HOTKEY_EQUIP_CARRIED_V1));
        let (link, commands, outbox) = play_channel();
        let play = std::pin::pin!(run_session(session, commands, outbox));
        let exercise = async {
            let main = wait_for(|| link.inventory_panel().inventory?.main_backpack).await;
            wait_for(|| link.hotkey_equip_panel().smart_active.then_some(())).await;
            assert!(!link.hotkey_equip_assign(0, definition.get()));
            assert!(link.inventory_select(main.handle));
            assert!(link.inventory_open_container());
            let (view_id, bag) = wait_for(|| {
                let panel = link.container_panel();
                let views = panel.views.filter(|_| !panel.pending)?;
                let view = views
                    .views
                    .iter()
                    .find(|view| view.container_handle == main.handle)?;
                Some((view.view_id, *view.entries.first()?))
            })
            .await;
            assert_ne!(bag.item_definition_ref, definition);
            assert!(!link.hotkey_equip_assign(0, definition.get()));
            assert!(link.container_open_nested(view_id, main.handle, bag.handle, true));
            let nested = wait_for(|| {
                link.container_panel()
                    .views?
                    .views
                    .into_iter()
                    .find(|view| view.container_handle == bag.handle && !view.entries.is_empty())
            })
            .await;
            assert_eq!(nested.parent_handle, Some(main.handle));
            assert_eq!(nested.entries.len(), 1);
            assert_eq!(nested.entries[0].item_definition_ref, definition);
            wait_for(|| {
                link.hotkey_equip_panel()
                    .items
                    .contains(&definition.get())
                    .then_some(())
            })
            .await;
            assert!(link.hotkey_equip_assign(0, definition.get()));
            assert_eq!(link.hotkey_equip_panel().bindings[0], Some(definition));
            assert!(link.hotkey_equip_input(&[NormalizedInputEvent::Key {
                code: KeyCode::new(58)?,
                state: ButtonState::Pressed,
                modifiers: Modifiers::NONE,
                repeat: false,
            }]));
            wait_for(|| link.hotkey_equip_panel().outcome).await;
            assert_eq!(
                link.hotkey_equip_panel().outcome,
                Some(ItemMoveOutcome::Moved)
            );
            let inventory = wait_for(|| {
                link.inventory_panel()
                    .inventory
                    .filter(|inventory| !inventory.equipment.is_empty())
            })
            .await;
            assert_eq!(inventory.equipment.len(), 1);
            assert_eq!(inventory.equipment[0].slot, EquipmentSlot::RightHand);
            assert_eq!(inventory.equipment[0].item.item_definition_ref, definition);
            wait_for(|| {
                link.container_panel()
                    .views?
                    .views
                    .into_iter()
                    .find(|view| view.container_handle == bag.handle && view.entries.is_empty())
            })
            .await;
            Ok::<_, Error>(())
        };
        // Keep the real session task and peer alive until the UI has applied the last delta.
        tokio::select! {
            result = exercise => result,
            () = play => Err("native play ended before applying the captured equipment".into()),
        }
    };
    tokio::try_join!(peer, player)?;
    Ok(())
}

fn field(name: &str) -> Result<&'static str, Error> {
    CAPTURE
        .lines()
        .find_map(|line| {
            let (key, value) = line.split_once('=')?;
            (key == name).then_some(value)
        })
        .ok_or_else(|| format!("Q02 capture missing {name}").into())
}

fn bytes(name: &str) -> Result<Vec<u8>, Error> {
    let hex = field(name)?;
    if hex.is_empty() || !hex.len().is_multiple_of(2) || !hex.is_ascii() {
        return Err(format!("invalid Q02 byte field {name}").into());
    }
    (0..hex.len())
        .step_by(2)
        .map(|offset| Ok(u8::from_str_radix(&hex[offset..offset + 2], 16)?))
        .collect()
}

async fn wait_for<T>(mut observe: impl FnMut() -> Option<T>) -> T {
    loop {
        if let Some(value) = observe() {
            return value;
        }
        tokio::task::yield_now().await;
    }
}
