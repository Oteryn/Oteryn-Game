//! Core part of `gameplay_transport::analyser_catalogue`, moved unchanged from `oteryn-gameplay-dispatch`.

use super::connection::AdmittedSession;
use crate::content::item_ref::ItemDefinitionIndex;
use crate::gameplay_transport::AdmissionOwners;
use oteryn_protocol_oteryn::analyser_catalogue::ItemInfo;
use oteryn_protocol_oteryn::analyser_catalogue::encode_reply;
use oteryn_protocol_oteryn::refusal_detail::RefusalDetail;

pub fn project(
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

pub fn lookup(index: &ItemDefinitionIndex, id: u32) -> Result<(&str, &str), RefusalDetail> {
    std::num::NonZeroU32::new(id)
        .and_then(|reference| index.definition_at(reference))
        .ok_or(RefusalDetail::UnknownItem)
}

impl AdmissionOwners<'_, '_, '_> {
    pub async fn analyser_catalogue_page(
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
