use super::*;
use crate::durability::house_management::HouseAclQuery;
use crate::durability::house_scope_handoff::HouseId;
use crate::durability::item_transfer::CurrentCharacterItemFence;
use oteryn_gameplay_housing::house_management::HouseManagementList;

impl<H: HouseHost> HouseOwner<'_, '_, '_, '_, H> {
    // Each flag is a separate negotiated client capability read by the one caller.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn query_house_acl(
        &self,
        fence: CurrentCharacterItemFence,
        town: &str,
        read: wire::HouseAclRead,
        content_digest: [u8; 32],
        guildhalls: bool,
        include_guild_selectors: bool,
        acl_rules: bool,
        details: bool,
    ) -> Option<Vec<u8>> {
        let refuse = || Some(wire::encode_house_result(D::Rejected, 0));
        let Some(record) = catalogue()?
            .iter()
            .find(|h| h.identity.key == read.house && h.town.key == town)
        else {
            return refuse();
        };
        if record.kind == CatalogueKind::Guildhall && !guildhalls {
            return refuse();
        }
        let Some(house) = HouseId::new(self.world_id, &read.house) else {
            return refuse();
        };
        let list = match read.selector {
            wire::HouseAclSelector::Guest => HouseManagementList::Guest,
            wire::HouseAclSelector::Subowner => HouseManagementList::Subowner,
            wire::HouseAclSelector::Door { x, y, floor } => {
                let floor = floor.checked_neg()?;
                let cell = crate::content::LogicalCell {
                    x: i32::from(x),
                    y: i32::from(y),
                    z: i32::from(floor),
                };
                if let Some(map) = self.host.bundle_map() {
                    if map
                        .facts
                        .house_door(
                            crate::map::overlay::TilePos { x, y, floor },
                            record.provenance.engine_house.house_id,
                        )
                        .is_none()
                    {
                        return refuse();
                    }
                } else {
                    let Some(placement) = self
                        .host
                        .movement_cells()
                        .house_tiles()
                        .house_at(self.host.movement_cells().scope(), cell)
                        .ok()
                        .flatten()
                    else {
                        return refuse();
                    };
                    if placement.house().key != read.house || placement.door_at(cell).is_none() {
                        return refuse();
                    }
                }
                HouseManagementList::Door { x, y, floor }
            }
        };
        let query = HouseAclQuery {
            house,
            list,
            include_guild_selectors: include_guild_selectors && !acl_rules,
            acl_rules,
        };
        match super::super::house_intent::retry_management(self.root, async || {
            self.root
                .read_house_acl(
                    self.character,
                    self.holder,
                    fence,
                    query.clone(),
                    content_digest,
                )
                .await
        })
        .await
        {
            Ok(view) => {
                let snapshot = wire::HouseAclSnapshot {
                    revision: view.revision,
                    members: view.members,
                    member_names: if details {
                        view.member_names
                    } else {
                        Vec::new()
                    },
                    guild_selectors: view.guild_selectors,
                };
                if let Some(rules) = view.rules {
                    wire::encode_house_acl_rules_snapshot(&snapshot, &rules).ok()
                } else {
                    wire::encode_house_acl_snapshot(&snapshot).ok()
                }
            }
            Err(error) => super::super::house_intent::reply(Err(error)),
        }
    }
}
