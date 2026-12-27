//! Read-only pinned item identity enrichment for the local hunting analysers.
use super::{ComposedFreshAdmission, NpcTalkBook, connection::AdmittedSession};
use crate::content::item_ref::ItemDefinitionIndex;
use oteryn_protocol_oteryn::analyser_catalogue::{ItemInfo, encode_reply};
use oteryn_protocol_oteryn::refusal_detail::RefusalDetail;

fn project(
    index: &ItemDefinitionIndex,
    ids: &[u32],
    name: impl Fn(&str, &str) -> String,
) -> Result<Vec<u8>, RefusalDetail> {
    let mut rows = Vec::with_capacity(ids.len());
    for id in ids {
        let (key, revision) = lookup(index, *id)?;
        let coin_worth =
            crate::domain::currency::Coin::from_production_key(key).map_or(0, |coin| coin.worth());
        rows.push(ItemInfo {
            item_type: *id,
            name: name(key, revision),
            coin_worth,
        });
    }
    encode_reply(&rows).map_err(|_| RefusalDetail::CatalogueUnavailable)
}

fn lookup(index: &ItemDefinitionIndex, id: u32) -> Result<(&str, &str), RefusalDetail> {
    std::num::NonZeroU32::new(id)
        .and_then(|reference| index.definition_at(reference))
        .ok_or(RefusalDetail::UnknownItem)
}

pub(super) fn project_npc_prices(
    index: &ItemDefinitionIndex,
    book: &NpcTalkBook,
    ids: &[u32],
    npc_sell_price: bool,
) -> Result<Vec<u8>, RefusalDetail> {
    let rows = ids
        .iter()
        .map(|&id| {
            let (key, revision) = lookup(index, id)?;
            let price = if npc_sell_price {
                book.lowest_sell_price(key, revision)
            } else {
                book.mean_buy_price(key, revision)
            };
            Ok((id, price))
        })
        .collect::<Result<Vec<_>, RefusalDetail>>()?;
    oteryn_protocol_oteryn::analyser_catalogue::encode_npc_prices(&rows)
        .map_err(|_| RefusalDetail::CatalogueUnavailable)
}

impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn analyser_npc_prices_page(
        &self,
        admitted: AdmittedSession,
        ids: &[u32],
        npc_sell_price: bool,
    ) -> Result<Vec<u8>, RefusalDetail> {
        let runtime = self.runtime.lock().await;
        if !super::battle_instinct_status::actor_is_current(&runtime, admitted) {
            return Err(RefusalDetail::AuthorityChanged);
        }
        let index = super::item_ref_admission::pinned_index(&runtime, self.active_generation)
            .ok_or(RefusalDetail::CatalogueUnavailable)?;
        let book = self
            .states
            .chat
            .npc_talk()
            .ok_or(RefusalDetail::CatalogueUnavailable)?;
        project_npc_prices(index, book, ids, npc_sell_price)
    }

    pub(super) async fn analyser_catalogue_page(
        &self,
        admitted: AdmittedSession,
        ids: &[u32],
    ) -> Result<Vec<u8>, RefusalDetail> {
        let runtime = self.runtime.lock().await;
        if !super::battle_instinct_status::actor_is_current(&runtime, admitted) {
            return Err(RefusalDetail::AuthorityChanged);
        }
        let native = self
            .active_generation
            .and_then(|generation| generation.native_gameplay())
            .ok_or(RefusalDetail::CatalogueUnavailable)?;
        let index = super::item_ref_admission::pinned_index(&runtime, self.active_generation)
            .ok_or(RefusalDetail::CatalogueUnavailable)?;
        project(index, ids, |key, revision| {
            use oteryn_gameplay_content::content::ReferenceItemField::Known;
            native
                .item_policy(key, revision)
                .and_then(|policy| {
                    if let Known(presentation) = &policy.record().semantics.presentation
                        && let Known(name) = &presentation.name
                    {
                        Some(name.clone())
                    } else {
                        None
                    }
                })
                .unwrap_or_default()
        })
    }
}
macro_rules! authority_methods {
    () => {
        fn analyser_npc_prices_query(
            &self,
            _admitted: $crate::gameplay_transport::AdmittedSession,
            _ids: &[u32],
            _npc_sell_price: bool,
        ) -> impl std::future::Future<
            Output = Result<Vec<u8>, oteryn_protocol_oteryn::refusal_detail::RefusalDetail>,
        > {
            async {
                Err(oteryn_protocol_oteryn::refusal_detail::RefusalDetail::CatalogueUnavailable)
            }
        }
        fn analyser_catalogue_query(
            &self,
            _admitted: $crate::gameplay_transport::AdmittedSession,
            _ids: &[u32],
        ) -> impl std::future::Future<
            Output = Result<Vec<u8>, oteryn_protocol_oteryn::refusal_detail::RefusalDetail>,
        > {
            async {
                Err(oteryn_protocol_oteryn::refusal_detail::RefusalDetail::CatalogueUnavailable)
            }
        }
    };
}
pub(super) use authority_methods;
macro_rules! composed_methods {
    () => {
        async fn analyser_npc_prices_query(
            &self,
            admitted: connection::AdmittedSession,
            ids: &[u32],
            npc_sell_price: bool,
        ) -> Result<Vec<u8>, oteryn_protocol_oteryn::refusal_detail::RefusalDetail> {
            self.analyser_npc_prices_page(admitted, ids, npc_sell_price)
                .await
        }
        async fn analyser_catalogue_query(
            &self,
            admitted: connection::AdmittedSession,
            ids: &[u32],
        ) -> Result<Vec<u8>, oteryn_protocol_oteryn::refusal_detail::RefusalDetail> {
            self.analyser_catalogue_page(admitted, ids).await
        }
    };
}
pub(super) use composed_methods;

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;
    #[test]
    fn analyser_catalogue_resolves_generation_refs_and_distinguishes_currency()
    -> Result<(), Box<dyn std::error::Error>> {
        let index = ItemDefinitionIndex::decode(br#"{"schema":"OTERYN_NATIVE_ITEM_KEYS/v1","records":[["oteryn:item.tibia.i3031","definition-r1"],["oteryn:item.tibia.i5000","definition-r1"]]}"#)?;
        let payload = project(&index, &[1, 2], |_, _| String::new()).map_err(|_| "projection")?;
        let rows = oteryn_protocol_oteryn::analyser_catalogue::decode_reply(&payload)?;
        assert_eq!((rows[0].item_type, rows[0].coin_worth), (1, 1));
        assert_eq!((rows[1].item_type, rows[1].coin_worth), (2, 0));
        assert_eq!(
            project(&index, &[3], |_, _| String::new()),
            Err(RefusalDetail::UnknownItem)
        );
        assert_eq!(
            project(&index, &[1, 1], |_, _| String::new()),
            Err(RefusalDetail::CatalogueUnavailable)
        );
        Ok(())
    }
}
