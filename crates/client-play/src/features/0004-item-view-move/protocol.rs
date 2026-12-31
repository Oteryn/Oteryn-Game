use crate::play::{Outbox, PlayLink, mailbox::lock};
use crate::play::feature_0023_presentation::state::ui_sound;
use oteryn_session::{CharacterInventory, SessionEvent};
use crate::{combat_input::PlayCommand, play::mailbox::{
    Mailbox, logout::{ExchangeCommand, ExchangeId, ExchangeKind, ExchangeOutcome, ExchangeProjection,
        ExchangeReduction, ExchangeReply, ExchangeRequest, ExchangeSlot, Release},
    outcome_notices::Family,
}};
use oteryn_client_runtime::inventory::{self, ItemMoveOutcome, MoveRequest};
use tokio::sync::mpsc::UnboundedSender;

#[derive(Debug)]
pub(in crate::play) enum Feedback {
    Item,
    Browse,
}

#[derive(Debug)]
struct Move {
    feedback: Feedback,
    request: MoveRequest,
}

pub(in crate::play) fn register_move(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    request: MoveRequest,
    feedback: Feedback,
) {
    mailbox.register_fifo_exchange(commands, ExchangeRequest {
        kind: ExchangeKind::Mutation,
        command: ExchangeCommand::ItemMove(request),
        stamp: None,
        recovery: None,
        projection: Box::new(Move { feedback, request }),
    });
}

impl ExchangeProjection for Move {
    fn slot(&self) -> Option<ExchangeSlot> { Some(ExchangeSlot::ItemMove) }

    fn reserve(&mut self, mailbox: &mut Mailbox, id: ExchangeId) -> bool {
        if mailbox.inventory_shutdown
            || mailbox.item_movement.pending
            || mailbox.owns_exchange_slot(ExchangeSlot::ItemMove)
            || matches!(self.feedback, Feedback::Browse) && mailbox.world_input_blocked()
        {
            return false;
        }
        #[cfg(bevy_shell)]
        if mailbox.managed_move.confirming() {
            return false;
        }
        match self.feedback {
            Feedback::Item => {
                oteryn_client_ui::target_move::cancel(&mut mailbox.target_walk);
            }
            Feedback::Browse => {
                if !crate::play::feature_0230_browse_field::protocol::begin_move(
                    &mut mailbox.browse_field, self.request.source, self.request.destination,
                ) {
                    return false;
                }
            }
        }
        mailbox.connection.move_reservation = Some(id);
        mailbox.item_movement.pending = true;
        // An older container refusal would otherwise hide this move's result.
        mailbox.containers.feedback = None;
        true
    }

    fn current(&self, mailbox: &Mailbox, id: ExchangeId) -> bool {
        mailbox.connection.move_reservation == Some(id)
            && mailbox.item_movement.pending
            && (matches!(self.feedback, Feedback::Item) || mailbox.browse_field.pending)
    }

    fn revoke_action(&mut self, _: &mut Mailbox, _: ExchangeId) {}

    fn reduce(&mut self, mailbox: &mut Mailbox, reply: ExchangeReply, current: bool) -> ExchangeReduction {
        let ExchangeReply::ItemMove { response, .. } = reply else {
            return ExchangeReduction::Applied;
        };
        let feedback = oteryn_client_ui::localization::tr(inventory::feedback(Some(response)));
        mailbox.connection.notices.confirm(ExchangeSlot::ItemMove, feedback);
        if let Some(sound) = ui_sound::UiSound::moved(self.request.destination, response.outcome) {
            ui_sound::hear(mailbox, sound);
        }
        if current {
            match self.feedback {
                Feedback::Item => {
                    // The next drag clears the line; until then a success keeps the refusal of
                    // the move that this one waited behind.
                    if response.outcome != ItemMoveOutcome::Moved
                        || mailbox.item_movement.feedback.is_none()
                    {
                        mailbox.item_movement.feedback = Some(feedback);
                    }
                }
                Feedback::Browse => crate::play::feature_0230_browse_field::protocol::apply_move(&mut mailbox.browse_field, Some(response)),
            }
        }
        ExchangeReduction::Applied
    }

    fn resolved(&mut self, mailbox: &mut Mailbox, id: ExchangeId, outcome: ExchangeOutcome, sent: bool) {
        if sent && outcome == ExchangeOutcome::Released(Release::Uncertain) {
            mailbox.connection.notices.record(Family::ItemMove, id, None);
        }
        if mailbox.connection.move_reservation != Some(id) {
            return;
        }
        mailbox.connection.move_reservation = None;
        mailbox.item_movement.pending = false;
        match self.feedback {
            Feedback::Item if outcome == ExchangeOutcome::Released(Release::QueueClosed) => {
                mailbox.item_movement.feedback = Some(tr!("Session ended"));
            }
            Feedback::Item if outcome == ExchangeOutcome::Released(Release::Unavailable) => {
                mailbox.item_movement.feedback = Some(oteryn_client_ui::localization::tr(inventory::feedback(None)));
            }
            Feedback::Browse => {
                use crate::play::feature_0230_browse_field::protocol;
                match outcome {
                    ExchangeOutcome::Released(Release::QueueClosed) => protocol::send_failed(&mut mailbox.browse_field),
                    ExchangeOutcome::Released(Release::Unavailable) => protocol::apply_move(&mut mailbox.browse_field, None),
                    _ => protocol::cancel_pending(&mut mailbox.browse_field),
                }
            }
            Feedback::Item => {}
        }
    }
}


impl Outbox {
    pub(in crate::play) fn inventory_initialize(
        &self,
        inventory: Option<CharacterInventory>,
        counted: bool,
    ) {
        let mut mailbox = lock(&self.0);
        mailbox.item_count_selected = counted;
        mailbox.inventory.apply(inventory);
    }

    /// Manual Sort Mode starts off in every session; 510 makes it available.
    pub(in crate::play) fn container_manual_sort_initialize(&self, selected: bool) {
        lock(&self.0).container_manual_sort =
            oteryn_client_ui::container_manual_sort::admitted(selected);
    }

    pub(in crate::play) fn inventory_end(&self) {
        self.equipment_initialize(false);
        let mut mailbox = lock(&self.0);
        mailbox.world_context.clear_targeting();
        mailbox.inventory = Default::default();
        mailbox.item_movement = Default::default();
        mailbox.action_queue = Default::default();
        mailbox.item_count_selected = false;
        mailbox.container_manual_sort = Default::default();
        mailbox.inventory_shutdown = true;
        // Public template references belong to this inventory session too.
        mailbox.discovery.inspection = Default::default();
    }
}

impl PlayLink {
    #[cfg(bevy_shell)]
    pub fn main_backpack_handle(&self) -> Option<oteryn_session::ItemHandle> {
        lock(&self.mailbox)
            .inventory
            .inventory
            .as_ref()?
            .main_backpack
            .map(|item| item.handle)
    }

    #[must_use]
    pub fn inventory_panel(&self) -> oteryn_client_ui::inventory::InventoryPanel {
        let mailbox = lock(&self.mailbox);
        let mut panel = mailbox.inventory.clone();
        if mailbox.scope_initialize {
            // A presented inventory can submit a registered mutation immediately.
            panel.inventory = None;
        }
        panel
    }
}

macro_rules! session_trait {
    ($($methods:tt)*) => {
        super::feature_0011_world_interaction::protocol::session_trait! {
            $($methods)*
            fn equipment_selected(&self) -> bool { false }
            fn item_count_selected(&self) -> bool { false }
            fn move_item(
                &mut self,
                _request: oteryn_client_runtime::inventory::MoveRequest,
            ) -> impl std::future::Future<
                Output = Result<
                    Option<oteryn_client_runtime::inventory::MoveResponse>,
                    oteryn_session::SessionError,
                >,
            > + Send {
                async { Ok(None) }
            }
        }
    };
}
pub(in crate::play) use session_trait;
macro_rules! dispatch {
    ($command:expr, $session:ident, $outbox:ident, $held:ident, $publish:ident; $($arms:tt)*) => {
        super::feature_0011_world_interaction::protocol::dispatch! {
            $command, $session, $outbox, $held, $publish;
            $($arms)*
        }
    };
}
pub(in crate::play) use dispatch;

impl Outbox {
    #[cfg(any(test, feature = "test-support"))]
    pub(in crate::play) fn item_move_result(
        &self,
        response: Option<oteryn_client_runtime::inventory::MoveResponse>,
    ) {
        if let Some(response) = response
            && self.fixture_settle_slot(ExchangeSlot::ItemMove, ExchangeReply::ItemMove { command_id: 1, response })
        {
            return;
        }
        let mut mailbox = lock(&self.0);
        mailbox.item_movement.pending = false;
        mailbox.item_movement.feedback = Some(oteryn_client_ui::localization::tr(
            oteryn_client_runtime::inventory::feedback(response),
        ));
    }
}

impl crate::play::mailbox::Mailbox {
    pub(in crate::play) fn inventory_events(&mut self, events: &[SessionEvent]) {
        for event in events {
            if let SessionEvent::Inventory(delta) = event {
                self.inventory.apply(Some(delta.value.clone()));
            }
            if let SessionEvent::InventoryCapacity(delta) = event {
                oteryn_client_ui::inventory_capacity::apply(&mut self.inventory, delta.value);
            }
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
mod audit_tests {
    #[test]
    // DEFECT L13-292: expected The per-tier aggregate remains 2/5 and agrees with hotkey counts; this test pins the observed behaviour and must be inverted when the defect is fixed.
    fn inventory_definition_aggregate_converges_with_reordered_item_delta_observed_defect_l13_292()
    -> Result<(), Box<dyn std::error::Error>> {
        // audit row L13-292
        use oteryn_protocol_oteryn::item_view::{
            decode_character_inventory, encode_character_inventory,
        };
        use oteryn_session::{CharacterInventory, ItemEntry};
        let entry = |handle, count, sub_type| -> Result<ItemEntry, Box<dyn std::error::Error>> {
            Ok(ItemEntry {
                handle: std::num::NonZeroU64::new(handle).ok_or("handle")?,
                item_definition_ref: std::num::NonZeroU32::new(77).ok_or("definition")?,
                appearance_id: 100,
                count: std::num::NonZeroU32::new(count).ok_or("count")?,
                sub_type,
            })
        };
        let backpack = ItemEntry {
            handle: std::num::NonZeroU64::new(99).ok_or("handle")?,
            item_definition_ref: std::num::NonZeroU32::new(1).ok_or("definition")?,
            appearance_id: 200,
            count: std::num::NonZeroU32::MIN,
            sub_type: 0,
        };
        let newer = CharacterInventory {
            main_backpack: Some(backpack),
            entries: vec![entry(1, 2, 0)?, entry(2, 5, 1)?],
            equipment: vec![],
        };
        let older = CharacterInventory {
            main_backpack: Some(backpack),
            entries: vec![entry(1, 3, 0)?, entry(2, 5, 1)?],
            equipment: vec![],
        };
        let (link, _, outbox) = crate::play::play_channel();
        for inventory in [newer, older] {
            let frame =
                encode_character_inventory(&inventory).map_err(|error| format!("{error:?}"))?;
            outbox.inventory_initialize(
                Some(decode_character_inventory(&frame).map_err(|error| format!("{error:?}"))?),
                true,
            );
        }
        let counts = link
            .inventory_panel()
            .inventory
            .ok_or("inventory")?
            .entries
            .into_iter()
            .map(|item| (item.sub_type, item.count.get()))
            .collect::<Vec<_>>();
        assert_eq!(counts, [(0, 3), (1, 5)]);
        Ok(())
    }

    #[test]
    fn recovery_snapshot_keeps_committed_equipment_move_exactly_once()
    -> Result<(), Box<dyn std::error::Error>> {
        // audit row L02-005
        use oteryn_protocol_oteryn::item_view::{
            decode_character_inventory_with_equip_drop, encode_character_inventory_with_equip_drop,
        };
        use oteryn_session::{
            CharacterInventory, ItemEntry,
            item_view::{EquipmentSlot, EquippedItem},
        };
        let item = ItemEntry {
            handle: std::num::NonZeroU64::new(41).ok_or("handle")?,
            item_definition_ref: std::num::NonZeroU32::new(301).ok_or("definition")?,
            appearance_id: 0,
            count: std::num::NonZeroU32::MIN,
            sub_type: 0,
        };
        let (_old_link, _, old_outbox) = crate::play::play_channel();
        old_outbox.item_move_result(None);
        let backpack = ItemEntry {
            handle: std::num::NonZeroU64::new(99).ok_or("backpack handle")?,
            item_definition_ref: std::num::NonZeroU32::MIN,
            appearance_id: 200,
            count: std::num::NonZeroU32::MIN,
            sub_type: 0,
        };
        let snapshot = CharacterInventory {
            entries: vec![],
            equipment: vec![EquippedItem {
                slot: EquipmentSlot::RightHand,
                item,
            }],
            main_backpack: Some(backpack),
        };
        let encoded = encode_character_inventory_with_equip_drop(&snapshot, true)
            .map_err(|e| format!("{e:?}"))?;
        let (recovered, _, recovery_outbox) = crate::play::play_channel();
        recovery_outbox.inventory_initialize(
            Some(
                decode_character_inventory_with_equip_drop(&encoded, true)
                    .map_err(|e| format!("{e:?}"))?,
            ),
            true,
        );
        let inventory = recovered
            .inventory_panel()
            .inventory
            .ok_or("inventory snapshot")?;
        assert!(inventory.entries.is_empty());
        assert_eq!(inventory.equipment.len(), 1);
        assert_eq!(inventory.equipment[0].item, item);
        Ok(())
    }
}
