//! Item keys set to "Use at cursor position".
use super::*;

/// A potion key set to "Use at cursor position", with the pointer on the player and on nothing.
#[test]
fn a_potion_key_at_the_cursor_drinks_on_oneself_and_asks_off_the_map()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::play::feature_local_spell_action_bar::view::drink;
    use crate::play::{BarAction, ItemUseMode};
    let potion = crate::play::PreferenceStore::item_definition_ref(266).ok_or("no potion")?;
    for (away, drunk) in [(0, true), (3, false)] {
        let mut view = item_map_view()?;
        let (link, mut commands, outbox) = play_channel();
        outbox.targeting_initialize(true);
        let mut item = carried(2)?;
        item.item_definition_ref = potion.try_into()?;
        outbox.inventory_initialize(
            Some(oteryn_session::CharacterInventory {
                main_backpack: Some(item),
                ..Default::default()
            }),
            false,
        );
        outbox.hotkey_own_actor(Some(oteryn_session::WorldSpatialEntity {
            motion: None,
            display_name: None,
            kind: oteryn_session::EntityKind::Player,
            entity: oteryn_session::EntityRef {
                identity: [3; 16],
                generation: 1,
            },
            position: ActorPosition {
                x: view.own.x,
                y: view.own.y,
                floor: view.floor,
            },
            detail: oteryn_session::EntityDetail::Actor {
                direction: oteryn_session::StepDirection::South,
                appearance_ref: 1,
                health_percent: 100,
            },
        }));
        assert!(link.assign_bar_action(
            0,
            BarAction::Use {
                definition: item.item_definition_ref,
                sub_type: None,
                mode: ItemUseMode::CursorPosition,
            }
        ));
        let tile = TileCoord::new(view.own.x, view.own.y + away);
        let [x, y] = view.scene.view().tile_to_screen(tile);
        view.creature_drag.pointer = Some((f64::from(x) + 1., f64::from(y) + 1.));
        view.observe_bar_pointer(&link);
        link.cast_spell_slot(NonZeroU32::MIN);
        if drunk {
            let crate::combat_input::PlayCommand::WorldContext(command) = commands.try_recv()?
            else {
                return Err("unexpected command".into());
            };
            let sent = drink(&crate::play::mailbox::lock(&link.mailbox), command);
            assert_eq!(sent.action, Action::Use);
            assert_eq!(sent.target, Target::Item(item.handle));
        } else {
            assert!(commands.try_recv().is_err(), "used where there is no tile");
            assert!(
                crate::play::mailbox::lock(&link.mailbox)
                    .world_context
                    .cancel_targeting(),
                "the player picks the target"
            );
        }
    }
    Ok(())
}
