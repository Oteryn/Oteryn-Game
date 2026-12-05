use super::*;
use crate::gameplay_transport::{
    capabilities::{OfferedCapability, SelectedCapabilities},
    connection::{AdmissionRefusal, FirstEntryOutcome, FreshAdmissionAttempt, SessionContinuity},
};
use oteryn_protocol_oteryn::house_podium as wire;
use std::cell::Cell;
struct Authority(Cell<usize>);
impl FreshAdmissionAuthority for Authority {
    async fn admit(
        &self,
        _: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Unavailable)
    }
    async fn house_podium(
        &self,
        _: AdmittedSession,
        request: crate::gameplay_transport::house_podium::Request,
    ) -> Option<Vec<u8>> {
        let crate::gameplay_transport::house_podium::Request::Preview(request) = request else {
            return None;
        };
        self.0.set(self.0.get() + 1);
        assert_eq!(request.key, "oteryn:creature.rat");
        oteryn_protocol_oteryn::house_podium::preview::Artwork::encode(Some(
            oteryn_protocol_oteryn::house_podium::preview::Artwork {
                object: false,
                direction: request.direction,
                looks: [21; 2],
            },
        ))
    }
}
#[test]
fn podium_artwork_route_decodes_draft_and_returns_real_artwork_codec()
-> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
            tokio::runtime::Builder::new_current_thread()
                .build()?
                .block_on(async {
                    let (runtime, actor, session) =
                        crate::gameplay_transport::actor_spell::tests::runtime_with_player(31);
                    let mut admitted = AdmittedSession {
                        game_session_id: session,
                        world_id: runtime.binding().world_id(),
                        channel_id: runtime.binding().channel_id().ok_or("channel")?,
                        runtime_actor: Some(actor),
                        first_entry: FirstEntryOutcome::Positioned,
                        controller: None,
                        continuity: SessionContinuity::FRESH,
                        item_fence: None,
                    };
                    let authority = Authority(Cell::new(0));
                    let payload = oteryn_protocol_oteryn::house_podium::preview::Request {
                        display_kind: 3,
                        direction: 1,
                        key: "oteryn:creature.rat".into(),
                    }
                    .encode()
                    .ok_or("request")?;
                    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                        &[OfferedCapability {
                            id: 150,
                            requires: &[],
                        }],
                        &[150],
                    )
                    .ok_or("selection")?;
                    let command = oteryn_protocol_oteryn::ClientCommandView {
                        command_id: 1,
                        command_type: 739,
                        payload: &payload,
                    };
                    assert!(
                        route(
                            &authority,
                            &admitted,
                            oteryn_protocol_oteryn::ClientCommandView {
                                payload: &[3, 1, 160],
                                ..command
                            },
                            None,
                        )
                        .await
                        .is_none()
                    );
                    assert_eq!(authority.0.get(), 0);
                    let Some(Dispatch::Reply(crate::foundation::CommandStatus::Accepted, reply)) =
                        route(&authority, &admitted, command, None).await
                    else {
                        return Err("artwork reply".into());
                    };
                    assert_eq!(
                        oteryn_protocol_oteryn::house_podium::preview::Artwork::decode(&reply)
                            .flatten()
                            .ok_or("artwork")?
                            .looks,
                        [21, 21]
                    );
                    assert_eq!(authority.0.get(), 1);
                    Ok(())
                })
        })?
        .join()
        .map_err(|_| "podium artwork test thread")?
}

#[test]
fn podium_set_requires_the_visibility_flags_exactly_when_489_is_selected() {
    use crate::gameplay_transport::house_podium::Request;
    use oteryn_protocol_oteryn::house_podium as wire;
    let set = wire::SetRequest {
        item: [7; 16],
        expected_revision: 2,
        display_kind: 1,
        direction: 0,
        key: "oteryn:content.outfit.citizen".into(),
    };
    let flags = wire::DisplayFlags {
        show_platform: true,
        show_outfit: false,
        show_mount: true,
    };
    let plain = set.encode().unwrap_or_default();
    let flagged = set.encode_flagged(flags).unwrap_or_default();
    assert_eq!(
        Request::decode_selected(wire::COMMAND_SET, &plain, false),
        Some(Request::Set(set.clone()))
    );
    assert_eq!(
        Request::decode_selected(wire::COMMAND_SET, &flagged, true),
        Some(Request::FlaggedSet(set, flags))
    );
    assert_eq!(
        Request::decode_selected(wire::COMMAND_SET, &plain, true),
        None
    );
    assert_eq!(
        Request::decode_selected(wire::COMMAND_SET, &flagged, false),
        None
    );
    assert_eq!(
        Request::decode_selected(wire::COMMAND_PROJECTION, &[4; 16], true),
        Some(Request::Projection([4; 16])),
        "projection requests are unchanged"
    );
}

struct QueryAuthority(Cell<bool>);
impl FreshAdmissionAuthority for QueryAuthority {
    async fn admit(
        &self,
        _: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Unavailable)
    }

    async fn house_podium(
        &self,
        _: AdmittedSession,
        request: crate::gameplay_transport::house_podium::Request,
    ) -> Option<Vec<u8>> {
        self.0.set(matches!(
            request,
            crate::gameplay_transport::house_podium::Request::Query([7; 16])
        ));
        Some(vec![0])
    }
}

#[test]
fn podium_query_route_resolves_a_clicked_handle_to_its_item_uuid()
-> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
            tokio::runtime::Builder::new_current_thread()
                .build()?
                .block_on(async {
                    let (runtime, actor, session) =
                        crate::gameplay_transport::actor_spell::tests::runtime_with_player(31);
                    let mut admitted = AdmittedSession {
                        game_session_id: session,
                        world_id: runtime.binding().world_id(),
                        channel_id: runtime.binding().channel_id().ok_or("channel")?,
                        runtime_actor: Some(actor),
                        first_entry: FirstEntryOutcome::Positioned,
                        controller: None,
                        continuity: SessionContinuity::FRESH,
                        item_fence: None,
                    };
                    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                        &[OfferedCapability {
                            id: wire::CAPABILITY_HOUSE_PODIUM_V1,
                            requires: &[],
                        }],
                        &[wire::CAPABILITY_HOUSE_PODIUM_V1],
                    )
                    .ok_or("selection")?;
                    let mut items = crate::gameplay_transport::item_view::SessionItemView::resume(
                        Default::default(),
                    )
                    .with_map_view();
                    let key = crate::gameplay_transport::item_view::ItemKey::Instance([7; 16]);
                    items
                        .map_view(&[key], |_| Ok(()))
                        .map_err(|error| format!("{error:?}"))?;
                    let handle = items.table().handle(&key).ok_or("podium handle")?;
                    let payload = wire::QueryItem::Handle(handle).encode();
                    let authority = QueryAuthority(Cell::new(false));
                    let dispatch = route(
                        &authority,
                        &admitted,
                        oteryn_protocol_oteryn::ClientCommandView {
                            command_id: 1,
                            command_type: wire::COMMAND_QUERY,
                            payload: &payload,
                        },
                        Some(&items),
                    )
                    .await;
                    assert!(matches!(
                        dispatch,
                        Some(Dispatch::Reply(CommandStatus::Accepted, reply)) if reply == [0]
                    ));
                    assert!(authority.0.get());
                    Ok(())
                })
        })?
        .join()
        .map_err(|_| "podium handle test thread")?
}
