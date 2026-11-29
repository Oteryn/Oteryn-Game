pub(super) mod peer {
    include!("peer.rs");
}
struct Selected(bool);
impl crate::play::Stepper for Selected {
    async fn step(
        &mut self,
        _: oteryn_session::StepDirection,
    ) -> Result<oteryn_session::StepOutcome, oteryn_session::SessionError> {
        Err(oteryn_session::SessionError::SessionUnusable)
    }
    async fn serve(&mut self, _: std::time::Duration) -> Result<(), oteryn_session::SessionError> {
        Ok(())
    }
    fn drain(&mut self) -> Vec<oteryn_session::SessionEvent> {
        Vec::new()
    }
    async fn combat(
        &mut self,
        _: crate::combat_input::CombatCommand,
    ) -> Result<crate::combat_input::CombatReport, oteryn_session::SessionError> {
        Err(oteryn_session::SessionError::SessionUnusable)
    }
    async fn logout(
        &mut self,
    ) -> Result<Option<oteryn_session::LogoutResult>, oteryn_session::SessionError> {
        Ok(None)
    }

    fn server_mechanic_selected(&self, capability: u32) -> bool {
        capability != oteryn_session::quick_loot::CAPABILITY_QUICK_LOOT_DESTINATIONS_V1 || self.0
    }
}
#[test]
fn cp02_0098_quick_loot_scenario() {
    let (link, mut rx, outbox) = crate::play::play_channel();
    assert!(
        !link.quick_loot_action(oteryn_client_ui::quick_loot::Action::Clear(
            oteryn_client_ui::quick_loot::QuickLootFilterMode::Skip
        ))
    );
    outbox.discovery_initialize(&Selected(false));
    assert!(
        link.quick_loot_action(oteryn_client_ui::quick_loot::Action::Clear(
            oteryn_client_ui::quick_loot::QuickLootFilterMode::Skip
        ))
    );
    assert!(
        matches!(rx.try_recv(), Ok(crate::combat_input::PlayCommand::ServerMechanic(command)) if command.capability == 98 && command.command_type == 114)
    );
}

#[test]
fn cp02_quick_loot_native_session_scenario() -> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_runtime::server_mechanic::ServerMechanicCommand;
    use oteryn_client_ui::quick_loot::*;
    peer::scenario(|link, push, wait| {
        wait(&|| link.quick_loot_panel().filter_mode == Some(QuickLootFilterMode::Accept));
        let panel = link.quick_loot_panel();
        assert_eq!(panel.skipped, std::collections::BTreeSet::from([4]));
        assert_eq!(panel.accepted, std::collections::BTreeSet::from([7]));
        let request = QuickLootRequest {
            action: QuickLootAction::FilterAdd,
            corpse: None,
            selected_item: None,
            review_filters: false,
            category: None,
            recipient: None,
            recipient_id: None,
            fallback_to_main: false,
            filter_mode: Some(QuickLootFilterMode::Skip),
            filter_definition_ref: Some(42),
        };
        push(peer::Exchange {
            command: ServerMechanicCommand {
                capability: 98,
                command_type: 114,
                payload: encode_quick_loot_request(&request)
                    .map_err(|error| format!("{error:?}"))?,
            },
            payload: encode_quick_loot_result(&QuickLootResult {
                items: vec![],
                committed_corpse_count: None,
            })
            .map_err(|error| format!("{error:?}"))?,
            status: oteryn_session::CommandStatus::Accepted,
        });
        assert!(link.discovery_action(98, 2, &["42".into(), "1".into()], 0));
        wait(&|| link.discovery_panel().loot.confirmed.len() == 1);
        assert!(!link.discovery_action(98, 2, &["0".into(), "1".into()], 0));
        assert_eq!(link.discovery_panel().loot.confirmed.len(), 1);
        Ok(())
    })
}

#[test]
fn selected_item_loot_click_round_trip() -> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_runtime::server_mechanic::ServerMechanicCommand;
    use oteryn_session::{
        ActorPosition, AppliedDelta, CommandStatus, EntityDetail, EntityKind, EntityRef, ItemEntry,
        ItemHandle, OpenContainer, SessionEvent, WorldSpatialEntity,
    };

    let corpse = [7; 16];
    let container = ItemHandle::new(40).ok_or("corpse handle")?;
    let entry = |handle: u64| -> Result<ItemEntry, Box<dyn std::error::Error>> {
        Ok(ItemEntry {
            appearance_id: 0,
            handle: handle.try_into()?,
            item_definition_ref: 42.try_into()?,
            count: 1.try_into()?,
            sub_type: 0,
        })
    };
    let taken = entry(41)?;
    let remaining = entry(42)?;
    let opened = OpenContainer {
        container_handle: Some(container),
        entries: vec![taken, remaining],
    };
    let after = OpenContainer {
        container_handle: Some(container),
        entries: vec![remaining],
    };
    let delta = |revision, value| {
        SessionEvent::OpenContainer(AppliedDelta {
            server_sequence: revision + 10,
            base_revision: revision - 1,
            new_revision: revision,
            value,
        })
    };
    let visible_corpse = WorldSpatialEntity {
        motion: None,
        display_name: None,
        kind: EntityKind::Corpse,
        entity: EntityRef {
            identity: corpse,
            generation: 0,
        },
        position: ActorPosition {
            x: 100,
            y: 100,
            floor: 7,
        },
        detail: EntityDetail::Object {
            item_definition_ref: 43,
            quantity: 1,
            item_handle: Some(container),
        },
    };
    peer::scenario_with_events(
        vec![delta(1, opened.clone())],
        vec![visible_corpse],
        move |link, push, wait| {
            wait(&|| {
                let view = link.corpse_loot_view();
                view.contents == opened && view.identity == Some(corpse)
            });
            let exchange = |item: ItemHandle, payload, status| peer::Exchange {
                command: ServerMechanicCommand {
                    capability: 98,
                    command_type: 114,
                    payload: [
                        &[0x08, 1, 0x12, 16][..],
                        &corpse,
                        &[0x4a, 8],
                        &item.get().to_le_bytes(),
                    ]
                    .concat(),
                },
                payload,
                status,
            };
            push(
                exchange(taken.handle, vec![0x10, 1], CommandStatus::Accepted),
                vec![delta(2, after.clone())],
            );
            assert!(link.quick_loot_corpse_item(container, corpse, taken.handle));
            wait(&|| {
                let view = link.corpse_loot_view();
                view.contents == after && view.feedback == Some("Item moved")
            });
            assert!(!link.quick_loot_corpse_item(container, corpse, taken.handle));

            push(
                exchange(remaining.handle, vec![0x08, 0x01], CommandStatus::Rejected),
                vec![],
            );
            assert!(link.quick_loot_corpse_item(container, corpse, remaining.handle));
            wait(&|| link.corpse_loot_view().feedback == Some("Item is no longer available"));
            let view = link.corpse_loot_view();
            assert_eq!(view.identity, Some(corpse));
            assert_eq!(view.contents, after);
            assert!(link.quick_loot_panel().pending.is_none());
            Ok(())
        },
    )
}

#[test]
fn corpse_loot_click_without_selected_item_is_unchanged() -> Result<(), Box<dyn std::error::Error>>
{
    let (link, mut rx, outbox) = crate::play::play_channel();
    outbox.discovery_initialize(&Selected(false));
    let corpse = [7; 16];
    assert!(link.quick_loot_action(oteryn_client_ui::quick_loot::Action::Corpse(corpse)));
    let crate::combat_input::PlayCommand::ServerMechanic(command) = rx.try_recv()? else {
        return Err("wrong command".into());
    };
    assert_eq!((command.capability, command.command_type), (98, 114));
    assert_eq!(
        command.payload,
        [&[0x08, 1, 0x12, 16][..], &corpse].concat()
    );
    Ok(())
}

#[test]
fn cp02_clear_uses_selected_filter_list() -> Result<(), Box<dyn std::error::Error>> {
    let (link, mut rx, outbox) = crate::play::play_channel();
    outbox.discovery_initialize(&Selected(false));
    assert!(link.discovery_action(98, 4, &["".into(), "2".into()], 0));
    let crate::combat_input::PlayCommand::ServerMechanic(command) = rx.try_recv()? else {
        return Err("wrong command".into());
    };
    let wire = oteryn_client_ui::quick_loot::decode_quick_loot_request(&command.payload)
        .map_err(|error| format!("{error:?}"))?;
    assert_eq!(
        wire.filter_mode,
        Some(oteryn_client_ui::quick_loot::QuickLootFilterMode::Accept)
    );
    Ok(())
}

#[test]
fn cp02_destination_controls_encode_existing_wire_and_reject_invalid_ids()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_ui::quick_loot::*;
    let (link, mut rx, outbox) = crate::play::play_channel();
    outbox.discovery_initialize(&Selected(false));
    assert!(!link.discovery_action(
        98,
        6,
        &["", "1", "1", "1", "2", "bad"].map(str::to_owned),
        0
    ));
    assert!(rx.try_recv().is_err());
    assert!(link.discovery_action(
        98,
        6,
        &["", "1", "1", "1", "2", "01010101010101010101010101010101"].map(str::to_owned),
        0
    ));
    let crate::combat_input::PlayCommand::ServerMechanic(command) = rx.try_recv()? else {
        return Err("wrong command".into());
    };
    let wire = decode_quick_loot_request(&command.payload).map_err(|e| format!("{e:?}"))?;
    assert_eq!(wire.recipient, Some(QuickLootRecipient::GoldPouch));
    assert_eq!(wire.recipient_id, Some([1; 16]));
    assert!(wire.fallback_to_main);
    assert!(link.discovery_panel().loot.confirmed.is_empty());
    outbox.discovery_result(
        98,
        &oteryn_session::GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: oteryn_session::CommandStatus::Rejected,
            payload: vec![],
        },
    );
    assert!(link.discovery_panel().loot.pending.is_none());
    assert!(link.discovery_panel().loot.confirmed.is_empty());
    Ok(())
}
fn check_managed_destination_category(
    category: oteryn_session::quick_loot::QuickLootCategory,
) -> Result<(), Box<dyn std::error::Error>> {
    use oteryn_session::quick_loot::*;
    let (link, mut rx, outbox) = crate::play::play_channel();
    let fields = [
        String::new(),
        String::new(),
        (category as u8).to_string(),
        "0".into(),
        "3".into(),
    ];
    outbox.discovery_initialize(&Selected(false));
    assert!(!link.discovery_action(98, 6, &fields, 0));
    assert!(rx.try_recv().is_err());

    outbox.discovery_initialize(&Selected(true));
    assert!(link.discovery_action(98, 6, &fields, 0), "{category:?}");
    let crate::combat_input::PlayCommand::ServerMechanic(command) = rx.try_recv()? else {
        return Err("wrong command".into());
    };
    assert_eq!(command.capability, CAPABILITY_QUICK_LOOT_DESTINATIONS_V1);
    assert_eq!(command.command_type, COMMAND_TYPE_QUICK_LOOT_DESTINATIONS);
    let wire = decode_quick_loot_request(&command.payload).map_err(|error| format!("{error:?}"))?;
    assert_eq!(wire.action, QuickLootAction::AssignLoot);
    assert_eq!(wire.category, Some(category));
    assert_eq!(wire.recipient, Some(QuickLootRecipient::MainContainer));
    Ok(())
}

#[test]
fn managed_destination_category_armor() -> Result<(), Box<dyn std::error::Error>> {
    check_managed_destination_category(oteryn_session::quick_loot::QuickLootCategory::Armor)
}

#[test]
fn managed_destination_category_highest() -> Result<(), Box<dyn std::error::Error>> {
    let category = oteryn_session::quick_loot::QuickLootCategory::ALL
        .last()
        .copied()
        .ok_or("empty protocol category range")?;
    check_managed_destination_category(category)
}

#[test]
fn cp02_shortcuts_are_exclusive_and_session_end_clears_all_panels()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_input_actions::{ButtonState, KeyCode, Modifier, Modifiers, NormalizedInputEvent};
    type Open = fn(&[NormalizedInputEvent]) -> bool;
    let opens: [(u16, Open); 4] = [
        (20, oteryn_client_ui::quick_loot::open_key),
        (12, oteryn_client_ui::inspection::open_key),
        (23, oteryn_client_ui::team_finder::open_key),
        (11, oteryn_client_ui::purchase_history::open_key),
    ];
    for (index, (code, _)) in opens.iter().enumerate() {
        let event = NormalizedInputEvent::Key {
            code: KeyCode::new(*code)?,
            state: ButtonState::Pressed,
            modifiers: Modifiers::one(Modifier::Control).with(Modifier::Alt),
            repeat: false,
        };
        for (other, (_, open)) in opens.iter().enumerate() {
            assert_eq!(open(std::slice::from_ref(&event)), index == other);
        }
    }
    let (link, rx, outbox) = crate::play::play_channel();
    outbox.discovery_initialize(&Selected(false));
    assert!(link.quick_loot_action(oteryn_client_ui::quick_loot::Action::LootAll));
    outbox.end(oteryn_platform_client::native_login::PublicClass::SessionUnavailable);
    let state = link.discovery_panel();
    assert!(
        !state.loot.selected
            && !state.inspection.selected
            && !state.leader.selected
            && !state.teams.selected
            && !state.history.selected
    );
    assert!(state.loot.pending.is_none());
    outbox.discovery_initialize(&Selected(false));
    drop(rx);
    assert!(!link.quick_loot_action(oteryn_client_ui::quick_loot::Action::LootAll));
    assert!(link.discovery_panel().loot.pending.is_none());
    assert_eq!(link.discovery_panel().loot.feedback, "Session ended");
    Ok(())
}

#[test]
fn managed_container_reset_uses_the_selected_category_and_existing_wire()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_ui::quick_loot::{Action, QuickLootCategory, QuickLootRecipient};
    let (link, mut commands, _) = crate::play::play_channel();
    {
        let mut mailbox = crate::play::mailbox::lock(&link.mailbox);
        mailbox.discovery.loot.selected = true;
        mailbox
            .discovery
            .loot
            .destinations
            .push(Action::Destination {
                category: Some(QuickLootCategory::Gold),
                recipient: QuickLootRecipient::Container,
                id: Some([1; 16]),
                fallback: false,
            });
    }
    assert!(!link.quick_loot_control(8, &[], 0));
    assert!(link.quick_loot_control(7, &[], 0));
    assert!(link.quick_loot_control(8, &[], 0));
    let crate::combat_input::PlayCommand::ServerMechanic(command) = commands.try_recv()? else {
        return Err("wrong command path".into());
    };
    let request = oteryn_client_ui::quick_loot::decode_quick_loot_request(&command.payload)
        .map_err(|e| format!("{e:?}"))?;
    assert_eq!(request.category, Some(QuickLootCategory::Gold));
    assert_eq!(request.recipient, Some(QuickLootRecipient::MainContainer));
    assert_eq!(request.recipient_id, None);
    assert!(request.fallback_to_main);
    assert!(!link.quick_loot_control(8, &[], 0));
    Ok(())
}

#[test]
fn t056_loot_notice_filter_preserves_received_result() {
    let (link, _, _) = crate::play::play_channel();
    {
        let mut mailbox = crate::play::mailbox::lock(&link.mailbox);
        mailbox.discovery.loot.selected = true;
        mailbox.discovery.loot.result = Some(oteryn_client_ui::quick_loot::QuickLootResult {
            items: vec![],
            committed_corpse_count: None,
        });
        mailbox.local_preferences.game_window.loot_messages = false;
    }
    assert!(
        !oteryn_client_ui::quick_loot::panel_text(&link.discovery_panel().loot).contains("Looted")
    );
    crate::play::mailbox::lock(&link.mailbox)
        .local_preferences
        .game_window
        .loot_messages = true;
    assert!(
        oteryn_client_ui::quick_loot::panel_text(&link.discovery_panel().loot)
            .contains("Looted 0 of 0")
    );
}

#[test]
fn a_finished_loot_run_posts_one_loot_notice_when_loot_messages_are_on()
-> Result<(), Box<dyn std::error::Error>> {
    use oteryn_client_ui::chat::{ChannelTab, NoticeScope};
    use oteryn_client_ui::quick_loot::{
        Action, QuickLootItemResult, QuickLootResult, encode_quick_loot_result,
    };
    let (link, _commands, outbox) = crate::play::play_channel();
    outbox.discovery_initialize(&Selected(false));
    let result = || -> Result<oteryn_session::GatedCommandResult, Box<dyn std::error::Error>> {
        Ok(oteryn_session::GatedCommandResult {
            command_id: 1,
            server_sequence: 1,
            status: oteryn_session::CommandStatus::Accepted,
            payload: encode_quick_loot_result(&QuickLootResult {
                committed_corpse_count: None,
                items: vec![
                    QuickLootItemResult {
                        item: [1; 16],
                        accepted: true,
                    },
                    QuickLootItemResult {
                        item: [2; 16],
                        accepted: false,
                    },
                ],
            })
            .map_err(|e| format!("{e:?}"))?,
        })
    };
    let notices = |link: &crate::play::PlayLink| {
        let mailbox = crate::play::mailbox::lock(&link.mailbox);
        let console = &mailbox.chat.console;
        console
            .notices
            .scoped_text(console.filters, console.display, NoticeScope::LootOnly)
    };
    assert!(link.quick_loot_action(Action::LootAll));
    outbox.discovery_result(98, &result()?);
    assert!(notices(&link).contains("[Loot] Looted 1 of 2 items"));
    // The Loot tab shows it; a filter edit (which is not a loot run) posts nothing more.
    {
        let mut mailbox = crate::play::mailbox::lock(&link.mailbox);
        mailbox.chat.console.open_channel(ChannelTab::Loot);
    }
    assert!(oteryn_client_ui::chat::panel_text(&link.chat_panel()).contains("Looted 1 of 2 items"));
    assert!(link.quick_loot_action(Action::Clear(
        oteryn_client_ui::quick_loot::QuickLootFilterMode::Skip
    )));
    outbox.discovery_result(98, &result()?);
    assert_eq!(notices(&link).matches("[Loot]").count(), 1);
    // With loot messages off, a loot run leaves no notice.
    crate::play::mailbox::lock(&link.mailbox)
        .local_preferences
        .game_window
        .loot_messages = false;
    assert!(link.quick_loot_action(Action::LootAll));
    outbox.discovery_result(98, &result()?);
    assert_eq!(notices(&link).matches("[Loot]").count(), 1);
    Ok(())
}

#[cfg(bevy_shell)]
impl crate::play::Outbox {
    pub(crate) fn bevy_team_finder_supported(&self) {
        crate::play::mailbox::lock(&self.0).discovery.teams.selected = true;
    }
}

fn i07_last_loot_notice(text: &str) -> Option<&str> {
    text.lines().last()?.strip_prefix("[Loot] ")
}

#[test]
fn i07_replay_rejects_a_contradictory_loot_notice() {
    let expected = "Looted 2 of 3 items from 1 corpse";
    assert_eq!(
        i07_last_loot_notice("[Loot] Looted 2 of 3 items from 1 corpse"),
        Some(expected)
    );
    assert_ne!(
        i07_last_loot_notice("[Loot] No items moved. Looted 2 of 3 items from 1 corpse"),
        Some(expected)
    );
}

#[cfg(bevy_shell)]
mod corpse_wire {
    include!("corpse_wire.rs");
}

#[test]
#[ignore = "requires this run's I07 node-boot capture"]
fn e2e_i07_real_replies_replay_through_play_outbox() -> Result<(), Box<dyn std::error::Error>> {
    use crate::bevy_shell::quick_loot_replay as ui;
    use oteryn_client_ui::chat::NoticeScope;
    use oteryn_client_ui::quick_loot::*;
    use oteryn_session::CommandStatus;

    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct EntitySnapshot {
        domain_id: u32,
        snapshot_type: u32,
        revision: u64,
        server_sequence: u64,
        payload: Vec<u8>,
    }

    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct EntityDelta {
        server_sequence: u64,
        base_revision: u64,
        new_revision: u64,
        delta_type: u32,
        payload: Vec<u8>,
    }

    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct EntityWire {
        game_session_id: String,
        through: u64,
        revision: u64,
        selected: Vec<u32>,
        snapshot: EntitySnapshot,
        deltas: Vec<EntityDelta>,
    }

    impl EntityWire {
        fn decode(self) -> Result<oteryn_session::WorldEntities, oteryn_session::SessionError> {
            let deltas: Vec<_> = self
                .deltas
                .into_iter()
                .map(|delta| oteryn_session::RawReplayDelta {
                    server_sequence: delta.server_sequence,
                    base_revision: delta.base_revision,
                    new_revision: delta.new_revision,
                    delta_type: delta.delta_type,
                    payload: delta.payload.into(),
                })
                .collect();
            oteryn_session::WorldEntities::replay_wire(
                &oteryn_session::GatedSnapshot {
                    domain_id: self.snapshot.domain_id,
                    snapshot_type: self.snapshot.snapshot_type,
                    revision: self.snapshot.revision,
                    payload: self.snapshot.payload,
                },
                self.snapshot.server_sequence,
                &self.selected,
                &deltas,
                self.through,
                self.revision,
            )
        }
    }

    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct ContainerDelta {
        server_sequence: u64,
        base_revision: u64,
        new_revision: u64,
        payload: Vec<u8>,
    }

    impl ContainerDelta {
        fn decode(
            self,
        ) -> Result<
            oteryn_session::AppliedDelta<oteryn_session::OpenContainer>,
            Box<dyn std::error::Error>,
        > {
            Ok(oteryn_session::AppliedDelta {
                server_sequence: self.server_sequence,
                base_revision: self.base_revision,
                new_revision: self.new_revision,
                value: oteryn_protocol_oteryn::item_view::decode_open_container_with_appearances(
                    &self.payload,
                    true,
                )
                .map_err(|error| format!("I07 captured corpse view: {error:?}"))?,
            })
        }
    }

    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Expected {
        final_session: String,
        armor_inventory: (u64, Vec<(u32, i64)>),
        food_inventory: (u64, Vec<(u32, i64)>),
        relog_inventory: Vec<(u32, i64)>,
        maximum_capacity: u32,
        loot_capacity: std::collections::BTreeMap<usize, (u64, u32)>,
        skip: u32,
        gold: u32,
        listed: [u8; 16],
        backpack: [u8; 16],
        accept: u32,
        pouch: [u8; 16],
        east_top: [u8; 16],
        foreign_view: ContainerDelta,
        fulfilment: [u8; 16],
        selected_handle: u64,
        corpse: [u8; 16],
        corpse_generation: u64,
        corpse_wire: EntityWire,
        primary_use_sequence: u64,
        nearby_extra_coins: Vec<[u8; 16]>,
        cap_coins: Vec<[u8; 16]>,
        nearby_followup_items: Vec<([u8; 16], bool)>,
        opened: ContainerDelta,
        after_click: ContainerDelta,
        coin: [u8; 16],
        diagonal_coin: [u8; 16],
        top_food: [u8; 16],
        bottom_food: [u8; 16],
        armor: [u8; 16],
        filtered: [u8; 16],
        spare: [u8; 16],
        other: [u8; 16],
    }

    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Reply {
        command_id: u64,
        game_session_id: String,
        payload: Vec<u8>,
        server_sequence: u64,
        status: u32,
    }

    let directory = std::path::PathBuf::from(
        std::env::var_os("E2E_ALL_CAPTURE_DIR").ok_or("I07 replay requires a fresh capture")?,
    );
    let mut expected: Expected =
        serde_json::from_slice(&std::fs::read(directory.join("i07-expected.txt"))?)?;
    let route = |category, recipient, id, fallback| Action::Destination {
        category,
        recipient,
        id,
        fallback,
    };
    let east_outcomes = |moved| {
        [
            (expected.listed, false),
            (expected.top_food, moved),
            (expected.other, moved),
            (expected.bottom_food, moved),
        ]
    };
    let east_refused = east_outcomes(false);
    let east_moved = east_outcomes(true);
    let gold = route(
        Some(QuickLootCategory::Gold),
        QuickLootRecipient::GoldPouch,
        Some(expected.fulfilment),
        false,
    );
    let full = directory.file_name().is_some_and(|name| name == "i07-full");
    let armor_route = |id, fallback| {
        route(
            Some(QuickLootCategory::Armor),
            QuickLootRecipient::GoldPouch,
            Some(id),
            fallback,
        )
    };
    let armor = |fallback| armor_route(expected.fulfilment, fallback);
    let main = route(None, QuickLootRecipient::MainContainer, None, false);
    let selected = oteryn_session::ItemHandle::new(expected.selected_handle)
        .ok_or("I07 selected handle must be nonzero")?;
    let click = Action::CorpseItem {
        corpse: expected.corpse,
        item: selected,
    };
    let read_reply = |key| -> Result<Reply, Box<dyn std::error::Error>> {
        Ok(serde_json::from_slice(&std::fs::read(
            directory.join(format!("i07-{key}.json")),
        )?)?)
    };
    let moved = read_reply(13)?;
    let stale = read_reply(20)?;
    let first = read_reply(1)?;
    let relog = read_reply(12)?;
    assert_ne!(first.game_session_id, relog.game_session_id);
    assert_eq!(moved.game_session_id, relog.game_session_id);
    assert_eq!(stale.game_session_id, relog.game_session_id);
    assert!(moved.command_id > relog.command_id && stale.command_id > moved.command_id);
    assert_eq!(moved.status, CommandStatus::Accepted as u32);
    assert_eq!(stale.status, CommandStatus::Rejected as u32);
    let opened = expected.opened.decode()?;
    let after_click = expected.after_click.decode()?;
    assert!(expected.primary_use_sequence > relog.server_sequence);
    assert!(opened.server_sequence > expected.primary_use_sequence);
    assert!(opened.server_sequence < moved.server_sequence);
    assert!(moved.server_sequence < after_click.server_sequence);
    assert!(after_click.server_sequence < stale.server_sequence);
    assert_eq!(after_click.base_revision, opened.new_revision);
    let container = opened
        .value
        .container_handle
        .ok_or("I07 open corpse handle missing")?;
    assert_eq!(after_click.value.container_handle, Some(container));
    let [taken, sibling] = opened.value.entries.as_slice() else {
        return Err("I07 captured corpse requires exactly two entries".into());
    };
    assert_eq!(taken.handle, selected);
    assert_eq!(after_click.value.entries, vec![*sibling]);
    let mut initial = vec![selected, sibling.handle];
    initial.sort_unstable();
    let sibling = sibling.handle;
    let (menu_link, mut menu_commands, menu_outbox) = crate::play::play_channel();
    assert_eq!(expected.corpse_wire.game_session_id, relog.game_session_id);
    assert!(expected.corpse_wire.through >= opened.server_sequence);
    assert!(expected.corpse_wire.through < moved.server_sequence);
    let entities = expected.corpse_wire.decode()?;
    let corpse = entities
        .get(&oteryn_session::EntityRef {
            identity: expected.corpse,
            generation: expected.corpse_generation,
        })
        .ok_or("I07 raw entity replay omitted primary corpse")?;
    assert_eq!(corpse.kind, oteryn_session::EntityKind::Corpse);
    use oteryn_session::EntityDetail;
    assert!(matches!(
        corpse.detail,
        EntityDetail::Object { item_handle: Some(handle), .. }
            | EntityDetail::ObjectWithAppearance { item_handle: Some(handle), .. }
            if handle == container
    ));
    let mut corpse_wire = corpse_wire::CapturedSession::open(&directory, "relog")?;
    corpse_wire.require_session(&relog.game_session_id)?;
    corpse_wire.initialize(&menu_outbox);
    corpse_wire.advance_to(opened.server_sequence, &menu_outbox)?;
    use crate::bevy_shell::corpse_menu_replay as menu;
    let mut menu_app = menu::corpse_menu_app(menu_link)?;
    assert_eq!(menu::rendered_corpse_items(&mut menu_app), initial);
    menu::click_corpse_loot(&mut menu_app, selected)?;
    let crate::combat_input::PlayCommand::ServerMechanic(command) = menu_commands.try_recv()?
    else {
        return Err("I07 corpse menu dispatched a different command".into());
    };
    assert_eq!((command.capability, command.command_type), (98, 114));
    assert_eq!(
        command.payload,
        std::fs::read(directory.join("i07-13-request.bin"))?
    );
    let delivered = corpse_wire.click(&command, &menu_outbox, moved.server_sequence)?;
    assert_eq!(delivered.command_id, moved.command_id);
    assert_eq!(delivered.status, CommandStatus::Accepted);
    assert_eq!(delivered.payload, moved.payload);
    assert_eq!(
        menu::corpse_menu_link(&menu_app)?
            .corpse_loot_view()
            .feedback,
        Some("Item moved")
    );
    let selected_capacity = expected.loot_capacity.remove(&13)
        .ok_or("I07 selected click has no capacity publication")?;
    assert!(selected_capacity.0 > moved.server_sequence);
    let menu_link = menu::corpse_menu_link(&menu_app)?;
    if selected_capacity.0 < after_click.server_sequence {
        require_replayed_capacity(&mut corpse_wire, &menu_outbox, menu_link, selected_capacity, expected.maximum_capacity)?;
    }
    corpse_wire.advance_to(after_click.server_sequence, &menu_outbox)?;
    if selected_capacity.0 >= after_click.server_sequence {
        require_replayed_capacity(&mut corpse_wire, &menu_outbox, menu_link, selected_capacity, expected.maximum_capacity)?;
    }

    menu_app.update();
    assert!(!menu::corpse_menu_link(&menu_app)?.quick_loot_corpse_item(
        container,
        expected.corpse,
        selected
    ));

    assert_eq!(menu::rendered_corpse_items(&mut menu_app), vec![sibling]);

    assert!(menu_commands.try_recv().is_err());
    corpse_wire.advance_to(stale.server_sequence, &menu_outbox)?;
    let foreign_view = expected.foreign_view.decode()?;
    let [foreign_item] = foreign_view.value.entries.as_slice() else {
        return Err("I07 foreign corpse capture must expose its live item".into());
    };
    let foreign = read_reply(25)?;
    let last_assignment = read_reply(24)?;
    assert_eq!(foreign.game_session_id, relog.game_session_id);
    assert!(foreign.command_id > last_assignment.command_id);
    assert!(last_assignment.server_sequence < foreign_view.server_sequence);
    assert!(foreign_view.server_sequence < foreign.server_sequence);
    assert_eq!(foreign.status, CommandStatus::Rejected as u32);
    assert_ne!(foreign_view.value.container_handle, Some(container));
    assert!(
        stale.server_sequence < foreign_view.server_sequence
            && stale.command_id < foreign.command_id
    );
    let foreign_handle = foreign_item.handle;
    assert_eq!(foreign_item.item_definition_ref.get(), expected.skip);
    corpse_wire.advance_to(foreign_view.server_sequence, &menu_outbox)?;
    menu_app.update();
    assert_eq!(
        menu::rendered_corpse_items(&mut menu_app),
        vec![foreign_handle]
    );
    assert_ne!(foreign_handle, selected);
    assert_ne!(foreign_handle, sibling);
    // The foreign response was produced by the live server's invalid-handle probe.
    // The shipped menu never submits that cross-corpse action.
    assert!(!menu::corpse_menu_link(&menu_app)?.quick_loot_corpse_item(
        container,
        expected.corpse,
        foreign_handle,
    ));
    corpse_wire.advance_to(foreign.server_sequence, &menu_outbox)?;
    assert_eq!(menu::corpse_menu_link(&menu_app)?.corpse_loot_view().feedback, None);
    assert!(menu_commands.try_recv().is_err());
    let skip = QuickLootFilterMode::Skip;
    let accept = QuickLootFilterMode::Accept;
    let gold_main = route(
        Some(QuickLootCategory::Gold),
        QuickLootRecipient::MainContainer,
        None,
        false,
    );
    type ReplayStep<'a> = (Action, &'a [([u8; 16], bool)], Option<&'a str>);
    let unassigned_pouch = route(
        None,
        QuickLootRecipient::GoldPouch,
        Some(expected.fulfilment),
        false,
    );
    assert_eq!(expected.nearby_extra_coins.len(), 6);
    assert_eq!(expected.cap_coins.len(), 67);
    let nearby_items: Vec<_> = expected
        .nearby_extra_coins
        .iter()
        .copied()
        .map(|item| (item, true))
        .chain([
            (expected.coin, true),
            (expected.diagonal_coin, true),
            (expected.armor, false),
            (expected.filtered, false),
            (expected.spare, false),
            (expected.listed, false),
            (expected.other, false),
            (expected.top_food, false),
            (expected.bottom_food, false),
        ])
        .collect();
    let cap_items: Vec<_> = expected
        .cap_coins
        .iter()
        .take(65)
        .copied()
        .map(|item| (item, true))
        .collect();
    let steps: [ReplayStep<'_>; 20] = [
        (
            Action::Add {
                mode: skip,
                definition: expected.skip,
            },
            &[],
            None,
        ),
        (
            Action::Add {
                mode: accept,
                definition: expected.gold,
            },
            &[],
            None,
        ),
        (unassigned_pouch.clone(), &[], None),
        (gold, &[], None),
        (main.clone(), &[], None),
        (
            Action::LootAll,
            &nearby_items,
            Some("Looted 8 of 15 items from 8 corpses"),
        ),
        (gold_main.clone(), &[], None),
        (armor(false), &[], None),
        (
            Action::Add {
                mode: accept,
                definition: expected.accept,
            },
            &[],
            None,
        ),
        (
            Action::LootAll,
            &[
                (expected.armor, false),
                (expected.filtered, false),
                (expected.spare, false),
            ],
            Some("Looted 0 of 3 items from 0 corpses"),
        ),
        (armor(true), &[], None),
        (
            Action::LootAll,
            &[
                (expected.armor, true),
                (expected.filtered, false),
                (expected.spare, false),
            ],
            Some("Looted 1 of 3 items from 1 corpse"),
        ),
        (click.clone(), &[], None),
        (Action::Select(skip), &[], None),
        (
            if full {
                route(
                    Some(QuickLootCategory::Food),
                    QuickLootRecipient::GoldPouch,
                    Some(expected.fulfilment),
                    false,
                )
            } else {
                unassigned_pouch
            },
            &[],
            None,
        ),
        (
            Action::LootAll,
            &east_refused,
            Some("Looted 0 of 4 items from 0 corpses"),
        ),
        (
            if full {
                route(
                    Some(QuickLootCategory::Food),
                    QuickLootRecipient::MainContainer,
                    None,
                    false,
                )
            } else {
                main.clone()
            },
            &[],
            None,
        ),
        (
            Action::LootAll,
            &east_moved,
            Some("Looted 3 of 4 items from 2 corpses"),
        ),
        (
            route(
                None,
                QuickLootRecipient::GoldPouch,
                Some(expected.backpack),
                true,
            ),
            &[],
            None,
        ),
        (click, &[], None),
    ];
    let new_view = || {
        let (mut app, commands, outbox) = ui::fixture(false)?;
        app.add_plugins(bevy::ui_widgets::ButtonPlugin);
        crate::play::mailbox::lock(&ui::link(&app)?.mailbox)
            .local_preferences.game_window.loot_messages = true;
        Ok::<_, Box<dyn std::error::Error>>((app, commands, outbox))
    };
    let (mut app, mut commands, mut outbox) = new_view()?;
    let mut loot_wire = corpse_wire::CapturedSession::open(&directory, "loot")?;
    let mut relog_wire = corpse_wire::CapturedSession::open(&directory, "relog")?;
    loot_wire.require_session(&first.game_session_id)?;
    relog_wire.require_session(&relog.game_session_id)?;
    loot_wire.initialize(&outbox);
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct PickerInventory {
        game_session_id: String,
        payload: Vec<u8>,
    }
    let picker: PickerInventory =
        serde_json::from_slice(&std::fs::read(directory.join("i07-picker-inventory.json"))?)?;
    assert_eq!(
        picker.game_session_id, first.game_session_id,
        "I07 filter picker inventory session"
    );
    let picker_inventory = oteryn_session::item_view::decode_character_inventory_with_appearances(
        &picker.payload,
        true,
        true,
    )
    .map_err(|error| format!("I07 captured picker inventory: {error:?}"))?;
    assert_eq!(loot_wire.inventory(), Some(&picker_inventory));
    ui::install_filter_picker(&mut app);
    ui::open(&mut app)?;
    let replay_inbox =
        |app: &mut bevy::app::App,
         commands: &mut tokio::sync::mpsc::UnboundedReceiver<crate::combat_input::PlayCommand>,
         label,
         session: &str,
         tape: &mut corpse_wire::CapturedSession,
         outbox: &crate::play::Outbox|
         -> Result<(u64, u64), Box<dyn std::error::Error>> {
            use oteryn_client_runtime::cui3::store as store_wire;
            assert_eq!(
                ui::link(app)?.quick_loot_inbox().0,
                None,
                "I07 stale Inbox after admission"
            );
            app.update();
            ui::click_inbox_refresh(app)
                .map_err(|error| format!("I07 {label} refresh control: {error}"))?;
            let crate::combat_input::PlayCommand::ServerMechanic(inbox_command) = commands
                .try_recv()
                .map_err(|error| format!("I07 {label} refresh did not dispatch: {error}"))?
            else {
                return Err("I07 client queued the wrong Store Inbox command".into());
            };
            assert_eq!(inbox_command.capability, store_wire::CAPABILITY_STORE_V1);
            assert_eq!(
                inbox_command.command_type,
                store_wire::COMMAND_TYPE_STORE_INBOX_CLAIM
            );
            assert_eq!(
                inbox_command.payload,
                std::fs::read(directory.join(format!("i07-{label}-request.bin")))?
            );
            let inbox: Reply = serde_json::from_slice(&std::fs::read(
                directory.join(format!("i07-{label}.json")),
            )?)?;
            assert_eq!(inbox.game_session_id, session);
            assert_eq!(inbox.status, CommandStatus::Accepted as u32);
            tape.setup_before(inbox.command_id, &outbox)?;
            let response = tape.click(&inbox_command, &outbox, inbox.server_sequence)?;
            assert_eq!(response.command_id, inbox.command_id);
            assert_eq!(response.status, CommandStatus::Accepted);
            assert_eq!(response.payload, inbox.payload);
            assert_eq!(
                ui::link(app)?.quick_loot_inbox().0,
                Some(expected.fulfilment)
            );
            Ok((inbox.command_id, inbox.server_sequence))
        };
    let first_inbox = replay_inbox(
        &mut app, &mut commands, "inbox", &first.game_session_id, &mut loot_wire, &outbox,
    )?;
    let mut sessions = [String::new(), String::new()];
    let mut previous = first_inbox;
    let mut probes: Vec<_> = (1..=20).zip(steps).collect();
    if full {
        probes.splice(
            14..14,
            [
                (
                    21,
                    (
                        route(
                            None,
                            QuickLootRecipient::GoldPouch,
                            Some(expected.fulfilment),
                            false,
                        ),
                        &[][..],
                        None,
                    ),
                ),
                (
                    22,
                    (
                        Action::LootAll,
                        &east_refused[..],
                        Some("Looted 0 of 4 items from 0 corpses"),
                    ),
                ),
                (23, (main.clone(), &[][..], None)),
            ],
        );
    }
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct LootTile {
        game_session_id: String,
        command_id: u64,
        server_sequence: u64,
        x: i32,
        wire: EntityWire,
    }
    let gold_pouch = route(
        Some(QuickLootCategory::Gold),
        QuickLootRecipient::GoldPouch,
        Some(expected.pouch),
        false,
    );
    probes.push((
        24,
        (
            route(
                Some(QuickLootCategory::Gold),
                QuickLootRecipient::GoldPouch,
                Some(expected.fulfilment),
                false,
            ),
            &[][..],
            None,
        ),
    ));
    probes.push((27, (Action::LootAll, &[], None)));
    probes.push((30, (Action::Select(accept), &[], None)));
    assert_eq!(expected.nearby_followup_items.len(), 82);
    assert_eq!(
        expected
            .nearby_followup_items
            .iter()
            .filter(|(_, accepted)| *accepted)
            .count(),
        28
    );
    probes.push((
        29,
        (
            Action::LootAll,
            &expected.nearby_followup_items,
            Some("Looted 28 of 82 items from 28 corpses"),
        ),
    ));
    probes.push((31, (Action::Select(skip), &[], None)));
    {
        probes.push((
            26,
            (
                Action::LootAll,
                &cap_items,
                Some("Looted 65 of 65 items from 30 corpses"),
            ),
        ));
    }
    let remainder: Vec<_> = expected.cap_coins[65..]
        .iter()
        .copied()
        .map(|item| (item, true))
        .chain([(expected.listed, false)])
        .collect();
    probes.push((
        28,
        (
            Action::LootAll,
            &remainder,
            Some("Looted 2 of 3 items from 1 corpse"),
        ),
    ));
    let mut seeded_view = [false; 2];
    for (key, (action, expected_items, notice)) in probes {
        let session_index = usize::from(key >= 12);
        let reply: Reply =
            serde_json::from_slice(&std::fs::read(directory.join(format!("i07-{key}.json")))?)?;
        if key == 12 {
            let restore: Reply = serde_json::from_slice(
                &std::fs::read(directory.join("i07-relog-restore.json")).map_err(|error| {
                    format!("I07 probe 12 requires the live relog restore capture: {error}")
                })?,
            )?;
            assert_eq!(restore.game_session_id, reply.game_session_id);
            assert_ne!(restore.game_session_id, sessions[0]);
            assert_eq!(restore.status, CommandStatus::Accepted as u32);
            (app, commands, outbox) = new_view()?;
            relog_wire.initialize(&outbox);
            let empty_panel = ui::link(&app)?.quick_loot_panel();
            assert!(
                empty_panel.destinations.is_empty()
                    && empty_panel.filter_mode.is_none()
                    && empty_panel.accepted.is_empty()
                    && empty_panel.skipped.is_empty(),
                "I07 fresh admission retained prior loot settings"
            );
            let native_relog = corpse_wire::CapturedSession::open(&directory, "relog")?;
            native_relog.require_session(&restore.game_session_id)?;
            let (native_panel, _) =
                native_relog.restore_on_admission(restore.command_id, restore.server_sequence)?;
            relog_wire.restore(restore.command_id, restore.server_sequence, &outbox)?;
            assert_eq!(ui::link(&app)?.quick_loot_panel().destinations, native_panel.destinations);
            assert_eq!(ui::link(&app)?.quick_loot_panel().filter_mode, native_panel.filter_mode);
            ui::open(&mut app)?;
            let inbox = replay_inbox(
                &mut app,
                &mut commands,
                "relog-inbox",
                &reply.game_session_id,
                &mut relog_wire,
                &outbox,
            )?;
            assert!(restore.command_id < inbox.0 && restore.server_sequence < inbox.1);
            previous = inbox;
            let panel = native_panel;
            assert_eq!(panel.filter_mode, Some(accept));
            assert_eq!(panel.skipped, [expected.skip].into_iter().collect());
            assert_eq!(
                panel.accepted,
                [expected.gold, expected.accept].into_iter().collect()
            );
            assert_eq!(
                panel.destinations,
                [
                    route(None, QuickLootRecipient::MainContainer, None, true),
                    route(
                        Some(QuickLootCategory::Gold),
                        QuickLootRecipient::MainContainer,
                        None,
                        true
                    ),
                    armor_route(expected.pouch, true),
                ]
            );
        }
        let status = if matches!(key, 19 | 20 | 27) {
            CommandStatus::Rejected
        } else {
            CommandStatus::Accepted
        };
        assert_eq!(reply.status, status as u32, "I07 probe {key}");
        assert!(
            reply.command_id > previous.0 && reply.server_sequence > previous.1,
            "I07 probe {key}"
        );
        previous = (reply.command_id, reply.server_sequence);
        if key == 1 || key == 12 {
            sessions[session_index].clone_from(&reply.game_session_id);
        }
        assert_eq!(
            reply.game_session_id, sessions[session_index],
            "I07 probe {key}"
        );
        let tape = if session_index == 0 { &mut loot_wire } else { &mut relog_wire };
        tape.setup_before(reply.command_id, &outbox)?;
        if matches!(key, 13 | 20) {
            tape.advance_to(reply.server_sequence, &outbox)?;
            continue;
        }
        if key == 19 {
            ui::require_pouch_not_offered(&mut app, expected.backpack)?;
            assert!(commands.try_recv().is_err());
            tape.advance_to(reply.server_sequence, &outbox)?;
            continue;
        }
        let dispatched = if matches!(key, 6 | 29) {
            ui::nearby_hotkey(&mut app)?;
            true
        } else if action == Action::LootAll {
            let tile: LootTile = serde_json::from_slice(
                &std::fs::read(directory.join(format!("i07-{key}-tile.json"))).map_err(
                    |error| format!("I07 probe {key} requires the live clicked tile: {error}"),
                )?,
            )?;
            assert_eq!(tile.game_session_id, reply.game_session_id);
            assert_eq!(tile.wire.game_session_id, reply.game_session_id);
            assert_eq!(
                (tile.command_id, tile.server_sequence),
                (reply.command_id, reply.server_sequence)
            );
            assert!(tile.wire.through < reply.server_sequence);
            tape.advance_to(tile.wire.through, &outbox)?;
            let entities = tape.entities().ok_or("I07 transport omitted live map entities")?;
            let actor = entities
                .iter()
                .find(|entity| &entity.entity.identity == entities.own_identity())
                .ok_or("I07 raw entity replay omitted own actor")?
                .position;
            let corpses: Vec<_> = entities
                .others()
                .filter(|entity| {
                    entity.kind == oteryn_session::EntityKind::Corpse
                        && entity.position.floor == actor.floor
                        && entity.position.y.abs_diff(actor.y) <= 1
                        && (entity.position.x.abs_diff(actor.x) <= 1
                            || (key == 27
                                && entity.position.x == tile.x
                                && entity.position.y == actor.y))
                })
                .collect();
            let east = actor.x.checked_add(1).ok_or("I07 corpse tile overflow")?;
            let south = actor.y.checked_add(1).ok_or("I07 corpse tile overflow")?;
            assert_eq!(
                tile.x,
                if key == 27 {
                    east + 1
                } else if key >= 15 {
                    east
                } else {
                    actor.x
                }
            );
            let stack_count = if matches!(key, 26 | 28) { 33 } else { 2 };
            let mut expected_tiles = vec![
                ((actor.x, actor.y), 1),
                ((east, actor.y), stack_count),
                ((east, south), 1),
            ];
            {
                for (dx, dy) in [(-1, -1), (0, -1), (1, -1), (-1, 0), (-1, 1), (0, 1)] {
                    let count = 1 + 2 * usize::from(matches!(key, 26 | 28) && (dx, dy) == (-1, 0));
                    expected_tiles.push(((actor.x + dx, actor.y + dy), count));
                }
            }
            if key == 27 {
                expected_tiles.push(((east + 1, actor.y), 1));
            }
            assert_eq!(
                corpses.len(),
                expected_tiles.iter().map(|(_, count)| count).sum::<usize>()
            );
            for (position, count) in expected_tiles {
                assert_eq!(
                    corpses
                        .iter()
                        .filter(|entity| (entity.position.x, entity.position.y) == position)
                        .count(),
                    count,
                    "I07 probe {key} live corpse tile {position:?}"
                );
            }
            if key >= 15 && !matches!(key, 26 | 27 | 28) {
                let top = corpses
                    .iter()
                    .rfind(|entity| entity.position.x == tile.x && entity.position.y == actor.y)
                    .ok_or("I07 missing east top corpse")?;
                assert_eq!(
                    top.entity.identity, expected.east_top,
                    "I07 probe {key} visible top corpse"
                );
            }
            let origin = oteryn_renderer::TileCoord::new(actor.x, actor.y);
            let click = oteryn_renderer::TileCoord::new(tile.x, actor.y);
            let native_floor = crate::play::mailbox::lock(&ui::link(&app)?.mailbox)
                .wire_frame()
                .floor_to_native(actor.floor);
            let seed_view = !std::mem::replace(&mut seeded_view[session_index], true);
            ui::click_corpse_tile(&mut app, origin, click, native_floor, seed_view)?;
            true
        } else if matches!(&action, Action::Select(_) | Action::Destination { .. }) {
            let control = format!("{action:?}");
            ui::click_action(&mut app, action)
                .map_err(|error| format!("I07 probe {key} control {control}: {error}"))?;
            true
        } else {
            match action {
                Action::Add { mode, definition } => {
                    let handle = picker_inventory
                        .entries
                        .iter()
                        .find(|item| item.item_definition_ref.get() == definition)
                        .ok_or("I07 filter definition omitted from captured picker inventory")?
                        .handle;
                    ui::add_filter_item(&mut app, mode == skip, handle)?;
                    true
                }
                _ => return Err("unexpected I07 replay action".into()),
            }
        };
        assert!(dispatched, "I07 probe {key}");
        let dispatched = commands
            .try_recv()
            .map_err(|error| format!("I07 probe {key} did not dispatch: {error}"))?;
        let crate::combat_input::PlayCommand::ServerMechanic(command) = dispatched else {
            return Err(format!("I07 probe {key} queued {dispatched:?}").into());
        };
        let captured = std::fs::read(directory.join(format!("i07-{key}-request.bin")))?;
        let wire = decode_quick_loot_request(&captured)
            .map_err(|error| format!("I07 probe {key} invalid captured request: {error:?}"))?;
        let command_type = wire.action.command_type();
        let capability = if command_type == COMMAND_TYPE_QUICK_LOOT_DESTINATIONS {
            CAPABILITY_QUICK_LOOT_DESTINATIONS_V1
        } else {
            CAPABILITY_QUICK_LOOT_V1
        };
        assert_eq!(
            (command.capability, command.command_type),
            (capability, command_type),
            "I07 probe {key}"
        );
        assert_eq!(command.payload, captured, "I07 probe {key}");
        let link = ui::link(&app)?;
        let notices = |link: &crate::play::PlayLink| {
            let mailbox = crate::play::mailbox::lock(&link.mailbox);
            let console = &mailbox.chat.console;
            console
                .notices
                .scoped_text(console.filters, console.display, NoticeScope::LootOnly)
        };
        let before = notices(link);
        let before_panel = link.discovery_panel().loot;
        let response = tape.click(&command, &outbox, reply.server_sequence)?;
        assert_eq!(response.command_id, reply.command_id);
        assert_eq!(response.status, status);
        assert_eq!(response.payload, reply.payload);
        app.update();
        require_empty_loot_queue(&mut commands, key)?;
        let link = ui::link(&app)?;
        let panel = link.discovery_panel().loot;
        assert_eq!(panel.pending, None);
        if matches!(key, 19 | 20 | 27) {
            use oteryn_session::quick_loot::{QuickLootRefusal, decode_quick_loot_refusal};
            let expected_refusal = if key == 19 {
                QuickLootRefusal::NotSupported
            } else {
                QuickLootRefusal::Stale
            };
            assert_eq!(decode_quick_loot_refusal(&response.payload), Ok(expected_refusal));
            assert_eq!(panel.destinations, before_panel.destinations);
            assert_eq!(
                panel.filter_mode, before_panel.filter_mode,
                "I07 probe {key}"
            );
            assert_eq!(panel.skipped, before_panel.skipped, "I07 probe {key}");
            assert_eq!(panel.accepted, before_panel.accepted, "I07 probe {key}");
            assert_eq!(panel.result, before_panel.result);
            assert_eq!(notices(link), before);
            assert_eq!(panel.feedback, "The server refused the request");
            continue;
        }
        assert_eq!(panel.feedback, "Confirmed by the server");
        let items = &panel
            .result
            .ok_or("I07 client omitted the loot result")?
            .items;
        assert_eq!(items.len(), expected_items.len());
        let mut actual: Vec<_> = items
            .iter()
            .map(|item| (item.item, item.accepted))
            .collect();
        let mut expected_items = expected_items.to_vec();
        if matches!(key, 6 | 29) {
            actual.sort_unstable();
            expected_items.sort_unstable();
        }
        assert_eq!(actual, expected_items, "I07 probe {key}");
        let capacity = expected.loot_capacity.remove(&key);
        assert_eq!(capacity.is_some(), expected_items.iter().any(|(_, accepted)| *accepted));
        if let Some((sequence, _)) = capacity {
            assert!(sequence > reply.server_sequence, "I07 probe {key} capacity");
        }
        let inventory = match key {
            12 => Some(&expected.armor_inventory),
            18 => Some(&expected.food_inventory),
            _ => None,
        };
        if let (Some(publication), Some((inventory_sequence, _))) = (capacity, inventory)
            && publication.0 < *inventory_sequence
        {
            require_replayed_capacity(tape, &outbox, link, publication, expected.maximum_capacity)?;
        }
        if let Some((sequence, entries)) = inventory {
            assert!(*sequence > reply.server_sequence, "I07 probe {key} inventory");
            tape.advance_to(*sequence, &outbox)?;
            require_captured_inventory_order(link.inventory_panel().inventory.as_ref(), entries)?;
        }
        if let Some(publication) = capacity
            && inventory.is_none_or(|(inventory_sequence, _)| publication.0 >= *inventory_sequence)
        {
            require_replayed_capacity(tape, &outbox, link, publication, expected.maximum_capacity)?;
        }
        let after = notices(link);
        assert_eq!(
            after.matches("[Loot]").count(),
            before.matches("[Loot]").count() + usize::from(notice.is_some())
        );
        if let Some(notice) = notice {
            assert_eq!(
                i07_last_loot_notice(&after),
                Some(notice),
                "I07 probe {key} complete loot notice"
            );
        }
        if key == 11 {
            assert_eq!(panel.skipped, [expected.skip].into_iter().collect());
            assert_eq!(
                panel.accepted,
                [expected.accept, expected.gold].into_iter().collect()
            );
            assert_eq!(
                panel.destinations,
                [main.clone(), gold_main.clone(), armor(true)]
            );
        }
    }
    assert_ne!(sessions[0], sessions[1]);
    assert!(expected.loot_capacity.is_empty(), "I07 unconsumed loot capacity publications");
    let restored: Reply =
        serde_json::from_slice(&std::fs::read(directory.join("i07-restore.json"))?)?;
    assert_eq!(restored.game_session_id, expected.final_session);
    assert!(!sessions.contains(&restored.game_session_id));
    assert_ne!(restored.command_id, 0);
    assert_ne!(restored.server_sequence, 0);
    assert_eq!(restored.status, CommandStatus::Accepted as u32);
    app.update();
    require_empty_loot_queue(&mut commands, 28)?;
    let readback = corpse_wire::CapturedSession::open(&directory, "readback")?;
    readback.require_session(&restored.game_session_id)?;
    require_captured_inventory_order(readback.inventory(), &expected.relog_inventory)?;
    let (panel, backpack) = readback.restore_on_admission(restored.command_id, restored.server_sequence)?;
    require_captured_inventory_order(backpack.as_ref(), &expected.relog_inventory)?;
    assert_eq!(panel.filter_mode, Some(skip));
    assert_eq!(panel.skipped, [expected.skip].into_iter().collect());
    assert_eq!(
        panel.accepted,
        [expected.accept, expected.gold].into_iter().collect()
    );
    let mut routes = vec![main.clone(), gold_pouch, armor_route(expected.pouch, false)];
    if full {
        routes.push(route(
            Some(QuickLootCategory::Food),
            QuickLootRecipient::MainContainer,
            None,
            false,
        ));
    }
    assert_eq!(panel.destinations, routes);
    app.update();
    require_empty_loot_queue(&mut commands, 28)?;
    println!(
        "I07_NATIVE_REPLAY session={} relog={} final={}",
        sessions[0], sessions[1], expected.final_session
    );
    Ok(())
}

fn require_replayed_capacity(
    tape: &mut corpse_wire::CapturedSession,
    outbox: &crate::play::Outbox,
    link: &crate::play::PlayLink,
    (sequence, free): (u64, u32),
    capacity: u32,
) -> Result<(), Box<dyn std::error::Error>> {
    tape.advance_to(sequence, outbox)?;
    let presented = link.inventory_panel().capacity.ok_or("I07 capacity omitted from inventory panel")?;
    assert_eq!((presented.capacity, presented.free), (capacity, free), "I07 capacity at sequence {sequence}");
    Ok(())
}

fn require_captured_inventory_order(
    inventory: Option<&oteryn_session::CharacterInventory>,
    expected: &[(u32, i64)],
) -> Result<(), Box<dyn std::error::Error>> {
    let inventory = inventory.ok_or("I07 captured backpack inventory is missing")?;
    let actual: Vec<_> = inventory.entries.iter().map(|entry| {
        (entry.item_definition_ref.get(), i64::from(entry.count.get()))
    }).collect();
    assert_eq!(actual, expected, "I07 captured backpack display order");
    Ok(())
}

fn require_empty_loot_queue(
    commands: &mut tokio::sync::mpsc::UnboundedReceiver<crate::combat_input::PlayCommand>,
    probe: usize,
) -> Result<(), Box<dyn std::error::Error>> {
    match commands.try_recv() {
        Err(tokio::sync::mpsc::error::TryRecvError::Empty) => Ok(()),
        other => Err(format!("I07 probe {probe} left extra command or closed queue: {other:?}").into()),
    }
}

#[test]
fn i07_duplicate_final_request_fails_queue_check() -> Result<(), Box<dyn std::error::Error>> {
    let (send, mut commands) = tokio::sync::mpsc::unbounded_channel();
    require_empty_loot_queue(&mut commands, 28)?;
    send.send(crate::combat_input::PlayCommand::ServerMechanic(
        oteryn_client_runtime::server_mechanic::ServerMechanicCommand {
            capability: oteryn_session::quick_loot::CAPABILITY_QUICK_LOOT_V1,
            command_type: oteryn_session::quick_loot::COMMAND_TYPE_QUICK_LOOT,
            payload: vec![],
        },
    ))?;
    assert!(require_empty_loot_queue(&mut commands, 28).is_err());
    Ok(())
}
