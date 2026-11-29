use super::*;
use oteryn_input_actions::{KeyCode, Modifiers};

#[test]
fn inventory_selection_tracks_handles_instead_of_rows() -> Result<(), Box<dyn std::error::Error>> {
    let entry = ItemEntry {
        appearance_id: 0,
        handle: 7.try_into()?,
        item_definition_ref: 100.try_into()?,
        count: 2.try_into()?,
        sub_type: 5,
    };
    let mut panel = InventoryPanel::default();
    assert!(panel.text().contains("unavailable"));
    assert!(!panel.select(entry.handle));
    panel.apply(Some(CharacterInventory {
        main_backpack: Some(entry),
        ..Default::default()
    }));
    assert!(panel.select(entry.handle));
    let changed = ItemEntry {
        count: 9.try_into()?,
        ..entry
    };
    panel.apply(Some(CharacterInventory {
        main_backpack: Some(changed),
        ..Default::default()
    }));
    assert_eq!(panel.selected_item(), Some(changed));
    assert!(panel.text().contains("100 ×9"));
    panel.apply(Some(CharacterInventory::default()));
    assert_eq!(panel.selected_item(), None);
    assert_eq!(panel.text(), "Backpack empty");
    panel.apply(None);
    assert_eq!(panel.rows(), vec![]);
    Ok(())
}

#[test]
fn inventory_open_key_is_exact_and_ignores_repeats() -> Result<(), Box<dyn std::error::Error>> {
    let code = KeyCode::new(12)?;
    let key = |state, modifiers, repeat| NormalizedInputEvent::Key {
        code,
        state,
        modifiers,
        repeat,
    };
    let ctrl = Modifiers::one(Modifier::Control);
    assert!(open_key(&[key(ButtonState::Pressed, ctrl, false)]));
    assert!(!open_key(&[key(ButtonState::Released, ctrl, false)]));
    assert!(!open_key(&[key(ButtonState::Pressed, ctrl, true)]));
    assert!(!open_key(&[key(
        ButtonState::Pressed,
        Modifiers::default(),
        false
    )]));
    for modifier in [Modifier::Alt, Modifier::Shift, Modifier::Super] {
        assert!(!open_key(&[key(
            ButtonState::Pressed,
            ctrl.with(modifier),
            false
        )]));
    }
    Ok(())
}

mod m09_replay {
    //! M09 verifies the original ordered command and inventory envelopes from a live run.
    use super::*;
    use oteryn_protocol_oteryn::{
        CommandStatus, Direction, MessageType, decode_command_result, decode_state_delta,
        decode_wire_envelope, item_view, world_object,
    };
    use std::{fs, io, path::PathBuf};

    type ReplayResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

    fn take<const N: usize>(bytes: &mut &[u8]) -> ReplayResult<[u8; N]> {
        let (value, tail) = bytes.split_first_chunk().ok_or("truncated M09 capture")?;
        *bytes = tail;
        Ok(*value)
    }

    #[test]
    #[ignore = "requires the fresh live M09 capture; selected explicitly by the qualification runner"]
    fn e2e_m09_replays_yield_inventory_and_rejects_invalid_payload() -> ReplayResult {
        let root = PathBuf::from(
            std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("missing live M09 capture directory")?,
        );
        let bytes = fs::read(root.join("m09-wire.bin"))?;
        let mut wire = bytes.as_slice();
        assert_eq!(&take::<5>(&mut wire)?, b"M09W2");
        let session = take::<16>(&mut wire)?;
        assert_ne!(session, [0; 16]);
        let session_hex = session
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        assert_eq!(session_hex, std::env::var("M09_REPLAY_SESSION")?);
        use oteryn_protocol_oteryn::{npc_service, world_map};
        let content_generation = take::<32>(&mut wire)?;
        let bundle_digest = take::<32>(&mut wire)?;
        let reset_epoch = u64::from_be_bytes(take(&mut wire)?);
        use oteryn_protocol_oteryn::world_spatial::ActorPosition;
        let origin = ActorPosition {
            x: i32::from_be_bytes(take(&mut wire)?),
            y: i32::from_be_bytes(take(&mut wire)?),
            floor: i16::from_be_bytes(take(&mut wire)?),
        };
        let first_visible_floor = i16::from_be_bytes(take(&mut wire)?);
        let fresh = u16::from_be_bytes(take(&mut wire)?);
        let spent = match fresh {
            4597..=4602 => fresh + 12,
            629..=634 => fresh + 4180,
            _ => return Err("M09 unsupported ordinary fresh water appearance".into()),
        };
        let rod_buy = u64::from_be_bytes(take(&mut wire)?);
        let bait_buy = u64::from_be_bytes(take(&mut wire)?);
        let catch = u64::from_be_bytes(take(&mut wire)?);
        let refusal = u64::from_be_bytes(take(&mut wire)?);
        assert!(rod_buy < bait_buy && bait_buy < catch);
        assert_eq!(catch.checked_add(1), Some(refusal));
        let rod = u32::from_be_bytes(take(&mut wire)?);
        let worm = u32::from_be_bytes(take(&mut wire)?);
        let fish = u32::from_be_bytes(take(&mut wire)?);
        assert!(rod != 0 && worm != 0 && fish != 0);
        assert!(rod != worm && rod != fish && worm != fish);

        let mut generation = None;
        let mut sequence: Option<u64> = None;
        let mut before = None;
        let mut after = None;
        let mut caught = false;
        let mut refused = false;
        let mut rod_purchase = false;
        let mut bait_purchase = false;
        let mut purchase_reply = None;
        let mut purchase_intent = None;
        let mut inventory_revision = None;
        let mut map_publications = Vec::new();
        let mut catch_intent = None;
        let mut refusal_intent = None;
        while !wire.is_empty() {
            let length = u32::from_be_bytes(take(&mut wire)?) as usize;
            let (frame, tail) = wire.split_at_checked(length).ok_or("truncated M09 frame")?;
            wire = tail;
            let envelope = decode_wire_envelope(frame)?;
            if envelope.message_type() == MessageType::ClientCommand {
                let command = envelope
                    .client_command(*generation.get_or_insert(envelope.connection_generation()))?;
                if command.command_id == rod_buy || command.command_id == bait_buy {
                    assert_eq!(
                        command.command_type,
                        npc_service::COMMAND_TYPE_NPC_TRADE_INTENT
                    );
                    assert!(purchase_intent.replace(command.command_id).is_none());
                }
                if command.command_id == catch || command.command_id == refusal {
                    assert_eq!(command.command_type, world_object::COMMAND_TYPE_USE_INTENT);
                    let intent = if command.command_id == catch {
                        assert!(!caught);
                        &mut catch_intent
                    } else {
                        assert!(caught && !refused);
                        &mut refusal_intent
                    };
                    assert!(
                        intent.replace(command.payload).is_none(),
                        "duplicate USE command"
                    );
                }
                continue;
            }
            envelope.validate(Direction::ServerToClient, true)?;
            assert_eq!(
                *generation.get_or_insert(envelope.connection_generation()),
                envelope.connection_generation()
            );
            if envelope.message_type() == MessageType::LivenessProbe {
                continue;
            }
            if let Some(previous) = sequence {
                assert_eq!(previous.checked_add(1), Some(envelope.server_sequence()));
            }
            sequence = Some(envelope.server_sequence());
            match envelope.message_type() {
                MessageType::CommandResult => {
                    let result = decode_command_result(envelope.payload())?;
                    if result.command_id == rod_buy || result.command_id == bait_buy {
                        assert_eq!(purchase_intent.take(), Some(result.command_id));
                        assert_eq!(result.status, CommandStatus::Accepted);
                        assert_eq!(
                            npc_service::decode_npc_intent_result(result.payload)
                                .map_err(|err| io::Error::other(format!("{err:?}")))?,
                            npc_service::NpcIntentDisposition::Ok,
                        );
                        assert!(purchase_reply.replace(result.command_id).is_none());
                    }
                    if result.command_id == catch || result.command_id == refusal {
                        let expected = if result.command_id == catch {
                            assert!(
                                !caught && !refused && before.is_some() && catch_intent.is_some()
                            );
                            caught = true;
                            world_object::UseDisposition::Committed
                        } else {
                            assert!(
                                caught && !refused && after.is_some() && refusal_intent.is_some()
                            );
                            refused = true;
                            world_object::UseDisposition::NothingToUse
                        };
                        assert_eq!(result.status, CommandStatus::Accepted);
                        assert_eq!(
                            world_object::decode_use_result(result.payload)
                                .map_err(|err| io::Error::other(format!("{err:?}")))?,
                            expected
                        );
                    }
                }
                MessageType::StateDelta => {
                    let delta = decode_state_delta(envelope.payload())?;
                    if caught
                        && !refused
                        && delta.domain_id == world_map::STATE_DOMAIN_WORLD_MAP_VIEW
                    {
                        assert_eq!(
                            delta.delta_type,
                            world_map::DELTA_TYPE_WORLD_MAP_VIEW_DELTA_V1
                        );
                        map_publications.push(delta.payload);
                    }
                    if delta.domain_id != item_view::STATE_DOMAIN_CHARACTER_INVENTORY {
                        continue;
                    }
                    assert_eq!(
                        delta.delta_type,
                        item_view::DELTA_TYPE_CHARACTER_INVENTORY_V1
                    );
                    if let Some(previous) = inventory_revision {
                        assert_eq!(delta.base_revision, previous, "M09 inventory revision gap");
                    }
                    assert_eq!(delta.base_revision.checked_add(1), Some(delta.new_revision));
                    inventory_revision = Some(delta.new_revision);
                    let inventory = item_view::decode_character_inventory_with_appearances(
                        delta.payload,
                        true,
                        true,
                    )
                    .map_err(|err| io::Error::other(format!("{err:?}")))?;
                    if caught {
                        assert!(
                            !refused && after.replace(inventory).is_none(),
                            "extra inventory publication"
                        );
                    } else {
                        let command = purchase_reply
                            .take()
                            .ok_or("unattributed pre-catch inventory publication")?;
                        let attribution = delta
                            .npc_purchase_attribution
                            .ok_or("missing BUY attribution")?;
                        assert!(attribution.command_ids().eq([command]));
                        if command == rod_buy {
                            assert!(!rod_purchase && !bait_purchase);
                            rod_purchase = true;
                            assert_eq!(
                                inventory
                                    .entries
                                    .iter()
                                    .filter(|entry| entry.item_definition_ref.get() == rod
                                        && entry.count.get() == 1)
                                    .count(),
                                1
                            );
                        } else {
                            assert_eq!(command, bait_buy);
                            assert!(rod_purchase && !bait_purchase);
                            bait_purchase = true;
                            before = Some(inventory);
                        }
                    }
                }
                other => return Err(format!("unexpected M09 frame {other:?}").into()),
            }
        }
        assert!(rod_purchase && bait_purchase && caught && refused);
        let before = before.ok_or("missing bait purchase publication")?;
        let after = after.ok_or("missing first catch publication")?;
        let count = |view: &item_view::CharacterInventory, definition| -> u64 {
            view.entries
                .iter()
                .filter(|entry| entry.item_definition_ref.get() == definition)
                .map(|entry| u64::from(entry.count.get()))
                .sum()
        };
        assert_eq!(
            (
                count(&before, rod),
                count(&before, worm),
                count(&before, fish)
            ),
            (1, 1, 0)
        );
        assert_eq!(
            (count(&after, rod), count(&after, worm), count(&after, fish)),
            (1, 0, 1)
        );
        assert_eq!(before.main_backpack, after.main_backpack);
        assert_eq!(before.equipment, after.equipment);
        let collateral = |view: &item_view::CharacterInventory| {
            view.entries
                .iter()
                .filter(|entry| ![fish, worm].contains(&entry.item_definition_ref.get()))
                .copied()
                .collect::<Vec<_>>()
        };
        assert_eq!(collateral(&before), collateral(&after));

        let catch_intent = catch_intent.ok_or("missing live catch command")?;
        let control = world_object::decode_use_intent_target(
            &[
                world_object::CAPABILITY_ITEM_USE_V1,
                oteryn_protocol_oteryn::world_interaction::CAPABILITY_WORLD_INTERACTION_V1,
            ],
            refusal_intent.ok_or("missing no-bait command")?,
        )
        .map_err(|err| io::Error::other(format!("{err:?}")))?;
        let Some(world_object::MapUseTarget::Object(control_target)) = control.use_with_map_item
        else {
            return Err("no-bait command did not target fresh control water".into());
        };
        let intent = world_object::decode_use_intent_target(
            &[
                world_object::CAPABILITY_ITEM_USE_V1,
                oteryn_protocol_oteryn::world_interaction::CAPABILITY_WORLD_INTERACTION_V1,
            ],
            catch_intent,
        )
        .map_err(|err| io::Error::other(format!("{err:?}")))?;
        let Some(world_object::MapUseTarget::Object(water)) = intent.use_with_map_item else {
            return Err("live catch did not target a water object".into());
        };
        assert_eq!(control.target, intent.target);
        assert_eq!(water.expected_revision, 0);
        assert_eq!(control_target.expected_revision, 0);
        assert_ne!(water.placement, control_target.placement);
        let (digest, packed) = water
            .placement
            .split_first_chunk::<32>()
            .ok_or("missing placement digest")?;
        assert_eq!(*digest, bundle_digest);
        let key = u64::from_be_bytes(packed.try_into()?);
        assert_eq!(key >> 48, 0);
        let at = ActorPosition {
            x: ((key >> 32) & 0xffff) as i32,
            y: ((key >> 16) & 0xffff) as i32,
            floor: ((key >> 8) & 0xff) as i16,
        };
        let ordinal = (key & 0xff) as u8;
        let binding = world_map::MapViewHeader {
            content_generation,
            bundle_digest,
            reset_epoch,
            origin,
            first_visible_floor,
        };
        let mut depleted = 0;
        for bytes in map_publications {
            let delta = world_map::decode_world_map_delta(&binding, bytes)
                .map_err(|err| io::Error::other(format!("M09 map delta: {err:?}")))?;
            for tile in delta.tiles.iter().filter(|tile| tile.position == at) {
                for item in &tile.items {
                    if let world_map::MapOrigin::BaseOrdinal {
                        ordinal: observed,
                        object_revision,
                    } = item.origin
                        && observed == ordinal
                    {
                        assert_eq!(object_revision, 1);
                        assert_eq!(item.appearance_id, spent);
                        depleted += 1;
                    }
                }
            }
        }
        assert_eq!(depleted, 1, "M09 catch must deplete the exact target once");
        let held_rod = before
            .entries
            .iter()
            .find(|entry| entry.item_definition_ref.get() == rod)
            .ok_or("live rod absent")?
            .handle;
        assert_eq!(intent.target, world_object::UseTarget::Item(held_rod));
        let mut menu = crate::world_interaction::menu::State::default();
        menu.begin_targeting(held_rod);
        use oteryn_client_runtime::{
            item_use,
            world_interaction::{Action, Target},
        };
        assert_eq!(menu.targeting_action(), Some(Action::UseOn(held_rod)));
        assert_eq!(
            item_use::use_with_payload(held_rod, &Target::Object(water))?,
            catch_intent
        );

        let mut panel = InventoryPanel::default();
        assert!(open_key(&[NormalizedInputEvent::Key {
            code: oteryn_input_actions::KeyCode::new(12)?,
            state: ButtonState::Pressed,
            modifiers: oteryn_input_actions::Modifiers::one(Modifier::Control),
            repeat: false,
        }]));
        panel.open = true;
        panel.apply(Some(before));
        assert!(
            panel
                .rows()
                .iter()
                .all(|entry| entry.item_definition_ref.get() != fish)
        );
        let mut fish_rows = after
            .entries
            .iter()
            .filter(|entry| entry.item_definition_ref.get() == fish);
        let caught = *fish_rows
            .next()
            .ok_or("caught fish is absent from the backpack")?;
        assert!(fish_rows.next().is_none());
        assert_ne!(caught.appearance_id, 0);
        panel.apply(Some(after));
        assert!(panel.select(caught.handle));
        assert_eq!(panel.selected_item(), Some(caught));
        assert_eq!(
            panel.text(),
            lfmt!(
                "Selected: {} ×{} (handle {}, subtype {})",
                caught.item_definition_ref,
                1,
                caught.handle,
                caught.sub_type
            )
        );
        Ok(())
    }
}
