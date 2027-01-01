use super::*;
use oteryn_gameplay_housing::house_management::{HOUSE_ACL_MEMBERS_MAX, HouseManagementList};
use oteryn_protocol_oteryn::house::MAX_GUILD_SELECTOR_BYTES;

#[derive(Clone)]
pub struct HouseAclQuery {
    pub house: HouseId,
    pub list: HouseManagementList,
    pub include_guild_selectors: bool,
    pub acl_rules: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HouseAclView {
    pub revision: u64,
    pub members: Vec<[u8; 16]>,
    pub member_names: Vec<String>,
    pub guild_selectors: Option<Vec<String>>,
    pub rules: Option<oteryn_protocol_oteryn::house::HouseAclRules>,
}
/// Whether this access role puts an item on a House tile from outside. Crystal
/// `HouseTile::queryAdd` refuses a guest and a player without an invitation.
fn role_throws_in(role: Option<&str>) -> bool {
    matches!(role, Some("OWNER" | "SUBOWNER"))
}

impl DurabilityRoot {
    /// Whether the current access of this Channel character lets it put an item on a tile of
    /// `house` from outside. A look: it writes no row.
    pub async fn house_admits_outside_item(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        house: HouseId,
    ) -> Result<bool> {
        if house.world_id() != fence.runtime_scope.world_id() {
            return Err(HouseManagementError::Rejected);
        }
        let recovery = authority
            .record_for(self)
            .map_err(|_| HouseManagementError::Rejected)?;
        let node = node.clone();
        self.run_look_in_turn(recovery, move |tx| {
            Box::pin(async move {
                if observe_item_only_fence(tx, &fence, &node).await?.is_err() {
                    return Ok(Err(HouseManagementError::Rejected));
                }
                let role = observe_house_access(tx, &house, fence.character_id).await?;
                Ok(Ok(role_throws_in(role.as_deref())))
            })
        })
        .await?
    }

    pub async fn read_house_acl(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        query: HouseAclQuery,
        content_digest: [u8; 32],
    ) -> Result<HouseAclView> {
        let HouseAclQuery {
            house,
            list,
            include_guild_selectors,
            acl_rules,
        } = query;
        if house.world_id() != fence.runtime_scope.world_id() || content_digest == [0; 32] {
            return Err(HouseManagementError::Rejected);
        }
        let list_key = list.key().ok_or(HouseManagementError::Rejected)?;
        let recovery = authority
            .record_for(self)
            .map_err(|_| HouseManagementError::Rejected)?;
        let node = node.clone();
        self.run_look_in_turn(recovery, move |tx| Box::pin(async move {
            let current = observe_item_only_fence(tx, &fence, &node).await?.is_ok()
                || observe_active_house_session(tx, &node, &fence).await?;
            if !current {
                return Ok(Err(HouseManagementError::Rejected));
            }
            let world = house.world_id().as_bytes().to_vec();
            let key = house.house_key();
            // One snapshot keeps the ACL members and the revision consistent.
            let property = sqlx::query("SELECT p.state,p.content_digest,p.ownership_generation::text,p.acl_revision::text,coalesce(game_house_effective_owner(p.world_id,p.house_key)=encode($3,'hex')::uuid,false) AS owned FROM game_house_properties p WHERE p.world_id=encode($1,'hex')::uuid AND p.house_key=$2")
                .bind(&world).bind(key).bind(fence.character_id.as_bytes().as_slice()).fetch_optional(&mut **tx).await?;
            let Some(property) = property else { return Ok(Err(HouseManagementError::Rejected)) };
            if ![3_i16,4].contains(&property.try_get("state")?) || property.try_get::<Vec<u8>,_>("content_digest")? != content_digest {
                return Ok(Err(HouseManagementError::Rejected));
            }
            if !property.try_get::<bool,_>("owned")? {
                let role = observe_house_access(tx, &house, fence.character_id).await?;
                if role.as_deref() != Some("SUBOWNER") || list != HouseManagementList::Guest { return Ok(Err(HouseManagementError::Rejected)); }
            }
            let rows: Vec<(Vec<u8>, String)> = sqlx::query_as(
                "SELECT uuid_send(a.character_id), COALESCE(r.name,'') FROM game_house_acl_entries a
                 LEFT JOIN game_character_roots r ON r.character_id=a.character_id
                     AND r.world_id=a.world_id AND r.lifecycle=1
                 WHERE a.world_id=encode($1,'hex')::uuid AND a.house_key=$2 AND a.list_key=$3
                 ORDER BY a.character_id LIMIT 201",
            )
                .bind(&world).bind(key).bind(&list_key).fetch_all(&mut **tx).await?;
            let (ids, member_names): (Vec<_>, Vec<_>) = rows.into_iter().unzip();
            if ids.len() > HOUSE_ACL_MEMBERS_MAX { return Ok(Err(HouseManagementError::Rejected)); }
            let Ok(members) = ids.into_iter().map(|id| id.try_into()).collect::<std::result::Result<Vec<[u8;16]>,_>>() else {
                return Ok(Err(HouseManagementError::Rejected));
            };
            let guild_selectors = if include_guild_selectors {
                // The list's guild rules can predate the current property-wide ACL revision.
                // Match the active tenure and rank identity, as the access check does.
                let rows = sqlx::query(
                    "SELECT g.name AS guild_name, r.name AS rank_name
                     FROM game_house_acl_guild_ranks a
                     CROSS JOIN LATERAL jsonb_to_recordset(a.rules) AS rule(guild UUID,rank SMALLINT,identity BIGINT)
                     JOIN game_guilds g ON g.guild_id=rule.guild AND g.world_id=a.world_id AND g.state IN(1,2)
                     LEFT JOIN game_guild_ranks r ON r.guild_id=g.guild_id AND r.level=rule.rank
                       AND r.house_acl_identity=rule.identity
                     WHERE NOT a.ordered_rules AND a.world_id=encode($1,'hex')::uuid AND a.house_key=$2 AND a.list_key=$3
                       AND a.ownership_generation=$4::text::numeric
                       AND (rule.rank IS NULL OR r.level IS NOT NULL)",
                )
                .bind(&world)
                .bind(key)
                .bind(&list_key)
                .bind(property.try_get::<&str, _>("ownership_generation")?)
                .fetch_all(&mut **tx)
                .await?;
                let mut selectors = Vec::with_capacity(rows.len());
                for row in &rows {
                    let guild: &str = row.try_get("guild_name")?;
                    let rank = row
                        .try_get::<Option<&str>, _>("rank_name")?
                        .map(|name| name.trim_matches(' '));
                    if rank.is_some_and(|name| {
                        name.is_empty() || name != name.trim() || name.contains(['@', '\r', '\n'])
                    }) {
                        return Ok(Err(HouseManagementError::Rejected));
                    }
                    let selector = format!("{}@{guild}", rank.unwrap_or_default());
                    if selector.len() > MAX_GUILD_SELECTOR_BYTES {
                        return Ok(Err(HouseManagementError::Rejected));
                    }
                    selectors.push(selector);
                }
                selectors.sort_unstable();
                Some(selectors)
            } else {
                None
            };
            let rules = if acl_rules {
                let (lines,ordered): (Vec<String>,bool) = sqlx::query_as("SELECT lines,ordered FROM game_house_acl_text(encode($1,'hex')::uuid,$2,$3)")
                    .bind(&world).bind(key).bind(&list_key).fetch_optional(&mut **tx).await?.unwrap_or_default();
                Some(oteryn_protocol_oteryn::house::HouseAclRules { lines, ordered })
            } else { None };
            Ok(Ok(HouseAclView {
                rules,
                revision: numeric_u64(&property, "acl_revision")?,
                members,
                member_names,
                guild_selectors,
            }))
        })).await?
    }
}

#[cfg(test)]
mod tests {
    use super::role_throws_in;

    #[test]
    fn only_the_owner_and_a_subowner_put_an_item_in_from_outside() {
        assert!(role_throws_in(Some("OWNER")));
        assert!(role_throws_in(Some("SUBOWNER")));
        assert!(!role_throws_in(Some("GUEST")));
        // A guest that the owner took off the lists has no role left.
        assert!(!role_throws_in(None));
    }
}
