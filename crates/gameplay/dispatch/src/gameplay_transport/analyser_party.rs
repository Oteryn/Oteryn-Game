//! Bounded connection-interval counters, disclosed only through the current party owner.
use super::{ComposedFreshAdmission, connection::AdmittedSession};
use crate::content::item_ref::ItemDefinitionIndex;
use crate::foundation::ChannelRuntimeV1;
use oteryn_protocol_oteryn::analyser_party::{HuntRequest, Member, Price, encode_reply};
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_protocol_oteryn::{analyser::AnalyserFact, analyser_party::NeededPrice};
#[cfg(test)]
#[allow(unused_imports)]
use std::collections::BTreeMap;

#[path = "analyser_party_shared.rs"]
pub(super) mod shared;
pub(super) fn project(
    runtime: &ChannelRuntimeV1,
    streams: &super::analyser::AnalyserStreams,
    members: &[([u8; 16], String)],
    projected: &oteryn_protocol_oteryn::party::PartyResult,
    requester: &ItemDefinitionIndex,
    prices: &[Price],
) -> Option<Vec<u8>> {
    let census = runtime.positioned_player_census().ok()?;
    if members.len() != projected.members.len() {
        return None;
    }
    let prices = prices.iter().map(|p| (p.item, p.clone())).collect();
    let mut rows = Vec::new();
    for ((id, name), member) in members.iter().zip(&projected.members) {
        let snapshot = census.iter().find_map(|(actor, _, session)| {
            let session = *session;
            let lease = runtime.bound_attacker_lease(*actor, session).ok()?;
            if lease.character_id().as_bytes() != id {
                return None;
            }
            streams.accounting(*actor, session)
        });
        rows.push(match snapshot {
            Some((seconds, totals, index)) => totals.member(
                member.handle,
                name.clone(),
                seconds,
                index.as_deref(),
                requester,
                &prices,
            ),
            None => Member {
                handle: member.handle,
                name: name.clone(),
                ..Default::default()
            },
        });
    }
    encode_reply(&rows).ok()
}
impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn analyser_party_page(
        &self,
        admitted: AdmittedSession,
        command_id: u64,
        command_type: u32,
        request: HuntRequest,
        view: &mut super::party_command::SessionPartyView,
    ) -> Result<Vec<u8>, oteryn_protocol_oteryn::refusal_detail::RefusalDetail> {
        view.hunt_request = Some(request);
        view.hunt_reply = None;
        let _ = self
            .party_wire_command(admitted, command_id, command_type, &[], view)
            .await;
        view.hunt_request = None;
        view.hunt_reply.take().unwrap_or(Err(
            oteryn_protocol_oteryn::refusal_detail::RefusalDetail::Unavailable,
        ))
    }
}
macro_rules! authority_methods {
    () => {
        fn analyser_party_query(
            &self,
            _admitted: $crate::gameplay_transport::AdmittedSession,
            _command_id: u64,
            _command_type: u32,
            _request: oteryn_protocol_oteryn::analyser_party::HuntRequest,
            _view: &mut $crate::gameplay_transport::party_command::SessionPartyView,
        ) -> impl std::future::Future<
            Output = Result<Vec<u8>, oteryn_protocol_oteryn::refusal_detail::RefusalDetail>,
        > {
            async { Err(oteryn_protocol_oteryn::refusal_detail::RefusalDetail::Unavailable) }
        }
    };
}
pub(super) use authority_methods;
macro_rules! composed_methods {
    () => {
        async fn analyser_party_query(
            &self,
            admitted: connection::AdmittedSession,
            command_id: u64,
            command_type: u32,
            request: oteryn_protocol_oteryn::analyser_party::HuntRequest,
            view: &mut $crate::gameplay_transport::party_command::SessionPartyView,
        ) -> Result<Vec<u8>, oteryn_protocol_oteryn::refusal_detail::RefusalDetail> {
            self.analyser_party_page(admitted, command_id, command_type, request, view)
                .await
        }
    };
}
pub(super) use composed_methods;

use oteryn_gameplay_dispatch_core::gameplay_transport::analyser_party::MAX_ITEMS;
pub(super) use oteryn_gameplay_dispatch_core::gameplay_transport::analyser_party::Totals;
#[cfg(test)]
#[allow(unused_imports)]
use oteryn_gameplay_dispatch_core::gameplay_transport::analyser_party::item;

#[cfg(test)]
mod tests {
    use super::*;
    use oteryn_protocol_oteryn::analyser::AnalyserItemCount;
    #[test]
    fn party_accounting_values_committed_items_without_double_counting_coins()
    -> Result<(), Box<dyn std::error::Error>> {
        let index = ItemDefinitionIndex::decode(br#"{"schema":"OTERYN_NATIVE_ITEM_KEYS/v1","records":[["oteryn:item.tibia.i3031","definition-r1"],["oteryn:item.tibia.i5000","definition-r1"]]}"#)?;
        let item = |id, count| -> Result<AnalyserItemCount, &'static str> {
            Ok(AnalyserItemCount {
                item_type: std::num::NonZeroU32::new(id).ok_or("item")?,
                count: std::num::NonZeroU16::new(count).ok_or("count")?,
            })
        };
        let mut totals = Totals::default();
        totals.observe(&AnalyserFact::Kill { race: None });
        totals.observe(&AnalyserFact::KillLoot {
            race: None,
            corpse_items: vec![item(1, 10)?, item(2, 2)?],
            gold: 10,
        });
        totals.observe(&AnalyserFact::SupplyUsed(item(2, 3)?));
        let missing = totals.member(
            1,
            "Scout".into(),
            60,
            Some(&index),
            &index,
            &BTreeMap::new(),
        );
        assert_eq!(
            (
                missing.kills,
                missing.loot_items,
                missing.loot_value,
                missing.unpriced_loot,
                missing.unpriced_supplies
            ),
            (1, 12, 10, 2, 3)
        );
        assert_eq!(
            missing.needed_prices,
            vec![NeededPrice {
                item: 2,
                loot: true,
                supply: true
            }]
        );
        let valued = totals.member(
            1,
            "Scout".into(),
            60,
            Some(&index),
            &index,
            &BTreeMap::from([
                (
                    1,
                    Price {
                        item: 1,
                        loot: Some(1000),
                        supply: None,
                    },
                ),
                (
                    2,
                    Price {
                        item: 2,
                        loot: Some(5),
                        supply: Some(7),
                    },
                ),
            ]),
        );
        assert_eq!(
            (
                valued.loot_value,
                valued.supply_cost,
                valued.unpriced_loot,
                valued.unpriced_supplies
            ),
            (20, 21, 0, 0)
        );
        assert!(!valued.incomplete);
        let other = ItemDefinitionIndex::decode(br#"{"schema":"OTERYN_NATIVE_ITEM_KEYS/v1","records":[["oteryn:item.tibia.i3031","definition-r1"],["oteryn:item.tibia.i5001","definition-r1"]]}"#)?;
        let incompatible = totals.member(
            1,
            "Scout".into(),
            60,
            Some(&index),
            &other,
            &BTreeMap::from([(
                2,
                Price {
                    item: 2,
                    loot: Some(1000),
                    supply: Some(1000),
                },
            )]),
        );
        assert!(incompatible.incomplete);
        assert_eq!((incompatible.loot_value, incompatible.supply_cost), (10, 0));
        assert!(incompatible.needed_prices.is_empty());
        Ok(())
    }
    #[test]
    fn party_accounting_survives_queue_drain_but_resets_with_connection_generation()
    -> Result<(), &'static str> {
        let (_, actor, session) =
            crate::gameplay_transport::actor_spell::tests::runtime_with_player(31);
        let streams = super::super::analyser::AnalyserStreams::default();
        streams
            .snapshot(actor, session, 1, None)
            .ok_or("snapshot")?;
        streams.push(actor, session, AnalyserFact::Kill { race: None });
        streams.next(actor, session, 1).ok_or("batch")?;
        assert_eq!(
            streams
                .accounting(actor, session)
                .ok_or("counters")?
                .1
                .kills,
            1
        );
        streams
            .snapshot(actor, session, 2, None)
            .ok_or("replacement")?;
        assert_eq!(
            streams.accounting(actor, session).ok_or("fresh")?.1.kills,
            0
        );
        streams.forget(session);
        assert!(streams.accounting(actor, session).is_none());
        Ok(())
    }
}
