//! Continue after a cancelled exchange or adopt a committed destination scope.
use super::{Outbox, Stepper, publish};

pub(super) fn publish_scope_transition<T: Stepper>(
    error: &oteryn_session::SessionError,
    session: &mut T,
    outbox: &Outbox,
    held: &mut Vec<oteryn_session::WorldSpatialEntity>,
    modal: &mut crate::play::feature_0450_server_modal::protocol::Driver,
) -> bool {
    if matches!(
        error,
        oteryn_session::SessionError::LogoutInterrupted { .. }
    ) {
        if outbox.scope_publish(session) {
            *held = session.entities_changed(&[]).unwrap_or_default();
        } else {
            outbox.push(session.drain());
        }
        return true;
    }
    if !matches!(
        error,
        oteryn_session::SessionError::ScopeChanged
            | oteryn_session::SessionError::ActivityScopeChanged
    ) {
        return false;
    }
    if !publish(session, outbox, held) {
        outbox.reset_unbound_scope();
    }
    outbox.take_scope_modal_reset();
    reset_modal(session, outbox, modal);
    outbox.hud_stamina_initialize(session.feature_selected(199));
    true
}

pub(super) fn reset_modal<T: Stepper>(
    session: &T,
    outbox: &Outbox,
    modal: &mut crate::play::feature_0450_server_modal::protocol::Driver,
) {
    if outbox.owns_exchange_slot(super::ExchangeSlot::Modal) {
        return;
    }
    // Dropping the source driver closes its answer channel, including native dialogs.
    modal.reset_scope(session.feature_selected(450));
    *modal = std::mem::replace(
        modal,
        crate::play::feature_0450_server_modal::protocol::Driver::new(false),
    )
    .with_defaults(session.feature_selected(505))
    .with_input(session.feature_selected(
        oteryn_session::property_services::server_modal::input::CAPABILITY_SERVER_MODAL_INPUT_V1,
    ))
    .with_outbox(outbox);
}
