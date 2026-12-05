//! Imbuement shrine panel state and command construction.
#[path = "../0470-imbuement-scroll-catalogue/protocol.rs"]
mod catalogue_protocol;
#[path = "../0447-imbuement-details/protocol.rs"]
pub mod details;
#[path = "state/equipment_tracker.rs"]
pub mod equipment_tracker;
#[path = "../0470-imbuement-scroll-catalogue/view.rs"]
mod family_names;
mod input;
mod view;
pub use family_names::{family_name, panel_text};
pub use input::{open_key, tracker_key};
pub use oteryn_client_runtime::imbue::{ImbueCommand, ImbueResponse, ItemHandle, imbuement};
pub use view::{selected_detail_text, slot_label, tracker_text};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Intent {
    Refresh,
    Apply,
    Clear,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ImbuePanel {
    pub details_selected: bool,
    pub affordability_selected: bool,
    /// Gold coverage in the order of the current material quotes.
    pub details_affordable: Vec<bool>,
    pub protection_pending: Option<ItemHandle>,
    /// Capability 491 is selected: offers carry their success percentage.
    pub success_selected: bool,
    /// The success percentage of each offer of `window`, in offer order.
    pub success: Vec<u8>,
    pub details_pending: Option<ItemHandle>,
    pub details_attempted: bool,
    pub details: Option<oteryn_client_runtime::imbuement_details::Reply>,
    pub details_feedback: Option<&'static str>,
    pub selected: bool,
    pub open: bool,
    pub tracker_open: bool,
    pub equipment: equipment_tracker::EquipmentTracker,
    pub tracker_minutes: String,
    pub tracker_hidden: [bool; 4],
    pub pending: bool,
    pub refresh_required: bool,
    pub item: Option<ItemHandle>,
    pub slot: u8,
    pub offer: usize,
    pub window: Option<imbuement::ImbuementWindow>,
    pub feedback: Option<&'static str>,
}

pub fn apply_result(panel: &mut ImbuePanel, response: &ImbueResponse) {
    if response.reply.is_none() {
        panel.window = None;
        panel.success.clear();
        panel.details = None;
        panel.details_affordable.clear();
        panel.details_pending = None;
        panel.details_attempted = false;
        panel.details_feedback = None;
        panel.slot = 0;
        panel.offer = 0;
    }
    catalogue_protocol::apply_result(panel, response);
}

impl ImbuePanel {
    pub fn invalidate_item_scope(&mut self) {
        *self = Self {
            selected: self.selected,
            details_selected: self.details_selected,
            affordability_selected: self.affordability_selected,
            success_selected: self.success_selected,
            open: self.open,
            tracker_open: self.tracker_open,
            tracker_minutes: self.tracker_minutes.clone(),
            tracker_hidden: self.tracker_hidden,
            feedback: Some(tr!("Select an item in the current activity and refresh it")),
            ..Self::default()
        };
    }

    pub fn select_item(&mut self, item: ItemHandle) {
        if self.pending || self.item == Some(item) {
            return;
        }
        self.item = Some(item);
        self.window = None;
        self.success.clear();
        self.details = None;
        self.details_affordable.clear();
        self.details_pending = None;
        self.details_attempted = false;
        self.details_feedback = None;
        self.refresh_required = false;
        self.slot = 0;
        self.offer = 0;
        self.feedback = Some(tr!("Refresh the selected item at the shrine"));
    }
    pub fn select_slot(&mut self, slot: u8) -> bool {
        if !self.selected
            || self.pending
            || self
                .window
                .as_ref()
                .is_none_or(|window| slot >= window.slot_count)
        {
            return false;
        }
        self.slot = slot;
        true
    }
    pub fn select_offer(&mut self, offer: usize) -> bool {
        if !self.selected
            || self.pending
            || self
                .window
                .as_ref()
                .is_none_or(|window| offer >= window.offers.len())
        {
            return false;
        }
        self.offer = offer;
        true
    }
    pub fn can_apply(&self) -> bool {
        self.apply_offer_available() && details::gold_affordable(self, self.offer) != Some(false)
    }

    pub fn can_request_protection(&self) -> bool {
        self.affordability_selected && self.apply_offer_available()
    }

    fn apply_offer_available(&self) -> bool {
        self.selected
            && self.item.is_some()
            && !self.pending
            && self.window.as_ref().is_some_and(|window| {
                let Some(offer) = window.offers.get(self.offer) else {
                    return false;
                };
                self.slot < window.slot_count
                    && !window.applied.iter().any(|applied| {
                        applied.slot == self.slot
                            || conflict_group(applied.family) == conflict_group(offer.family)
                    })
                    && (!self.details_selected
                        || self.details.as_ref().is_some_and(|details| {
                            Some(details.item) == self.item
                                && details.quotes.iter().any(|quote| {
                                    quote.family == offer.family
                                        && quote.tier == offer.tier
                                        && quote.recipe_available
                                })
                        }))
            })
    }
    pub fn can_clear(&self) -> bool {
        self.selected
            && self.item.is_some()
            && !self.pending
            && self.window.as_ref().is_some_and(|window| {
                self.slot < window.slot_count
                    && window
                        .applied
                        .iter()
                        .any(|applied| applied.slot == self.slot)
            })
    }
}

/// One-based families corresponding to the server's imbuement_category_group.
fn conflict_group(family: u8) -> u8 {
    match family {
        21..=25 => 2,
        26 => 13,
        other => other,
    }
}

pub fn request(panel: &mut ImbuePanel, intent: Intent) -> Option<ImbueCommand> {
    if !panel.selected || panel.pending {
        return None;
    }
    let item = match panel.item {
        Some(item) => item,
        None => {
            panel.feedback = Some(tr!("Select an item to imbue"));
            return None;
        }
    };
    let action = match intent {
        Intent::Refresh => {
            panel.refresh_required = false;
            imbuement::ImbuementAction::Query
        }
        Intent::Apply => {
            if !panel.can_apply() {
                panel.feedback = Some(tr!(
                    "Select an empty slot and an available offer; refresh missing material details"
                ));
                return None;
            }
            let window = panel.window.as_ref()?;
            (panel.slot < window.slot_count).then_some(())?;
            let index = u8::try_from(panel.offer).ok()?;
            window.offers.get(panel.offer)?;
            imbuement::ImbuementAction::Apply {
                slot: panel.slot,
                imbuement: index,
            }
        }
        Intent::Clear => {
            if !panel.can_clear() {
                panel.feedback = Some(tr!("Select an occupied slot to clear"));
                return None;
            }
            (panel.slot < panel.window.as_ref()?.slot_count).then_some(())?;
            imbuement::ImbuementAction::Clear { slot: panel.slot }
        }
    };
    panel.pending = true;
    panel.feedback = None;
    Some(ImbueCommand(imbuement::ImbuementRequest { item, action }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::num::NonZeroU64;

    #[test]
    fn actions_are_built_from_loaded_server_state() {
        let mut panel = ImbuePanel {
            selected: true,
            item: NonZeroU64::new(7),
            slot: 1,
            window: Some(imbuement::ImbuementWindow {
                slot_count: 2,
                applied: vec![],
                offers: vec![imbuement::ImbuementOffer {
                    family: 4,
                    tier: 2,
                    gold: 90,
                    requires_premium: false,
                }],
                clear_gold: 12,
            }),
            ..ImbuePanel::default()
        };
        assert_eq!(
            request(&mut panel, Intent::Apply).map(|command| command.0.action),
            Some(imbuement::ImbuementAction::Apply {
                slot: 1,
                imbuement: 0
            })
        );
    }

    #[test]
    fn refusal_is_visible_and_success_replaces_the_window() {
        let mut panel = ImbuePanel {
            pending: true,
            ..ImbuePanel::default()
        };
        apply_result(
            &mut panel,
            &ImbueResponse {
                status: oteryn_client_runtime::imbue::CommandStatus::Accepted,
                success: Vec::new(),
                reply: Some(imbuement::ImbuementReply {
                    result: imbuement::ImbuementResult::MaterialsMissing,
                    window: None,
                }),
            },
        );
        assert!(panel_text(&panel).contains("materials are missing"));
    }
}

#[cfg(test)]
#[path = "tests/tracker.rs"]
mod tracker_cases;

#[cfg(test)]
#[path = "tests/slots.rs"]
mod slot_cases;

#[cfg(test)]
#[path = "tests/e2e_p21.rs"]
mod e2e_p21;
