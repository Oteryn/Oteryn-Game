//! A category/page is a whole bounded native window; its revision binds every shown row.
use super::*;
use crate::durability::npc_trade::{HirelingTradeSelection, NpcTradeError};

use oteryn_gameplay_dispatch_core::gameplay_transport::npc_command::hireling_services::trade::render;
pub use oteryn_gameplay_dispatch_core::gameplay_transport::npc_command::hireling_services::trade::resolve_trade;

pub(super) async fn open<H: NpcHost>(
    admission: &NpcOwner<'_, '_, '_, '_, H>,
    actor: ExactActorRef,
    command: UseCommand,
    intent: &NpcTalkIntent,
    context: Context,
    category: u8,
    page: u32,
) -> NpcTalkOutcome {
    let runtime = admission.runtime.lock().await;
    if admission.host.npc_conversations().current_npc(
        admission.host.chat(),
        &runtime,
        actor,
        command.game_session_id,
        intent,
    ) != Some(context.clone())
    {
        return rejected();
    }
    let Some(items) = super::super::host::pinned_index(&runtime, admission.active_generation)
    else {
        return rejected();
    };
    let Some(window) = render(category, page, context.0, items) else {
        return NpcConversations::bank_reply(
            intent,
            "That page is unavailable in the current catalogue.".into(),
        );
    };
    let mut outcome = NpcConversations::bank_reply(
        intent,
        format!(
            "{} — page {}. Say next, previous, or a category and page number.",
            catalogue::CATEGORIES[usize::from(category)],
            page + 1
        ),
    );
    outcome.window = Some(NpcTradeWindow {
        details: Vec::new(),
        open: Some((intent.npc_actor, window.revision)),
        offers: window.shown.clone(),
    });
    let Ok(mut sessions) = admission.host.npc_conversations().sessions.lock() else {
        return rejected();
    };
    let Some(state) = sessions.get_mut(&command.game_session_id) else {
        return rejected();
    };
    let Some(hireling) = state.hireling.as_mut() else {
        return rejected();
    };
    if hireling.context != context || !catalogue::allowed(category, hireling.snapshot.skills) {
        return rejected();
    }
    hireling.trade = Some(window);
    state.window = Some((
        intent.npc_actor,
        super::super::TradeWindowSelection::Ordinary,
    ));
    outcome
}

/// Recheck current entitlements before opening the durable native NPC-trade transaction.
/// That transaction repeats this House/identity proof under its authoritative locks.
pub async fn authorize_trade<H: NpcHost>(
    admission: &NpcOwner<'_, '_, '_, '_, H>,
    actor: ExactActorRef,
    command: UseCommand,
    intent: &NpcTradeIntent,
) -> Result<Option<HirelingTradeSelection>, NpcTradeError> {
    let context = {
        let runtime = admission.runtime.lock().await;
        let npc = super::super::service_context::live_npc(
            &runtime,
            actor,
            command.game_session_id,
            intent.npc_actor,
        )
        .ok_or(NpcTradeError::AuthorityRejected)?;
        let key = npc.key.as_str();
        let Some(id) = npc_identity(key) else {
            return Ok(None);
        };
        let sessions = admission
            .host
            .npc_conversations()
            .sessions
            .lock()
            .map_err(|_| NpcTradeError::AuthorityRejected)?;
        let state = sessions
            .get(&command.game_session_id)
            .and_then(|state| state.hireling.as_ref())
            .ok_or(NpcTradeError::AuthorityRejected)?;
        let window = state
            .trade
            .as_ref()
            .ok_or(NpcTradeError::AuthorityRejected)?;
        let offer = window
            .rows
            .get(intent.offer_index as usize)
            .ok_or(NpcTradeError::AuthorityRejected)?;
        if state.npc != intent.npc_actor
            || state.snapshot.id != id
            || window.revision != intent.catalogue_revision
        {
            return Err(NpcTradeError::AuthorityRejected);
        }
        (id, window.category, offer.row, state.context.clone())
    };
    let fence = command.item_fence.ok_or(NpcTradeError::AuthorityRejected)?;
    let snapshot = admission
        .root
        .load_house_hireling_service(
            admission.character,
            admission.holder,
            fence,
            *admission.channel_id.as_bytes(),
            context.0,
        )
        .await
        .map_err(NpcTradeError::Unavailable)?
        .ok_or(NpcTradeError::AuthorityRejected)?;
    if !catalogue::allowed(context.1, snapshot.skills) {
        return Err(NpcTradeError::RequirementNotMet);
    }
    let runtime = admission.runtime.lock().await;
    if admission.host.npc_conversations().current_npc(
        admission.host.chat(),
        &runtime,
        actor,
        command.game_session_id,
        &NpcTalkIntent {
            npc_actor: intent.npc_actor,
            text: String::new(),
        },
    ) != Some(context.3)
    {
        return Err(NpcTradeError::AuthorityRejected);
    }
    Ok(Some(HirelingTradeSelection {
        hireling_id: context.0,
        source_row: context.2,
        origin_channel: admission.channel_id,
        full_charges: None,
        wrapped_target: None,
    }))
}
