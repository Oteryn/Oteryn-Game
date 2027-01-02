//! World-global House Management ACL access and Aleta editor tokens.
use super::house_management::{self, HouseManagementError, HouseManagementRequest};
use super::house_scope_handoff::HouseId;
use super::item_transfer::CurrentCharacterItemFence;
use super::spell_house_abi::{HouseAccess, HouseList, HousePresenceProof};
use super::spell_item_transaction::{SpellItemAuthority, SpellItemError, check_transaction};
use oteryn_gameplay_housing::house_management::{
    HOUSE_ACL_MEMBERS_MAX, HouseManagementAction, HouseManagementList,
};
pub use oteryn_gameplay_housing::house_spell_acl::list_id as house_list_id;
pub use oteryn_gameplay_housing::house_spell_acl::{
    HouseEditor, HouseListLine, list_access, list_lines, parse_list_line, permission,
};
use sqlx::{Postgres, Row, Transaction};
use std::collections::BTreeSet;

fn list_id(list: HouseList) -> Result<i64, SpellItemError> {
    house_list_id(list).map_err(SpellItemError::Rejected)
}
fn number(row: &sqlx::postgres::PgRow, column: &str) -> Result<u64, SpellItemError> {
    row.try_get::<String, _>(column)?
        .parse()
        .map_err(|_| SpellItemError::Rejected("stored House revision"))
}
async fn owner_access(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    house: &str,
) -> Result<(u64, HouseAccess), SpellItemError> {
    house_access_for_character(
        tx,
        authority.runtime_scope().world_id(),
        house,
        authority.character_id_bytes(),
    )
    .await
}
pub async fn house_access_for_character(
    tx: &mut Transaction<'_, Postgres>,
    world: crate::foundation::WorldId,
    house: &str,
    character: [u8; 16],
) -> Result<(u64, HouseAccess), SpellItemError> {
    let [access] = house_access_for_characters(tx, world, [(house, character)]).await?;
    Ok(access)
}

/// Lock each property before reading access for a multi-House operation.
pub async fn house_access_for_characters<const N: usize>(
    tx: &mut Transaction<'_, Postgres>,
    world: crate::foundation::WorldId,
    requests: [(&str, [u8; 16]); N],
) -> Result<[(u64, HouseAccess); N], SpellItemError> {
    lock_house_properties(tx, world, requests.map(|(house, _)| house)).await?;
    let mut result = [(0, HouseAccess::NotInvited); N];
    for (slot, (house, character)) in result.iter_mut().zip(requests) {
        *slot = read_house_access(tx, world, house, character).await?;
    }
    Ok(result)
}

/// The property lock port shared by single-House edits and multi-House access.
pub async fn lock_house_properties<const N: usize>(
    tx: &mut Transaction<'_, Postgres>,
    world: crate::foundation::WorldId,
    mut houses: [&str; N],
) -> Result<(), SpellItemError> {
    // All requests share this World. Lock House keys in one order even when
    // caster/target roles are reversed, and lock a shared House only once.
    // Match the Guild -> property ordering of House Management, including
    // kicks spanning two properties. The resolver rechecks the current grant.
    sqlx::query(
        "SELECT g.guild_id FROM game_guilds g
         JOIN game_house_properties p ON p.owner_guild_id=g.guild_id
         WHERE p.world_id=encode($1,'hex')::uuid AND p.house_key=ANY($2)
         ORDER BY g.guild_id FOR SHARE OF g",
    )
    .bind(world.as_bytes().as_slice())
    .bind(houses.as_slice())
    .fetch_all(&mut **tx)
    .await?;
    houses.sort_unstable();
    let mut previous = None;
    for house in houses {
        if previous == Some(house) {
            continue;
        }
        previous = Some(house);
        // The runtime cannot UPDATE the ownership anchor, even for a row lock.
        // Lock the canonical property through its existing bounded definer port.
        // Ownership's deferred anchor check requires this property to agree, so
        // this fences ownership changes and serializes even absent ACL lists.
        sqlx::query("SELECT house_key FROM game_house_property_lock(encode($1,'hex')::uuid,$2)")
            .bind(world.as_bytes().as_slice())
            .bind(house)
            .fetch_optional(&mut **tx)
            .await?
            .ok_or(SpellItemError::Rejected("House ownership unavailable"))?;
    }
    Ok(())
}

async fn read_house_access(
    tx: &mut Transaction<'_, Postgres>,
    world: crate::foundation::WorldId,
    house: &str,
    character: [u8; 16],
) -> Result<(u64, HouseAccess), SpellItemError> {
    let row = sqlx::query(
        "SELECT ownership_revision::text FROM game_house_ownership
         WHERE world_id=encode($1,'hex')::uuid AND house_key=$2",
    )
    .bind(world.as_bytes().as_slice())
    .bind(house)
    .fetch_optional(&mut **tx)
    .await?
    .ok_or(SpellItemError::Rejected("House ownership unavailable"))?;
    let ownership = number(&row, "ownership_revision")?;
    // Only the canonical resolver distinguishes a guild-owned property
    // from a vacant one and qualifies the character's live rank.
    let role: Option<String> = sqlx::query_scalar(
        "SELECT role FROM game_house_access(encode($1,'hex')::uuid,$2,encode($3,'hex')::uuid)
         WHERE NOT content_fenced",
    )
    .bind(world.as_bytes().as_slice())
    .bind(house)
    .bind(character.as_slice())
    .fetch_optional(&mut **tx)
    .await?;
    let access = match role.as_deref() {
        Some("OWNER") => HouseAccess::Owner,
        Some("SUBOWNER") => HouseAccess::Subowner,
        Some("GUEST") => HouseAccess::Guest,
        _ => HouseAccess::NotInvited,
    };
    Ok((ownership, access))
}

fn management_list<P: HousePresenceProof + ?Sized>(
    list: HouseList,
    presence: Option<&P>,
) -> Result<HouseManagementList, SpellItemError> {
    match list {
        HouseList::Guest => Ok(HouseManagementList::Guest),
        HouseList::Subowner => Ok(HouseManagementList::Subowner),
        HouseList::Door(id) => {
            let rejected = SpellItemError::Rejected("unqualified House door");
            let cell = presence
                .and_then(|proof| proof.targeted_door_cell(id))
                .ok_or(rejected)?;
            Ok(HouseManagementList::Door {
                x: cell
                    .x
                    .try_into()
                    .map_err(|_| SpellItemError::Rejected("House door x"))?,
                y: cell
                    .y
                    .try_into()
                    .map_err(|_| SpellItemError::Rejected("House door y"))?,
                floor: cell
                    .z
                    .try_into()
                    .map_err(|_| SpellItemError::Rejected("House door floor"))?,
            })
        }
    }
}

async fn acl_revision(
    tx: &mut Transaction<'_, Postgres>,
    world: crate::foundation::WorldId,
    house: &str,
) -> Result<u64, SpellItemError> {
    let row = sqlx::query(
        "SELECT acl_revision::text FROM game_house_properties WHERE world_id=encode($1,'hex')::uuid AND house_key=$2",
    ).bind(world.as_bytes().as_slice()).bind(house).fetch_one(&mut **tx).await?;
    number(&row, "acl_revision")
}

fn check_presence(
    authority: &SpellItemAuthority,
    presence: &(impl HousePresenceProof + ?Sized),
) -> Result<(), SpellItemError> {
    if presence.world() != authority.runtime_scope().world_id()
        || presence.actor_session() != authority.game_session_id()
        || presence.scope_generation() != authority.scope_generation()
        || presence.content_digest() != authority.compatible_content_digest()
    {
        return Err(SpellItemError::Rejected("current House presence mismatch"));
    }
    Ok(())
}
pub async fn open_editor_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    presence: &(impl HousePresenceProof + ?Sized),
    list: HouseList,
) -> Result<HouseEditor, SpellItemError> {
    check_transaction(tx, authority).await?;
    check_presence(authority, presence)?;
    let managed = management_list(list, Some(presence))?;
    open_editor_for_property(tx, authority, presence.house_key(), list, managed, None).await
}

/// GUI management of an actual allocated property need not manufacture physical
/// interior presence. Door editors still need the qualified placement proof.
pub async fn open_house_gui_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    house: &str,
    list: HouseList,
) -> Result<HouseEditor, SpellItemError> {
    check_transaction(tx, authority).await?;
    if matches!(list, HouseList::Door(_)) {
        return Err(SpellItemError::Rejected(
            "Door GUI requires qualified House placement",
        ));
    }
    let managed = management_list::<dyn HousePresenceProof>(list, None)?;
    open_editor_for_property(tx, authority, house, list, managed, None).await
}
pub async fn restage_editor_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    presence: &(impl HousePresenceProof + ?Sized),
    list: HouseList,
    editor: [u8; 16],
) -> Result<HouseEditor, SpellItemError> {
    check_transaction(tx, authority).await?;
    check_presence(authority, presence)?;
    if editor[6] >> 4 != 7 || editor[8] & 0xc0 != 0x80 {
        return Err(SpellItemError::Rejected("editor UUID"));
    }
    let managed = management_list(list, Some(presence))?;
    open_editor_for_property(
        tx,
        authority,
        presence.house_key(),
        list,
        managed,
        Some(editor),
    )
    .await
}
async fn open_editor_for_property(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    house: &str,
    list: HouseList,
    managed: HouseManagementList,
    expected_editor: Option<[u8; 16]>,
) -> Result<HouseEditor, SpellItemError> {
    let (ownership, access) = owner_access(tx, authority, house).await?;
    if !permission(access, list) {
        return Err(SpellItemError::Rejected("House ACL edit denied"));
    }
    let world = authority.runtime_scope().world_id();
    let id = list_id(list)?;
    let key = managed
        .key()
        .ok_or(SpellItemError::Rejected("House list key"))?;
    let revision = acl_revision(tx, world, house).await?;
    let rows = sqlx::query(
        "SELECT uuid_send(e.character_id) AS member,r.name,r.name_key
         FROM game_house_acl_entries e
         LEFT JOIN game_character_roots r USING (world_id,character_id)
         WHERE e.world_id=encode($1,'hex')::uuid AND e.house_key=$2 AND e.list_key=$3
         ORDER BY e.character_id LIMIT $4",
    )
    .bind(world.as_bytes().as_slice())
    .bind(house)
    .bind(&key)
    .bind(HOUSE_ACL_MEMBERS_MAX as i64 + 1)
    .fetch_all(&mut **tx)
    .await?;
    if rows.len() > HOUSE_ACL_MEMBERS_MAX {
        return Err(SpellItemError::Rejected("House list bound"));
    }
    let mut members = Vec::with_capacity(rows.len());
    let mut text = String::new();
    for row in rows {
        let raw: String =
            row.try_get::<Option<String>, _>("name")?
                .ok_or(SpellItemError::Rejected(
                    "stored House member identity unavailable",
                ))?;
        let name = crate::domain::character_name::CharacterName::parse(&raw)
            .map_err(|_| SpellItemError::Rejected("stored House member name"))?;
        if name.comparison_key() != row.try_get::<&str, _>("name_key")? {
            return Err(SpellItemError::Rejected("stored House name binding"));
        }
        let member: [u8; 16] = row
            .try_get::<Vec<u8>, _>("member")?
            .try_into()
            .map_err(|_| SpellItemError::Rejected("stored House member"))?;
        crate::domain::CharacterId::from_bytes(member)
            .map_err(|_| SpellItemError::Rejected("stored House member"))?;
        members.push(member);
        text.push_str(&raw);
        text.push('\n');
    }
    let command = authority.command();
    let character = authority.character_id_bytes();
    let editor:Vec<u8>=sqlx::query_scalar("INSERT INTO game_house_editors(editor_id,world_id,house_key,list_id,character_id,game_session_id,opening_command_id,ownership_revision,acl_revision,scope_generation,content_digest,expires_at,management_list_key) VALUES(CASE WHEN $11::bytea IS NULL THEN game_character_uuid_v7() ELSE encode($11,'hex')::uuid END,encode($1,'hex')::uuid,$2,$3,encode($4,'hex')::uuid,encode($5,'hex')::uuid,$6::text::numeric(20,0),$7::text::numeric(20,0),$8::text::numeric(20,0),$9::text::numeric(20,0),$10,statement_timestamp()+interval '10 minutes',$12) RETURNING uuid_send(editor_id)")
        .bind(world.as_bytes().as_slice()).bind(house).bind(id).bind(character.as_slice()).bind(command.game_session_id().as_bytes().as_slice()).bind(command.command_id().get().to_string()).bind(ownership.to_string()).bind(revision.to_string()).bind(authority.scope_generation().to_string()).bind(authority.compatible_content_digest().as_slice()).bind(expected_editor.map(|e|e.to_vec())).bind(key).fetch_one(&mut **tx).await?;
    Ok(HouseEditor {
        editor_id: editor
            .try_into()
            .map_err(|_| SpellItemError::Rejected("stored editor identity"))?,
        house_key: house.into(),
        list,
        ownership_revision: ownership,
        acl_revision: revision,
        allow_everyone: false,
        members,
        text,
    })
}
/// Resolve explicit native names in the owning World.
async fn resolve_list(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    text: &str,
) -> Result<Vec<[u8; 16]>, SpellItemError> {
    let mut members = BTreeSet::new();
    let lines = list_lines(text).map_err(SpellItemError::Rejected)?;
    for line in lines {
        let name = match parse_list_line(line).map_err(SpellItemError::Rejected)? {
            HouseListLine::Ignore => continue,
            HouseListLine::Everyone => {
                return Err(SpellItemError::Rejected(
                    "House wildcard grants unavailable",
                ));
            }
            HouseListLine::Member(name) => name,
        };
        let id:Option<Vec<u8>>=sqlx::query_scalar("SELECT uuid_send(character_id) FROM game_character_roots WHERE world_id=encode($1,'hex')::uuid AND name_key=$2 AND lifecycle=1")
            .bind(authority.runtime_scope().world_id().as_bytes().as_slice()).bind(name.comparison_key()).fetch_optional(&mut **tx).await?;
        if let Some(id) = id {
            let id: [u8; 16] = id
                .try_into()
                .map_err(|_| SpellItemError::Rejected("stored House member"))?;
            members.insert(id);
        }
    }
    Ok(members.into_iter().collect())
}
#[allow(
    dead_code,
    reason = "the spell editor save command has no production ingress"
)]
pub async fn save_editor_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    editor: [u8; 16],
    text: &str,
) -> Result<(String, HouseList, u64), SpellItemError> {
    check_transaction(tx, authority).await?;
    let world = authority.runtime_scope().world_id();
    // Discover the immutable binding without retaining an editor lock. Release
    // takes property -> editors, so saves must use that same order and then
    // revalidate the token under its row lock (it may have been deleted).
    let house: String = sqlx::query_scalar("SELECT house_key FROM game_house_editors WHERE editor_id=encode($1,'hex')::uuid AND character_id=encode($2,'hex')::uuid AND game_session_id=encode($3,'hex')::uuid AND world_id=encode($4,'hex')::uuid AND NOT consumed AND expires_at>statement_timestamp()")
        .bind(editor.as_slice()).bind(authority.character_id_bytes().as_slice()).bind(authority.game_session_id().as_bytes().as_slice()).bind(world.as_bytes().as_slice()).fetch_optional(&mut **tx).await?.ok_or(SpellItemError::Rejected("House editor/session expired"))?;
    house_management::lock_management_command(tx, authority.command())
        .await
        .map_err(management_error)?;
    lock_house_properties(tx, world, [house.as_str()]).await?;
    let row=sqlx::query("SELECT list_id,ownership_revision::text,acl_revision::text,scope_generation::text,content_digest,management_list_key FROM game_house_editors WHERE editor_id=encode($1,'hex')::uuid AND character_id=encode($2,'hex')::uuid AND game_session_id=encode($3,'hex')::uuid AND world_id=encode($4,'hex')::uuid AND house_key=$5 AND NOT consumed AND expires_at>statement_timestamp() FOR UPDATE")
        .bind(editor.as_slice()).bind(authority.character_id_bytes().as_slice()).bind(authority.game_session_id().as_bytes().as_slice()).bind(world.as_bytes().as_slice()).bind(&house).fetch_optional(&mut **tx).await?.ok_or(SpellItemError::Rejected("House editor/session expired"))?;
    if number(&row, "scope_generation")? != authority.scope_generation()
        || row.try_get::<Vec<u8>, _>("content_digest")? != authority.compatible_content_digest()
    {
        return Err(SpellItemError::Rejected("stale House editor generation"));
    }
    let id: i64 = row.try_get("list_id")?;
    let list = match id {
        -1 => HouseList::Guest,
        -2 => HouseList::Subowner,
        id if id > 0 => HouseList::Door(
            u32::try_from(id).map_err(|_| SpellItemError::Rejected("stored House door"))?,
        ),
        _ => return Err(SpellItemError::Rejected("stored House list")),
    };
    let (ownership, access) =
        read_house_access(tx, world, &house, authority.character_id_bytes()).await?;
    if ownership != number(&row, "ownership_revision")? || !permission(access, list) {
        return Err(SpellItemError::Rejected(
            "House access changed after editor opening",
        ));
    }
    let revision = acl_revision(tx, world, &house).await?;
    if revision != number(&row, "acl_revision")? {
        return Err(SpellItemError::Rejected("stale House ACL revision"));
    }
    let key: Option<String> = row.try_get("management_list_key")?;
    let managed = match (list, key.as_deref()) {
        (HouseList::Guest, Some("guest")) => Some(HouseManagementList::Guest),
        (HouseList::Subowner, Some("subowner")) => Some(HouseManagementList::Subowner),
        (HouseList::Door(_), Some(key)) => decode_door_list(key),
        _ => None,
    }
    .ok_or(SpellItemError::Rejected("stale House editor list binding"))?;
    let fence = CurrentCharacterItemFence {
        character_id: crate::domain::CharacterId::from_bytes(authority.character_id_bytes())
            .map_err(|_| SpellItemError::Rejected("House editor CharacterId"))?,
        game_session_id: authority.game_session_id(),
        connection_generation: authority.connection_generation(),
        character_lease_generation: authority.character_lease_generation(),
        runtime_scope: authority.runtime_scope(),
        scope_ownership_generation: crate::foundation::ScopeOwnershipGeneration::new(
            authority.scope_generation(),
        )
        .map_err(|_| SpellItemError::Rejected("House editor scope generation"))?,
    };
    let request = HouseManagementRequest {
        house: HouseId::new(world, &house).ok_or(SpellItemError::Rejected("House key"))?,
        command: authority.command(),
        action: HouseManagementAction::ReplaceAcl {
            names: Vec::new(),
                ordered: false,
            list: managed,
            expected_revision: revision,
            members: resolve_list(tx, authority, text).await?,
            guild_selectors: None,
        },
        content_digest: authority.compatible_content_digest(),
    };
    let next = house_management::apply(tx, &fence, &request)
        .await
        .map_err(management_error)?;
    sqlx::query(
        "UPDATE game_house_editors SET consumed=TRUE WHERE editor_id=encode($1,'hex')::uuid",
    )
    .bind(editor.as_slice())
    .execute(&mut **tx)
    .await?;
    check_transaction(tx, authority).await?;
    Ok((house, list, next))
}

fn decode_door_list(key: &str) -> Option<HouseManagementList> {
    let (x, rest) = key.strip_prefix("door:")?.split_once(':')?;
    let (y, floor) = rest.split_once(':')?;
    let list = HouseManagementList::Door {
        x: x.parse().ok()?,
        y: y.parse().ok()?,
        floor: floor.parse().ok()?,
    };
    (list.key().as_deref() == Some(key)).then_some(list)
}

fn management_error(error: HouseManagementError) -> SpellItemError {
    match error {
        HouseManagementError::Unavailable(error) => SpellItemError::Durability(error),
        _ => SpellItemError::Rejected("House ACL save denied"),
    }
}
