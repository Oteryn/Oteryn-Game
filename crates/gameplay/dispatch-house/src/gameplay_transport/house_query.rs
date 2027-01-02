//! Town filtering uses the shipped server catalogue, never a client-supplied property set.
use crate::foundation::ExactActorRef;
use host::{HouseHost, HouseOwner, UseCommand};
use oteryn_protocol_oteryn::house::{self as wire, HouseDisposition as D};
#[path = "house_query/acl.rs"]
mod acl;
#[path = "house_query/host.rs"]
pub mod host;
use serde::Deserialize;
use std::sync::OnceLock;
#[derive(Deserialize)]
struct Catalogue {
    houses: Vec<Record>,
}
#[derive(Deserialize)]
pub struct Record {
    name: String,
    size_sqm: u32,
    beds: u16,
    pub identity: Identity,
    kind: CatalogueKind,
    pub rent_gold: u64,
    pub town: Town,
    provenance: Provenance,
    entrance: Entrance,
}
#[derive(Deserialize)]
struct Entrance {
    x: i32,
    y: i32,
    z: i16,
}
#[derive(Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum CatalogueKind {
    PrivateHouse,
    Shop,
    Guildhall,
}
impl CatalogueKind {
    pub fn database(self) -> &'static str {
        match self {
            Self::PrivateHouse => "private_house",
            Self::Shop => "shop",
            Self::Guildhall => "guildhall",
        }
    }
}
#[derive(Deserialize)]
pub struct Identity {
    pub key: String,
}
#[derive(Deserialize)]
pub struct Town {
    pub key: String,
}
#[derive(Deserialize)]
struct Provenance {
    engine_house: EngineHouse,
}
#[derive(Deserialize)]
struct EngineHouse {
    house_id: u32,
}
pub fn source_house_id(key: &str) -> Option<u32> {
    catalogue()?
        .iter()
        .find(|house| house.identity.key == key)
        .map(|house| house.provenance.engine_house.house_id)
        .filter(|id| *id != 0)
}
/// The House that owns this source identity: the inverse of [`source_house_id`].
pub fn source_house_key(id: u32) -> Option<&'static str> {
    catalogue()?
        .iter()
        .find(|house| id != 0 && house.provenance.engine_house.house_id == id)
        .map(|house| house.identity.key.as_str())
}
pub fn entrance(key: &str) -> Option<crate::foundation::LocalPosition> {
    let record = catalogue()?.iter().find(|r| r.identity.key == key)?;
    Some(crate::foundation::LocalPosition {
        x: record.entrance.x,
        y: record.entrance.y,
        floor: record.entrance.z,
    })
}
pub fn details(key: &str) -> Option<wire::HouseDetails> {
    let metadata = catalogue()?.iter().find(|h| h.identity.key == key)?;
    Some(wire::HouseDetails {
        name: metadata.name.clone(),
        size: metadata.size_sqm,
        beds: metadata.beds,
        entrance: (
            metadata.entrance.x.try_into().ok()?,
            metadata.entrance.y.try_into().ok()?,
            metadata.entrance.z.try_into().ok()?,
        ),
    })
}
pub fn source_house_kind(key: &str) -> Option<CatalogueKind> {
    catalogue()?
        .iter()
        .find(|house| house.identity.key == key)
        .map(|house| house.kind)
}
pub fn source_house_rent(key: &str) -> Option<u64> {
    catalogue()?
        .iter()
        .find(|house| house.identity.key == key)
        .map(|house| house.rent_gold)
}
pub fn catalogue() -> Option<&'static Vec<Record>> {
    static CATALOGUE: OnceLock<Option<Vec<Record>>> = OnceLock::new();
    CATALOGUE
        .get_or_init(|| {
            let mut all = Vec::new();
            for body in [
                include_str!("../../../../../content/houses/houses-00000-00499.json"),
                include_str!("../../../../../content/houses/houses-00500-00994.json"),
            ] {
                let parsed: Catalogue = serde_json::from_str(body).ok()?;
                if parsed.houses.len() > 500 {
                    return None;
                }
                all.extend(parsed.houses);
            }
            (all.len() <= 1024).then_some(all)
        })
        .as_ref()
}
impl<H: HouseHost> HouseOwner<'_, '_, '_, '_, H> {
    pub async fn query_houses(
        &self,
        actor: ExactActorRef,
        command: UseCommand,
        query: wire::HouseQuery,
        include_kind: bool,
        auction_order: bool,
        include_guild_selectors: bool,
    ) -> Option<Vec<u8>> {
        let refuse = || Some(wire::encode_house_result(D::Rejected, 0));
        let Some(fence) = command.item_fence else {
            return refuse();
        };
        if *self.world_id.as_bytes() != query.world
            || command.game_session_id != fence.game_session_id
            || fence.runtime_scope.world_id() != self.world_id
        {
            return refuse();
        }
        let content_digest = {
            let runtime = self.runtime.lock().await;
            let house_actor = (auction_order || query.acl.is_some())
                && super::house_query::host::current_house_actor(
                    &runtime,
                    actor,
                    command.game_session_id,
                    fence,
                );
            if !house_actor {
                let Ok(lease) = runtime.bound_attacker_lease(actor, command.game_session_id) else {
                    return refuse();
                };
                if runtime.owner_fence().is_err()
                    || lease.character_id().as_bytes() != fence.character_id.as_bytes()
                    || lease.generation() != fence.character_lease_generation
                    || !runtime
                        .player_control_facts(actor, command.game_session_id)
                        .is_ok_and(|facts| facts.control_loss.is_none())
                {
                    return refuse();
                }
            }
            runtime.content_pin().server_artifact_digest()
        };
        if let Some(read) = query.acl {
            return self
                .query_house_acl(
                    fence,
                    &query.town,
                    read,
                    content_digest,
                    include_kind,
                    include_guild_selectors,
                    query.acl_rules,
                    query.details,
                )
                .await;
        }
        let houses = catalogue()?
            .iter()
            .filter(|h| h.town.key == query.town)
            .map(|h| crate::durability::house_management::QualifiedHouse {
                key: h.identity.key.clone(),
                kind: h.kind.database(),
            })
            .collect();
        let page = crate::durability::house_management::HouseManagementPage {
            houses,
            cursor: query.cursor,
            auction_order,
        };
        match super::house_intent::retry_management(self.root, async || {
            self.root
                .read_house_management(
                    self.character,
                    self.holder,
                    fence,
                    page.clone(),
                    content_digest,
                )
                .await
        })
        .await
        {
            Ok(mut rows) => {
                let more = rows.len() > wire::PAGE_SIZE;
                rows.truncate(wire::PAGE_SIZE);
                let next = more
                    .then(|| {
                        rows.last().map(|row| {
                            if auction_order {
                                format!("{}/{}", row.auction_sort_end, row.house)
                            } else {
                                row.house.clone()
                            }
                        })
                    })
                    .flatten();
                let rows: Vec<_> = rows
                    .into_iter()
                    .map(|r| {
                        Some(wire::HouseSummary {
                            details: if query.details {
                                Some(details(&r.house)?)
                            } else {
                                None
                            },
                            house: r.house,
                            kind: match r.kind.as_str() {
                                "private_house" => wire::HouseKind::PrivateHouse,
                                "shop" => wire::HouseKind::Shop,
                                "guildhall" => wire::HouseKind::Guildhall,
                                _ => return None,
                            },
                            state: r.state,
                            rent: r.rent,
                            revision: r.revision,
                            acl_revision: r.acl_revision,
                            owned: r.owned,
                            move_out_ms: r.move_out_ms,
                            price: r.price,
                            ends_ms: r.ends_ms,
                            own_maximum: r.own_maximum,
                        })
                    })
                    .collect::<Option<Vec<_>>>()?;
                wire::encode_house_page(&rows, next.as_deref(), include_kind).ok()
            }
            Err(error) => super::house_intent::reply(Err(error)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_source_house_id_names_its_own_house() -> Result<(), Box<dyn std::error::Error>> {
        for record in catalogue().ok_or("missing catalogue")? {
            let key = record.identity.key.as_str();
            if let Some(id) = source_house_id(key) {
                assert_eq!(source_house_key(id), Some(key));
            }
        }
        assert_eq!(source_house_key(0), None);
        Ok(())
    }

    #[test]
    fn house_details_use_shipped_catalogue_and_global_floor()
    -> Result<(), Box<dyn std::error::Error>> {
        let record = catalogue()
            .and_then(|rows| rows.first())
            .ok_or("missing catalogue")?;
        let metadata = details(&record.identity.key).ok_or("missing details")?;
        assert_eq!(metadata.name, record.name);
        assert_eq!(metadata.size, record.size_sqm);
        assert_eq!(metadata.beds, record.beds);
        assert_eq!(i16::from(metadata.entrance.2), record.entrance.z);
        assert!((0..=15).contains(&metadata.entrance.2));
        assert!(details("oteryn:house.missing").is_none());
        Ok(())
    }

    #[test]
    fn shipped_catalogue_retains_all_three_global_building_classes() {
        assert!(catalogue().is_some(), "shipped catalogue parses");
        let empty = Vec::new();
        let catalogue = catalogue().unwrap_or(&empty);
        assert_eq!(
            catalogue
                .iter()
                .filter(|h| h.kind == CatalogueKind::Guildhall)
                .count(),
            66
        );
        assert_eq!(
            catalogue
                .iter()
                .filter(|h| h.kind == CatalogueKind::Shop)
                .count(),
            51
        );
        assert_eq!(
            source_house_kind("oteryn:content.house.zz_kept_key"),
            Some(CatalogueKind::Guildhall)
        );
    }
}
