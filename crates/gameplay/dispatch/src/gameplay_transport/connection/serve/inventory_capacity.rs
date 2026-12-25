//! INVCAP-1: send the own character's capacity when it differs from the last one sent.
use super::*;
use oteryn_protocol_oteryn::inventory_capacity::CAPABILITY_INVENTORY_CAPACITY_V1;
use oteryn_protocol_oteryn::world_spatial_entities::DeltaSidecar;

/// A busy holder or an item clock that moved during the read refuses it.
const REREAD_AFTER_CHANGE: std::time::Duration = std::time::Duration::from_secs(1);

pub(super) async fn refresh<S, A>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
) -> Result<(), ServeEnd>
where
    S: AsyncRead + AsyncWrite + Unpin,
    A: FreshAdmissionAuthority,
{
    if !session
        .selected_capabilities
        .contains(CAPABILITY_INVENTORY_CAPACITY_V1)
        || session.visibility.is_none()
    {
        return Ok(());
    }
    // Visibility ticks every 250 ms; capacity is advisory and also sees out-of-connection
    // changes through this bounded refresh. Failed reads share the same bound, except the first
    // one after a known change: the player waits for that value, so it is read again soon. This
    // connection's own item commits and maximum-vitals changes (a level) open the gate
    // at once, so the next tick rereads (`reread_after_command`, `reread_after_vitals`).
    let now = tokio::time::Instant::now();
    if session
        .inventory_capacity_refresh_at
        .is_some_and(|next| now < next)
    {
        return Ok(());
    }
    let changed = session.inventory_capacity_refresh_at.is_none();
    session.inventory_capacity_refresh_at = Some(now + std::time::Duration::from_secs(5));
    let Some(capacity) = authority.observe_inventory_capacity(session.admitted).await else {
        if changed {
            session.inventory_capacity_refresh_at = Some(now + REREAD_AFTER_CHANGE);
        }
        return Ok(());
    };
    if session.inventory_capacity == Some(capacity) {
        return Ok(());
    }
    super::sidecar::write(stream, session, &DeltaSidecar::InventoryCapacity(capacity)).await?;
    session.inventory_capacity = Some(capacity);
    Ok(())
}

pub(super) fn reread_immediately_after_command(
    command: oteryn_protocol_oteryn::ClientCommandView<'_>,
    dispatch: &Dispatch,
) -> bool {
    use oteryn_protocol_oteryn::{atelier::v2, wheel};
    // NPC talk can commit a fee burn (including promotion). Detect the change
    // before the command is converted to a trade reply with optional item deltas.
    if matches!(dispatch, Dispatch::Npc(NpcIntentDisposition::Ok, _, true)) {
        return true;
    }
    let Dispatch::Reply(CommandStatus::Accepted, payload) = dispatch else {
        return false;
    };
    match command.command_type {
        wheel::COMMAND_TYPE_WHEEL_ALLOCATION => {
            wheel::decode_wheel_request(command.payload).is_ok_and(|request| request.action != 0)
                && wheel::decode_wheel_reply(payload).is_ok_and(|reply| !reply.refused)
        }
        v2::COMMAND_TYPE_ATELIER_V2_REPLACE_VESSEL => {
            v2::decode_reply(payload).is_ok_and(|reply| !reply.refused)
        }
        _ => false,
    }
}

/// INVCAP-1: a command of this connection that committed an item change (a move, a pickup or
/// drop, a use, an NPC trade) makes the next visibility tick reread the capacity.
pub(super) fn reread_after_command(
    session: &mut ServeState,
    command_type: u32,
    dispatch: &Dispatch,
) {
    use oteryn_protocol_oteryn::{mail, player_trade};
    let committed_transfer = match dispatch {
        Dispatch::Reply(CommandStatus::Accepted, payload) => {
            (command_type == u32::from(mail::COMMAND_TYPE_MAIL)
                && payload.as_slice() == [mail::MailOutcome::Posted as u8])
                || (command_type == player_trade::COMMAND_TYPE_PLAYER_TRADE_INTENT
                    && payload.as_slice() == [8, player_trade::ResultCode::Completed as u8])
        }
        _ => false,
    };
    if committed_transfer || changes_carried_weight(dispatch) {
        session.inventory_capacity_refresh_at = None;
    }
}

pub(super) fn changes_carried_weight(dispatch: &Dispatch) -> bool {
    match dispatch {
        Dispatch::ItemMove(outcome, _, _) => {
            *outcome == oteryn_protocol_oteryn::item_view::ItemMoveOutcome::Moved
        }
        Dispatch::Use(outcome) => {
            outcome.disposition == oteryn_protocol_oteryn::world_object::UseDisposition::Committed
        }
        Dispatch::NpcTrade(_, _, deltas) | Dispatch::NpcShop(_, _, _, deltas) => !deltas.is_empty(),
        Dispatch::Npc(_, _, changed) => *changed,
        Dispatch::TaskBoardDelivery(_) => true,
        Dispatch::CarriedBatch(reply) => matches!(
            reply,
            oteryn_protocol_oteryn::container_batch::Reply::Committed(_)
        ),
        Dispatch::Stash(reply) => {
            reply.outcome == oteryn_protocol_oteryn::stash::StashOutcome::Committed
        }
        Dispatch::Depot(reply) => {
            reply.outcome == oteryn_protocol_oteryn::depot::DepotOutcome::Moved
        }
        _ => false,
    }
}

/// INVCAP-1: a changed maximum health or mana (a level gained or lost) changes the capacity
/// too; the next visibility tick rereads it.
pub(super) fn reread_after_vitals(
    session: &mut ServeState,
    vitals: &oteryn_protocol_oteryn::actor_spell::ActorVitals,
) {
    let maxima = (vitals.max_health, vitals.max_mana);
    if session
        .inventory_capacity_vitals_max
        .replace(maxima)
        .is_some_and(|previous| previous != maxima)
    {
        session.inventory_capacity_refresh_at = None;
    }
}
