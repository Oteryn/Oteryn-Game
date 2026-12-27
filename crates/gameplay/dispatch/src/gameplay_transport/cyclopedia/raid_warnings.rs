//! Map warnings are projections of committed firings, separate from raid step delivery.
use super::*;
#[cfg(test)]
use oteryn_gameplay_encounter_rules::raid::RaidCatalogue;
#[cfg(test)]
use oteryn_gameplay_encounter_rules::raid::AREA_WARNING_LEAD_MS as AREA_LEAD_MS;
#[cfg(test)]
use oteryn_protocol_oteryn::cyclopedia::raid_warnings::Warning;
#[cfg(test)]
use oteryn_world_bundle::subarea::Table;
#[cfg(test)]
use std::collections::BTreeSet;
#[cfg(test)]
use oteryn_gameplay_dispatch_quests::gameplay_transport::cyclopedia::raid_warnings::{
    GROUND_FLOOR, SUBAREA_LEAD_MS, raid_warnings,
};

pub(super) async fn dispatch(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    id: u64,
    payload: &[u8],
) -> GuildReply {
    oteryn_gameplay_dispatch_quests::gameplay_transport::cyclopedia::raid_warnings::dispatch(
        &owner.quests(),
        admitted,
        id,
        payload,
    )
    .await
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
#[path = "raid_warnings_tests.rs"]
mod tests;
