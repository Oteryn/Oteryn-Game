//! Town filtering uses the shipped server catalogue, never a client-supplied property set.
use crate::foundation::ExactActorRef;
use host::{ComposedFreshAdmission, FreshAdmissionAuthority, UseCommand};
use oteryn_protocol_oteryn::house::{self as wire, HouseDisposition as D};
#[path = "house_query/acl.rs"]
mod acl;
#[path = "house_query/host.rs"]
pub(super) mod host;
use serde::Deserialize;
use std::sync::OnceLock;
#[derive(Deserialize)]
struct Catalogue {
    houses: Vec<Record>,
}
#[derive(Deserialize)]
struct Record {
    name: String,
    size_sqm: u32,
    beds: u16,
    identity: Identity,
    kind: CatalogueKind,
    rent_gold: u64,
    town: Town,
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
pub(super) enum CatalogueKind {
    PrivateHouse,
    Shop,
    Guildhall,
}
impl CatalogueKind {
    pub(super) fn database(self) -> &'static str {
        match self {
            Self::PrivateHouse => "private_house",
            Self::Shop => "shop",
            Self::Guildhall => "guildhall",
        }
    }
}
#[derive(Deserialize)]
struct Identity {
    key: String,
}
#[derive(Deserialize)]
struct Town {
    key: String,
}
#[derive(Deserialize)]
struct Provenance {
    engine_house: EngineHouse,
}
#[derive(Deserialize)]
struct EngineHouse {
    house_id: u32,
}
pub(super) fn source_house_id(key: &str) -> Option<u32> {
    catalogue()?
        .iter()
        .find(|house| house.identity.key == key)
        .map(|house| house.provenance.engine_house.house_id)
        .filter(|id| *id != 0)
}
pub(super) fn entrance(key: &str) -> Option<crate::foundation::LocalPosition> {
    let record = catalogue()?.iter().find(|r| r.identity.key == key)?;
    Some(crate::foundation::LocalPosition {
        x: record.entrance.x,
        y: record.entrance.y,
        floor: record.entrance.z,
    })
}
pub(super) fn details(key: &str) -> Option<wire::HouseDetails> {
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
pub(super) fn source_house_kind(key: &str) -> Option<CatalogueKind> {
    catalogue()?
        .iter()
        .find(|house| house.identity.key == key)
        .map(|house| house.kind)
}
pub(super) fn source_house_rent(key: &str) -> Option<u64> {
    catalogue()?
        .iter()
        .find(|house| house.identity.key == key)
        .map(|house| house.rent_gold)
}
fn catalogue() -> Option<&'static Vec<Record>> {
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
pub(super) async fn dispatch(
    authority: &impl FreshAdmissionAuthority,
    actor: ExactActorRef,
    command: UseCommand,
    body: &[u8],
    include_kind: bool,
    auction_order: bool,
    include_guild_selectors: bool,
) -> Option<Vec<u8>> {
    let Ok(query) = wire::decode_house_query(body) else {
        return Some(wire::encode_house_result(D::Rejected, 0));
    };
    if (auction_order && query.acl.is_some()) || (query.acl_rules && !include_guild_selectors) {
        return Some(wire::encode_house_result(D::Rejected, 0));
    }
    authority
        .house_query(
            actor,
            command,
            query,
            include_kind,
            auction_order,
            include_guild_selectors,
        )
        .await
}
impl ComposedFreshAdmission<'_, '_, '_> {
    pub(super) async fn query_houses(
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
                && super::house_transfer::current_house_actor(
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

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod tests {
    use super::*;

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
    fn house_query_dispatch_preserves_metadata_opt_in()
    -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        std::thread::Builder::new()
            .stack_size(64 << 20)
            .spawn(|| -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
                use super::super::connection::{
                    AdmissionRefusal, AdmittedSession, FreshAdmissionAttempt,
                };
                struct Authority(std::cell::Cell<bool>);
                impl FreshAdmissionAuthority for Authority {
                    async fn admit(
                        &self,
                        _: FreshAdmissionAttempt<'_>,
                    ) -> Result<AdmittedSession, AdmissionRefusal> {
                        Err(AdmissionRefusal::Unavailable)
                    }
                    async fn house_query(
                        &self,
                        _: ExactActorRef,
                        _: UseCommand,
                        query: wire::HouseQuery,
                        _: bool,
                        _: bool,
                        _: bool,
                    ) -> Option<Vec<u8>> {
                        self.0.set(query.details);
                        let record = catalogue()?.iter().find(|h| h.town.key == query.town)?;
                        let row = wire::HouseSummary {
                            details: query
                                .details
                                .then(|| details(&record.identity.key))
                                .flatten(),
                            house: record.identity.key.clone(),
                            kind: wire::HouseKind::PrivateHouse,
                            state: 1,
                            rent: record.rent_gold,
                            revision: 1,
                            acl_revision: 1,
                            owned: false,
                            move_out_ms: None,
                            price: 0,
                            ends_ms: None,
                            own_maximum: None,
                        };
                        wire::encode_house_page(&[row], None, false).ok()
                    }
                }
                let runtime = tokio::runtime::Builder::new_current_thread().build()?;
                runtime.block_on(async {
                    use crate::foundation::{ChannelId, GameSessionId, WorldId};
                    let mut id = [1; 16];
                    id[6] = 0x70;
                    id[8] = 0x80;
                    let actor = ExactActorRef::transport_fixture(
                        WorldId::decode(&id).map_err(|e| format!("{e:?}"))?,
                        ChannelId::decode(&id).map_err(|e| format!("{e:?}"))?,
                    );
                    let command = UseCommand {
                        game_session_id: GameSessionId::decode(&id)
                            .map_err(|e| format!("{e:?}"))?,
                        command_id: 1,
                        item_fence: None,
                    };
                    let mut query = vec![10, 16];
                    query.extend(id);
                    let town = b"oteryn:content.area.city.thais";
                    query.extend([18, town.len() as u8]);
                    query.extend(town);
                    let authority = Authority(std::cell::Cell::new(false));
                    let legacy = dispatch(&authority, actor, command, &query, false, false, false)
                        .await
                        .ok_or("missing legacy reply")?;
                    assert!(!authority.0.get());
                    query.extend([32, 1]);
                    let detailed =
                        dispatch(&authority, actor, command, &query, false, false, false)
                            .await
                            .ok_or("missing detailed reply")?;
                    assert!(authority.0.get());
                    assert!(detailed.len() > legacy.len());
                    query.extend([32, 1]);
                    assert_eq!(
                        dispatch(&authority, actor, command, &query, false, false, false).await,
                        Some(wire::encode_house_result(D::Rejected, 0))
                    );
                    Ok(())
                })
            })?
            .join()
            .map_err(|_| "house query test thread panicked")?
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
