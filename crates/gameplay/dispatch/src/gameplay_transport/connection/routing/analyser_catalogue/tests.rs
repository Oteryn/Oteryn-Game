use super::*;
use crate::gameplay_transport::{
    capabilities::{OfferedCapability, SelectedCapabilities},
    connection::{AdmissionRefusal, FirstEntryOutcome, FreshAdmissionAttempt, SessionContinuity},
};
use std::cell::Cell;
struct Authority(Cell<usize>);
impl FreshAdmissionAuthority for Authority {
    async fn admit(
        &self,
        _: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Unavailable)
    }
    async fn analyser_npc_prices_query(
        &self,
        _: AdmittedSession,
        ids: &[u32],
        npc_sell_price: bool,
    ) -> Option<Vec<u8>> {
        assert!(!npc_sell_price);
        assert_eq!(ids, &[1, 2]);
        oteryn_protocol_oteryn::analyser_catalogue::encode_npc_prices(&[(1, Some(15)), (2, None)])
            .ok()
    }
    async fn analyser_catalogue_query(&self, _: AdmittedSession, ids: &[u32]) -> Option<Vec<u8>> {
        self.0.set(self.0.get() + 1);
        oteryn_protocol_oteryn::analyser_catalogue::encode_reply(
            &ids.iter()
                .map(|id| oteryn_protocol_oteryn::analyser_catalogue::ItemInfo {
                    item_type: *id,
                    name: "Item".into(),
                    coin_worth: 0,
                })
                .collect::<Vec<_>>(),
        )
        .ok()
    }
}
#[test]
fn analyser_catalogue_route_enforces_selection_and_bounded_request()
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
                    let payload = oteryn_protocol_oteryn::analyser_catalogue::encode_request(&[1])?;
                    let command = oteryn_protocol_oteryn::ClientCommandView {
                        command_id: 1,
                        command_type: 734,
                        payload: &payload,
                    };
                    assert!(matches!(
                        route(&authority, &admitted, command).await,
                        Dispatch::Reply(crate::foundation::CommandStatus::Rejected, _)
                    ));
                    assert_eq!(authority.0.get(), 0);
                    admitted.continuity.selected_capabilities = SelectedCapabilities::select(
                        &[OfferedCapability {
                            id: 10,
                            requires: &[],
                        }],
                        &[10],
                    )
                    .ok_or("selection")?;
                    assert!(matches!(
                        route(
                            &authority,
                            &admitted,
                            oteryn_protocol_oteryn::ClientCommandView {
                                payload: &[1, 0],
                                ..command
                            }
                        )
                        .await,
                        Dispatch::Reply(crate::foundation::CommandStatus::Rejected, _)
                    ));
                    assert_eq!(authority.0.get(), 0);
                    let Dispatch::Reply(crate::foundation::CommandStatus::Accepted, reply) =
                        route(&authority, &admitted, command).await
                    else {
                        return Err("reply".into());
                    };
                    assert_eq!(
                        oteryn_protocol_oteryn::analyser_catalogue::decode_reply(&reply)?[0]
                            .item_type,
                        1
                    );
                    assert_eq!(authority.0.get(), 1);
                    Ok(())
                })
        })?
        .join()
        .map_err(|_| "analyser catalogue test thread")?
}

#[test]
fn analyser_valuable_prices_route_requires_capability_and_returns_definition_prices()
-> Result<(), Box<dyn std::error::Error>> {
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
    let payload = oteryn_protocol_oteryn::analyser_catalogue::encode_request(&[1, 2])?;
    let command = oteryn_protocol_oteryn::ClientCommandView {
        command_id: 1,
        command_type: 6360,
        payload: &payload,
    };
    let offered = [
        OfferedCapability {
            id: 10,
            requires: &[],
        },
        OfferedCapability {
            id: 599,
            requires: &[10],
        },
    ];
    let runtime = tokio::runtime::Builder::new_current_thread().build()?;
    runtime.block_on(async {
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(&offered, &[10]).ok_or("legacy selection")?;
        assert!(matches!(
            route(&authority, &admitted, command).await,
            Dispatch::Reply(crate::foundation::CommandStatus::Rejected, _)
        ));
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(&offered, &[10, 599]).ok_or("price selection")?;
        let Dispatch::Reply(crate::foundation::CommandStatus::Accepted, reply) =
            route(&authority, &admitted, command).await
        else {
            return Err("price reply".into());
        };
        let rows = oteryn_protocol_oteryn::analyser_catalogue::decode_npc_prices(&reply)?;
        assert_eq!(rows, vec![(1, Some(15)), (2, None)]);
        Ok(())
    })
}

#[test]
fn supply_analyser_reports_npc_sell_price_without_trade_window() -> SupplyResult {
    supply_prices("oteryn:item.tibia.i3577", Some(3))
}

#[test]
fn absent_when_no_npc_sells_item() -> SupplyResult {
    supply_prices("oteryn:item.tibia.i3415", None)
}

type SupplyResult = Result<(), Box<dyn std::error::Error + Send + Sync>>;

fn supply_prices(key: &'static str, expected: Option<u64>) -> SupplyResult {
    use oteryn_protocol_oteryn::analyser_catalogue as wire;

    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> SupplyResult {
            let (runtime, actor, session) =
                crate::gameplay_transport::actor_spell::tests::runtime_with_player(31);
            let offered =
                crate::gameplay_transport::capabilities::BUNDLE_WORLD_OFFERED_CAPABILITIES;
            let admitted = AdmittedSession {
                game_session_id: session,
                world_id: runtime.binding().world_id(),
                channel_id: runtime.binding().channel_id().ok_or("channel")?,
                runtime_actor: Some(actor),
                first_entry: FirstEntryOutcome::Positioned,
                controller: None,
                continuity: SessionContinuity {
                    selected_capabilities: SelectedCapabilities::select(
                        offered,
                        &[CAPABILITY_ANALYSER_V1, CAPABILITY_ANALYSER_NPC_PRICES_V1],
                    )
                    .ok_or("NPC price selection")?,
                    ..SessionContinuity::FRESH
                },
                item_fence: None,
            };
            let authority = SupplyAuthority::new(key)?;
            let payload = wire::encode_npc_sell_price_request(&[1])?;
            let reply = tokio::runtime::Builder::new_current_thread()
                .build()?
                .block_on(route(
                    &authority,
                    &admitted,
                    oteryn_protocol_oteryn::ClientCommandView {
                        command_id: 1,
                        command_type: COMMAND_TYPE_ANALYSER_NPC_PRICES,
                        payload: &payload,
                    },
                ));
            let Dispatch::Reply(crate::foundation::CommandStatus::Accepted, reply) = reply else {
                return Err("supply NPC price request rejected".into());
            };
            assert_eq!(wire::decode_npc_prices(&reply)?, [(1, expected)]);
            Ok(())
        })?
        .join()
        .map_err(|_| "supply price test thread panicked")?
}

struct SupplyAuthority {
    book: crate::gameplay_transport::NpcTalkBook,
    index: crate::content::item_ref::ItemDefinitionIndex,
}

impl SupplyAuthority {
    fn new(key: &str) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        let catalogue = crate::content::NpcDataCatalogue::load(
            std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
            std::ffi::OsStr::new("world"),
            crate::content::npc_catalogue_preproduction_limits(),
        )
        .map_err(|error| format!("{error:?}"))?;
        let model = catalogue
            .service_model_for_project()
            .map_err(|e| format!("{e:?}"))?;
        let index = crate::content::item_ref::ItemDefinitionIndex::decode(
            format!(
                r#"{{"schema":"OTERYN_NATIVE_ITEM_KEYS/v1","records":[["{key}","definition-r1"]]}}"#
            )
            .as_bytes(),
        )?;
        Ok(Self {
            book: crate::gameplay_transport::NpcTalkBook::from_model(&model),
            index,
        })
    }
}

impl FreshAdmissionAuthority for SupplyAuthority {
    async fn admit(
        &self,
        _: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Unavailable)
    }

    async fn analyser_npc_prices_query(
        &self,
        _: AdmittedSession,
        ids: &[u32],
        npc_sell_price: bool,
    ) -> Option<Vec<u8>> {
        crate::gameplay_transport::analyser_catalogue::project_npc_prices(
            &self.index,
            &self.book,
            ids,
            npc_sell_price,
        )
    }
}
