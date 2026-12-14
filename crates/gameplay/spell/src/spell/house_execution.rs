//! Aleta and GUI use the actual qualified map's physical House membership and
//! the same durable World-global ACL. Catalogue ids or detached plan booleans
//! cannot manufacture a current House presence.
use super::native::CompiledNativeSpell;
use super::native_house_movement::HouseList;
use crate::content::{LogicalCell, QualifiedHousePlacement, QualifiedNativeEntryRoom};
use crate::durability::house_spell_acl::{HouseEditor, open_editor_in_transaction};
use crate::durability::spell_item_transaction::{
    SpellItemAuthority, SpellItemError, check_transaction,
};
use crate::foundation::{
    ChannelRuntimeV1, ExactActorRef, GameSessionId, MovementFacing, MovementPositionSnapshot,
};
use sqlx::{Postgres, Transaction};
#[derive(Debug)]
pub enum Error {
    Authority,
    PlacementUnknown,
    NotInHouse,
    InvalidProfile,
    FacingUnknown,
    NoDoor,
    PrivilegeUnavailable,
    Storage(SpellItemError),
}
#[derive(Debug)]
pub struct CurrentHousePresence<'owner> {
    house: &'owner QualifiedHousePlacement,
    runtime: &'owner ChannelRuntimeV1,
    session: GameSessionId,
    current: MovementPositionSnapshot,
}
impl CurrentHousePresence<'_> {
    pub fn world(&self) -> crate::foundation::WorldId {
        self.runtime.binding().world_id()
    }
    pub fn actor_session(&self) -> GameSessionId {
        self.session
    }
    pub fn scope_generation(&self) -> u64 {
        self.runtime.binding().scope_generation().get()
    }
    pub fn content_digest(&self) -> [u8; 32] {
        self.runtime.content_pin().server_artifact_digest()
    }
    pub fn house_key(&self) -> &str {
        &self.house.house().key
    }
    pub fn has_door(&self, id: u32) -> bool {
        self.house.has_door(id)
    }
    /// Source door IDs are presented to the client; coordinates identify
    /// the particular door in the management ACL.
    fn targeted_door(&self) -> Result<(LogicalCell, u32), Error> {
        let position = self.current.position();
        let (dx, dy) = match self.current.facing().ok_or(Error::FacingUnknown)? {
            MovementFacing::North => (0, -1),
            MovementFacing::East => (1, 0),
            MovementFacing::South => (0, 1),
            MovementFacing::West => (-1, 0),
        };
        let forward = LogicalCell {
            x: position.x.checked_add(dx).ok_or(Error::Authority)?,
            y: position.y.checked_add(dy).ok_or(Error::Authority)?,
            z: i32::from(position.floor),
        };
        let current = LogicalCell {
            x: position.x,
            y: position.y,
            z: i32::from(position.floor),
        };
        [forward, current]
            .into_iter()
            .find_map(|cell| self.house.door_at(cell).map(|id| (cell, id)))
            .ok_or(Error::NoDoor)
    }
    pub fn current_position(&self) -> MovementPositionSnapshot {
        self.current
    }
    pub fn entry(&self) -> LogicalCell {
        self.house.entry()
    }
    /// Canonical reservation cell for either physical half of an authored bed.
    pub fn bed_head_at(&self, cell: LogicalCell) -> Option<LogicalCell> {
        self.house.bed_head_at(cell)
    }
}
impl crate::durability::spell_house_abi::house_presence_seal::Sealed for CurrentHousePresence<'_> {}
impl crate::durability::spell_house_abi::HousePresenceProof for CurrentHousePresence<'_> {
    fn world(&self) -> crate::foundation::WorldId {
        CurrentHousePresence::world(self)
    }
    fn actor_session(&self) -> GameSessionId {
        CurrentHousePresence::actor_session(self)
    }
    fn scope_generation(&self) -> u64 {
        CurrentHousePresence::scope_generation(self)
    }
    fn content_digest(&self) -> [u8; 32] {
        CurrentHousePresence::content_digest(self)
    }
    fn house_key(&self) -> &str {
        CurrentHousePresence::house_key(self)
    }
    fn has_door(&self, id: u32) -> bool {
        CurrentHousePresence::has_door(self, id)
    }
    fn targeted_door_cell(&self, id: u32) -> Option<LogicalCell> {
        let (cell, targeted_id) = self.targeted_door().ok()?;
        (targeted_id == id).then_some(cell)
    }
}
pub fn current_house_presence<'owner>(
    room: &'owner QualifiedNativeEntryRoom,
    runtime: &'owner ChannelRuntimeV1,
    session: GameSessionId,
    actor: ExactActorRef,
    expected: MovementPositionSnapshot,
) -> Result<CurrentHousePresence<'owner>, Error> {
    let pin = runtime.content_pin();
    let cells = room.movement_cells();
    if cells.scope().world_id != runtime.binding().world_id()
        || room.compiled().server_digest() != pin.server_artifact_digest()
        || cells.scope().generation_digest != pin.server_artifact_digest()
        || room.frame_binding().digest() != pin.frame_binding_digest()
        || room.map_revision_digest() != pin.map_revision_digest()
        || expected.context() != runtime.pinned_movement_context()
        || runtime
            .positioned_player_for_session(session)
            .map_err(|_| Error::Authority)?
            != Some((actor, expected))
    {
        return Err(Error::Authority);
    }
    let p = expected.position();
    let cell = LogicalCell {
        x: p.x,
        y: p.y,
        z: i32::from(p.floor),
    };
    let house = cells
        .house_tiles()
        .house_at(cells.scope(), cell)
        .map_err(|_| Error::PlacementUnknown)?
        .ok_or(Error::NotInHouse)?;
    // The qualified placement is part of the content-pinned physical runtime and the
    // actor/session lookup above proves current occupancy. House identity itself is
    // World-global (the placement contains no Channel component); durable writers still
    // independently fence the World-global House assignment and ACL at commit.
    Ok(CurrentHousePresence {
        house,
        runtime,
        session,
        current: expected,
    })
}
/// Native House editor view replaces the legacy numeric house/window id. The
/// matching one-use editor token and current session are checked again on save.
#[allow(clippy::too_many_arguments)]
pub async fn open_aleta_editor_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    room: &QualifiedNativeEntryRoom,
    runtime: &ChannelRuntimeV1,
    spell: &CompiledNativeSpell,
    actor: ExactActorRef,
    expected: MovementPositionSnapshot,
) -> Result<HouseEditor, Error> {
    check_transaction(tx, authority)
        .await
        .map_err(Error::Storage)?;
    let behavior = &spell.spell()["execution"]["native_behavior"];
    if behavior["key"].as_str() != Some("house_access")
        || behavior["parameters"]["action"].as_str() != Some("edit_list")
    {
        return Err(Error::InvalidProfile);
    }
    let presence =
        current_house_presence(room, runtime, authority.game_session_id(), actor, expected)?;
    let list = match behavior["parameters"]["list"].as_str() {
        Some("guest") => HouseList::Guest,
        Some("subowner") => HouseList::Subowner,
        Some("door") => HouseList::Door(presence.targeted_door()?.1),
        _ => return Err(Error::InvalidProfile),
    };
    open_editor_in_transaction(tx, authority, &presence, list)
        .await
        .map_err(Error::Storage)
}

/// Constructor is private to the actual DB/admission/map resolver below. Its
/// coordinates come from the target's current authored House, never a Move plan.
pub struct HouseKickAuthorization {
    actor: ExactActorRef,
    expected: MovementPositionSnapshot,
    destination: crate::foundation::MovementLocalPosition,
}
impl HouseKickAuthorization {
    pub(super) fn parts(
        &self,
    ) -> (
        ExactActorRef,
        MovementPositionSnapshot,
        crate::foundation::MovementLocalPosition,
    ) {
        (self.actor, self.expected, self.destination)
    }
}
#[allow(clippy::too_many_arguments)]
pub async fn authorize_aleta_kick_in_transaction(
    tx: &mut Transaction<'_, Postgres>,
    authority: &SpellItemAuthority,
    admissions: &crate::durability::fresh_admission::FreshAdmissionStore,
    room: &QualifiedNativeEntryRoom,
    runtime: &ChannelRuntimeV1,
    spell: &CompiledNativeSpell,
    actor: ExactActorRef,
    expected: MovementPositionSnapshot,
    name: &str,
) -> Result<HouseKickAuthorization, Error> {
    use super::native_house_movement::HouseAccess;
    use crate::durability::house_spell_acl::house_access_for_characters;
    use sqlx::Row;
    check_transaction(tx, authority)
        .await
        .map_err(Error::Storage)?;
    let behavior = &spell.spell()["execution"]["native_behavior"];
    if behavior["key"].as_str() != Some("house_access")
        || behavior["parameters"]["action"].as_str() != Some("kick")
        || name.is_empty()
        || name.len() > 29
    {
        return Err(Error::InvalidProfile);
    }
    let caster =
        current_house_presence(room, runtime, authority.game_session_id(), actor, expected)?;
    if authority.runtime_scope().world_id() != caster.world()
        || authority.scope_generation() != caster.scope_generation()
        || authority.compatible_content_digest() != caster.content_digest()
    {
        return Err(Error::Authority);
    }
    // Source Player(name) falls back to the caster when an exact online name is
    // absent. The ordinary native naming-policy namespace is the sole name owner.
    let candidate = if let Ok(parsed) = crate::domain::character_name::CharacterName::parse(name) {
        sqlx::query("SELECT uuid_send(r.character_id) AS character,uuid_send(s.game_session_id) AS session FROM game_character_roots r JOIN game_durability_admission_character_guards g USING(character_id) JOIN game_durability_reconnect_sessions s ON s.game_session_id=g.holder_game_session_id WHERE r.world_id=encode($1,'hex')::uuid AND r.lifecycle=1 AND r.name_key=$2 AND g.eligible AND g.world_id=r.world_id AND s.character_id=r.character_id AND s.world_id=r.world_id AND s.session_state=2 AND s.current_transport_ref IS NOT NULL AND s.control_loss_epoch IS NULL FOR SHARE OF r,g,s")
            .bind(caster.world().as_bytes().as_slice()).bind(parsed.comparison_key()).fetch_optional(&mut **tx).await.map_err(SpellItemError::from).map_err(Error::Storage)?
    } else {
        None
    };
    let mut target_actor = actor;
    let mut target_snapshot = expected;
    let mut target_character = authority.character_id_bytes();
    let mut target_session = authority.game_session_id();
    if let Some(row) = candidate {
        let character: Vec<u8> = row
            .try_get("character")
            .map_err(SpellItemError::from)
            .map_err(Error::Storage)?;
        let session: Vec<u8> = row
            .try_get("session")
            .map_err(SpellItemError::from)
            .map_err(Error::Storage)?;
        target_character = character.try_into().map_err(|_| Error::Authority)?;
        target_session = GameSessionId::decode(&session).map_err(|_| Error::Authority)?;
        let current = admissions
            .current_session_in_transaction(tx, target_session)
            .await
            .map_err(|_| Error::Authority)?;
        if current.session_state() != crate::foundation::GameSessionState::Active
            || current.current_transport().is_none()
            || current.current_control_loss_epoch().is_some()
            || current.current_character_lease().character_id().as_bytes() != &target_character
            || current.current_runtime_scope() != authority.runtime_scope()
            || current.current_scope_generation().get() != authority.scope_generation()
        {
            return Err(Error::Authority);
        }
        let (target, snapshot) = runtime
            .positioned_player_for_session(target_session)
            .map_err(|_| Error::Authority)?
            .ok_or(Error::Authority)?;
        target_actor = target;
        target_snapshot = snapshot;
    }
    let target =
        current_house_presence(room, runtime, target_session, target_actor, target_snapshot)?;
    if target_actor != actor {
        let [
            (_, caster_own_access),
            (_, caster_target_access),
            (_, target_access),
        ] = house_access_for_characters(
            tx,
            caster.world(),
            [
                (caster.house_key(), authority.character_id_bytes()),
                (target.house_key(), authority.character_id_bytes()),
                (target.house_key(), target_character),
            ],
        )
        .await
        .map_err(Error::Storage)?;
        if caster_own_access < HouseAccess::Subowner {
            return Err(Error::Authority);
        }
        if caster_target_access < target_access {
            return Err(Error::Authority);
        }
        let group = crate::durability::spell_familiar_group::read_current_group_in_transaction(
            tx,
            authority,
            admissions,
            target_session,
        )
        .await
        .map_err(Error::Storage)?;
        match group.flag("canedithouses") {
            Some(false) => (),
            Some(true) => return Err(Error::Authority),
            None => return Err(Error::PrivilegeUnavailable),
        }
    }
    let entry = target.entry();
    let destination = crate::foundation::MovementLocalPosition {
        x: entry.x,
        y: entry.y,
        floor: i16::try_from(entry.z).map_err(|_| Error::Authority)?,
    };
    check_transaction(tx, authority)
        .await
        .map_err(Error::Storage)?;
    Ok(HouseKickAuthorization {
        actor: target_actor,
        expected: target_snapshot,
        destination,
    })
}
