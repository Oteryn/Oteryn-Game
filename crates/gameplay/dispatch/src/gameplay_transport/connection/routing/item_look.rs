//! Item look command body; predicate and connection control flow stay in `connection.rs`.

use super::super::{
    AdmittedSession, CAPABILITY_ITEM_LOOK_V1, ExactActorRef, FreshAdmissionAuthority,
    ItemLookRefusal, ItemLookResult, ItemLookSelection, ItemLookTarget, LookReply,
    SelectedCapabilities, SessionItemView, SessionVisibility, decode_item_look_intent_for,
    known_creature_generation,
};
use super::Dispatch;
use oteryn_protocol_oteryn::ClientCommandView;

#[derive(Clone, Copy)]
pub(in crate::gameplay_transport::connection) struct LookViews<'a> {
    pub items: Option<&'a SessionItemView>,
    pub visibility: Option<&'a SessionVisibility>,
}

pub(in super::super) async fn route<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    admitted: &mut AdmittedSession,
    command: ClientCommandView<'_>,
    selected_capabilities: SelectedCapabilities,
    visibility: &Option<SessionVisibility>,
    item_view: &Option<SessionItemView>,
) -> Dispatch {
    let selection = ItemLookSelection {
        extended: selected_capabilities.contains(CAPABILITY_ITEM_LOOK_V1),
    };
    if !admitted.continuity.look.admit(tokio::time::Instant::now()) {
        return Dispatch::Look(
            LookReply::plain(ItemLookResult::Refused(ItemLookRefusal::RateLimited)),
            selection,
            None,
        );
    }
    let Ok(intent) = decode_item_look_intent_for(command.payload, selection) else {
        return Dispatch::Unregistered;
    };
    let views = LookViews { items: item_view.as_ref(), visibility: visibility.as_ref() };
    let result = observe(authority, actor, *admitted, &intent.target, views).await;
    Dispatch::Look(result, selection, Some(intent.target))
}

pub(in crate::gameplay_transport::connection) async fn observe(
    authority: &impl FreshAdmissionAuthority,
    actor: ExactActorRef,
    admitted: AdmittedSession,
    target: &ItemLookTarget,
    views: LookViews<'_>,
) -> LookReply {
    let session = admitted.game_session_id;
    match target {
        ItemLookTarget::WorldObject(target) => authority.look_world_object(actor, session, target).await,
        ItemLookTarget::Creature(entity) => {
            let result = match known_creature_generation(*entity) {
                Err(refusal) => ItemLookResult::Refused(refusal),
                Ok(_) if !views.visibility.is_some_and(|view| view.shows(*entity)) => {
                    ItemLookResult::Refused(ItemLookRefusal::NotVisible)
                }
                Ok(_) => authority.look_creature(actor, session, *entity).await,
            };
            LookReply::plain(result)
        }
        ItemLookTarget::Item(handle) => {
            let Some(items) = views.items.filter(|view| view.resolve(*handle).is_some()) else {
                return LookReply::plain(ItemLookResult::Refused(ItemLookRefusal::NotAvailable));
            };
            authority.look_item(actor, session, admitted.item_fence, items, *handle).await
        }
    }
}
