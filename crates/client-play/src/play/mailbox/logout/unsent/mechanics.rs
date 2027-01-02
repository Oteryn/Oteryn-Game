//! The panels behind server-mechanic commands, one arm for each route.
use super::settle;
use crate::play::{mailbox::Mailbox, session_loop::routes::MechanicRoute};
use oteryn_client_runtime::cui3::store::cosmetic_tokens::BALANCE;
use oteryn_client_runtime::server_mechanic::ServerMechanicCommand;
use oteryn_client_ui::inspection::{Request, decode_request};
use oteryn_client_ui::store::NameInputStatus;

/// The page query of the Team Finder.
const TEAM_PAGE_QUERY: u32 = 444;

pub(super) fn settle_mechanic(
    mailbox: &mut Mailbox,
    command: &ServerMechanicCommand,
    text: &'static str,
    unanswered: bool,
) {
    match MechanicRoute::of(command) {
        MechanicRoute::BrowseField => {
            let panel = &mut mailbox.browse_field;
            if settle(&mut panel.pending, &mut panel.feedback, text) {
                panel.feedback_target = None;
            }
        }
        MechanicRoute::BattleMetadata => mailbox.battle.metadata.request_dropped(),
        MechanicRoute::CoinMarket => {
            // The confirmed order keeps its operation, so a repeat cannot buy twice.
            let coins = &mut mailbox.market.coins;
            settle(&mut coins.pending, &mut coins.feedback, text);
        }
        MechanicRoute::QuickLoot => {
            let panel = &mut mailbox.discovery.loot;
            settle(&mut panel.pending, &mut panel.feedback, text);
        }
        MechanicRoute::Inspection => {
            let equipment = &mut mailbox.imbue.equipment;
            if let Some(item) = equipment.aside
                && decode_request(&command.payload).ok() == Some(Request::Item(item))
            {
                equipment.aside = None;
                equipment.pending = None;
                return;
            }
            let panel = &mut mailbox.discovery.inspection;
            settle(&mut panel.pending, &mut panel.feedback, text);
            if let Some(allow) = panel.permission_pending.take()
                && unanswered
            {
                panel.permission_unanswered(allow, std::time::Instant::now());
            }
            // An unanswered item keeps its empty entry, as a refused one does.
            if let Some(id) = panel.equipment_pending.take()
                && !unanswered
            {
                panel.equipment_details.remove(&id);
            }
            mailbox.imbue.equipment.pending = None;
        }
        MechanicRoute::ItemForge => {
            // The attempt stays for its retry.
            let panel = &mut mailbox.item_forge;
            settle(&mut panel.pending, &mut panel.feedback, text);
            panel.submitted = None;
        }
        MechanicRoute::DepotSearch => {
            let panel = &mut mailbox.depot_search;
            settle(&mut panel.pending, &mut panel.feedback, text);
        }
        MechanicRoute::Store | MechanicRoute::StoreLamp | MechanicRoute::StoreExtension => {
            settle_store(mailbox, text);
        }
        MechanicRoute::HotkeyEquip => {
            let panel = &mut mailbox.hotkey_equip;
            settle(&mut panel.pending, &mut panel.feedback, text);
            mailbox.bar_actions.equip_pending = false;
        }
        MechanicRoute::TeamLeader => {
            let panel = &mut mailbox.discovery.leader;
            settle(&mut panel.pending, &mut panel.feedback, text);
            panel.submitted = None;
        }
        MechanicRoute::TeamFinder => {
            let panel = &mut mailbox.discovery.teams;
            // A shown page follows the server's changes by itself.
            panel.refresh_due |= !unanswered
                && panel.pending == Some(TEAM_PAGE_QUERY)
                && !panel.later_page
                && panel.result.is_some();
            settle(&mut panel.pending, &mut panel.feedback, text);
        }
        MechanicRoute::PurchaseHistory => {
            let panel = &mut mailbox.discovery.history;
            settle(&mut panel.pending, &mut panel.feedback, text);
        }
        MechanicRoute::CastControl | MechanicRoute::CastConsent => {
            let panel = &mut mailbox.cast_control;
            settle(&mut panel.pending, &mut panel.feedback, text);
        }
        MechanicRoute::CastChat => {
            let panel = &mut mailbox.cast_chat;
            settle(&mut panel.pending, &mut panel.feedback, text);
        }
        MechanicRoute::TargetMove | MechanicRoute::CreaturePush | MechanicRoute::Unrouted => {}
    }
}

/// A confirmed purchase keeps its request, because repeating it with that identity is safe.
fn settle_store(mailbox: &mut Mailbox, text: &'static str) {
    mailbox.store_inbox_request_opening = None;
    let store = &mut mailbox.store;
    if store.pending && store.background {
        // The shown message is not about this read, which is due again.
        store.retained_feedback = None;
        if store.pending_action == BALANCE {
            store.token_balance_refresh = true;
        } else {
            store.balance_refresh = true;
        }
    } else if store.pending {
        store.feedback = Some(text.into());
    }
    store.abandon_browse();
    store.coin_history.pending = false;
    store.inbox_query_pending = None;
    if let Some((_, status @ NameInputStatus::Checking)) = &mut store.name_input {
        *status = NameInputStatus::Unavailable;
    }
}
