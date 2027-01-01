//! W18: fenced house-podium display writes and reads (migration 0561).
//!
//! Runtime writes the 0339 storage only through `game_house_podium_set_fenced` and reads it
//! through `game_house_podium_load_observed`, which recheck the current named-House session,
//! scope and node-holder fence; this module adds the node-incarnation proof in the same
//! transaction and, for an outfit or mount, the Character's ownership of it.
use super::character_appearance::cosmetic_owned_for_sex;
use super::character_authority::{ReconciledCharacterAuthority, assert_recovery_fence};
use super::command_replay::{ReceiptKey, encode_receipt_fence};
use super::db::{begin_semantic_transaction, commit_semantic_transaction};
use super::house_scope_handoff::HouseId;
use super::item_transfer::CurrentCharacterItemFence;
use super::runtime_scope_assignment::{
    NodeIncarnationProof, observe_current_incarnation, prove_current_incarnation,
};
use super::{DurabilityError, DurabilityRoot};
use crate::domain::appearance::{AppearanceContent, EarnedCosmetic, Sex};
use crate::durability::db::commit_semantic_read;
use oteryn_gameplay_housing::house_podium::{
    Display, DisplayKind, PodiumContent, PodiumKind, Refusal, admit_kind,
};
use oteryn_protocol_oteryn::house_podium::{DisplayFlags, OutfitSex, RenownAppearance};
use sqlx::Row;

/// Displays per House read in one bounded query (0339 `LIMIT 2000`).
pub const HOUSE_PODIUM_DISPLAYS_MAX: usize = 2000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HousePodiumDisplay {
    pub item_instance_id: [u8; 16],
    pub podium_kind: u8,
    pub display_kind: u8,
    pub display_key: String,
    pub direction: u8,
    pub revision: u64,
    /// Capability 489 visibility flags; a display stored without them shows every part.
    pub flags: DisplayFlags,
    pub renown: Option<RenownAppearance>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HousePodiumSet {
    pub item_instance_id: [u8; 16],
    pub expected_revision: u64,
    pub display_kind: u8,
    pub display_key: String,
    pub direction: u8,
}

#[derive(Debug, Clone, Default)]
pub struct HousePodiumDisplayOptions {
    pub flags: Option<DisplayFlags>,
    pub renown: Option<RenownAppearance>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HousePodiumRefusal {
    StaleSession,
    NoAccess,
    NotHouseItem,
    WrongItem,
    WrongDisplay,
    UnknownContent,
    NotOwned,
    Changed,
    InvalidInput,
}

impl HousePodiumRefusal {
    fn of(error: &sqlx::Error) -> Option<Self> {
        Some(match error.as_database_error()?.message() {
            "PODIUM_STALE_SESSION" => Self::StaleSession,
            "PODIUM_NO_ACCESS" => Self::NoAccess,
            "PODIUM_NOT_HOUSE_ITEM" => Self::NotHouseItem,
            "PODIUM_WRONG_ITEM" => Self::WrongItem,
            "PODIUM_WRONG_DISPLAY" => Self::WrongDisplay,
            "PODIUM_CHANGED" => Self::Changed,
            "PODIUM_INVALID_INPUT" => Self::InvalidInput,
            _ => return None,
        })
    }
}

macro_rules! fence_args {
    () => {
        "encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3::text::numeric,$4::text::numeric,\
         $5::text::numeric,encode($6,'hex')::uuid,$7::text::numeric,encode($8,'hex')::uuid,$9"
    };
}
const SET: &str = concat!(
    "SELECT game_house_podium_set_fenced(",
    fence_args!(),
    ",encode($10,'hex')::uuid,$11::smallint,$12,$13::jsonb,$14::text::numeric)::text"
);
const SET_RECEIPTED: &str = concat!(
    "SELECT game_house_podium_set_receipted(",
    fence_args!(),
    ",encode($10,'hex')::uuid,$11::smallint,$12,$13::jsonb,$14::text::numeric,+     $15::text::numeric,$16,$17)"
);
const KIND: &str = concat!(
    "SELECT game_house_podium_kind_fenced(",
    fence_args!(),
    ",encode($10,'hex')::uuid)"
);
const TARGET: &str = concat!(
    "SELECT game_house_podium_target_observed(",
    fence_args!(),
    ",encode($10,'hex')::uuid)"
);
const SESSION: &str = concat!("SELECT game_house_session_observed(", fence_args!(), ")");
const LOAD: &str = concat!(
    "SELECT * FROM game_house_podium_load_observed(",
    fence_args!(),
    ")"
);

fn fenced(
    sql: &'static str,
    node: &NodeIncarnationProof,
    fence: &CurrentCharacterItemFence,
    house: &HouseId,
) -> sqlx::query::Query<'static, sqlx::Postgres, sqlx::postgres::PgArguments> {
    let fact = node.fact();
    sqlx::query(sql)
        .bind(fence.game_session_id.as_bytes().to_vec())
        .bind(fence.character_id.as_bytes().to_vec())
        .bind(fence.connection_generation.get().to_string())
        .bind(fence.character_lease_generation.to_string())
        .bind(fence.scope_ownership_generation.get().to_string())
        .bind(fact.node_id().as_bytes().to_vec())
        .bind(fact.registration_revision().to_string())
        .bind(house.world_id().as_bytes().to_vec())
        .bind(house.house_key().to_owned())
}

/// Whether this node still holds the House and the session is its current one, for a look.
async fn observe_house_session(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    node: &NodeIncarnationProof,
    fence: &CurrentCharacterItemFence,
    house: &HouseId,
) -> Result<bool, DurabilityError> {
    Ok(observe_current_incarnation(tx, node).await?
        && fenced(SESSION, node, fence, house)
            .fetch_one(&mut **tx)
            .await?
            .try_get::<bool, _>(0)?)
}

fn decode(row: &sqlx::postgres::PgRow) -> Result<HousePodiumDisplay, DurabilityError> {
    let invalid = || DurabilityError::InvalidStoredState;
    let item: Vec<u8> = row.try_get("item_instance_id")?;
    let variant: serde_json::Value = row.try_get("display_variant")?;
    let direction = match variant.get("direction") {
        None => 0,
        Some(value) => u8::try_from(value.as_u64().ok_or_else(invalid)?)
            .ok()
            .filter(|d| *d <= 3)
            .ok_or_else(invalid)?,
    };
    let flag = |key: &str| match variant.get(key) {
        None => Ok(true),
        Some(value) => value.as_bool().ok_or_else(invalid),
    };
    let flags = DisplayFlags {
        show_platform: flag("show_platform")?,
        show_outfit: flag("show_outfit")?,
        show_mount: flag("show_mount")?,
    };
    let podium_kind = u8::try_from(row.try_get::<i16, _>("podium_kind")?).map_err(|_| invalid())?;
    let display_kind =
        u8::try_from(row.try_get::<i16, _>("display_kind")?).map_err(|_| invalid())?;
    let renown = variant
        .get("renown")
        .map(|value| {
            let appearance = RenownAppearance {
                outfit_sex: match value.get("outfit_sex") {
                    Some(serde_json::Value::Null) => None,
                    Some(value) if value.as_str() == Some("female") => Some(OutfitSex::Female),
                    Some(value) if value.as_str() == Some("male") => Some(OutfitSex::Male),
                    _ => return Err(invalid()),
                },
                addons: value["addons"]
                    .as_u64()
                    .and_then(|v| u8::try_from(v).ok())
                    .ok_or_else(invalid)?,
                illuminated: value["illuminated"].as_bool().ok_or_else(invalid)?,
                mount_key: match value.get("mount_key") {
                    Some(serde_json::Value::Null) => None,
                    Some(value) => Some(value.as_str().ok_or_else(invalid)?.to_owned()),
                    None => return Err(invalid()),
                },
            };
            if podium_kind != PodiumKind::Renown.ordinal() || !appearance.valid_for(display_kind) {
                return Err(invalid());
            }
            Ok(appearance)
        })
        .transpose()?;
    Ok(HousePodiumDisplay {
        item_instance_id: item.try_into().map_err(|_| invalid())?,
        podium_kind,
        display_kind,
        display_key: row.try_get("display_key")?,
        direction,
        revision: row
            .try_get::<String, _>("revision")?
            .parse()
            .map_err(|_| invalid())?,
        flags,
        renown,
    })
}

/// The visibility of a podium's first display when the set carries no flags: Crystal's
/// new podium shows only its platform (`Item::podiumVisible` defaults). A display stored
/// before capability 489 has no flags and keeps showing every part.
pub const NEW_PODIUM_FLAGS: DisplayFlags = DisplayFlags {
    show_platform: true,
    show_outfit: false,
    show_mount: false,
};

/// The stored display variant: the direction and the visibility flags.
fn variant(direction: u8, flags: DisplayFlags) -> serde_json::Value {
    serde_json::json!({
        "direction": direction,
        "show_platform": flags.show_platform,
        "show_outfit": flags.show_outfit,
        "show_mount": flags.show_mount,
    })
}

impl DurabilityRoot {
    /// Set one podium's display under the current House session fence. The display must
    /// suit the podium and be known to content; an outfit or mount must be one the fenced
    /// Character may wear (Crystal `game.cpp:4692-4699`).
    pub async fn set_house_podium<C>(
        &self,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        house: HouseId,
        request: HousePodiumSet,
        content: C,
    ) -> Result<Result<u64, HousePodiumRefusal>, DurabilityError>
    where
        C: AppearanceContent<String> + PodiumContent + Send + Sync + 'static,
    {
        self.set_house_podium_flagged(node, fence, house, request, None, content)
            .await
    }

    /// [`Self::set_house_podium`] that also stores the capability 489 visibility flags. A
    /// set without flags keeps the podium's stored flags, or gives its first display
    /// [`NEW_PODIUM_FLAGS`].
    pub async fn set_house_podium_flagged<C>(
        &self,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        house: HouseId,
        request: HousePodiumSet,
        flags: Option<DisplayFlags>,
        content: C,
    ) -> Result<Result<u64, HousePodiumRefusal>, DurabilityError>
    where
        C: AppearanceContent<String> + PodiumContent + Send + Sync + 'static,
    {
        self.set_house_podium_variant(
            node,
            fence,
            house,
            request,
            HousePodiumDisplayOptions {
                flags,
                renown: None,
            },
            content,
        )
        .await
    }

    pub async fn set_house_podium_variant<C>(
        &self,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        house: HouseId,
        request: HousePodiumSet,
        options: HousePodiumDisplayOptions,
        content: C,
    ) -> Result<Result<u64, HousePodiumRefusal>, DurabilityError>
    where
        C: AppearanceContent<String> + PodiumContent + Send + Sync + 'static,
    {
        self.set_house_podium_command(node, fence, house, (request, options), content, None)
            .await
    }

    pub async fn set_house_podium_command<C>(
        &self,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        house: HouseId,
        (request, options): (HousePodiumSet, HousePodiumDisplayOptions),
        content: C,
        receipt: Option<ReceiptKey<'_>>,
    ) -> Result<Result<u64, HousePodiumRefusal>, DurabilityError>
    where
        C: AppearanceContent<String> + PodiumContent + Send + Sync + 'static,
    {
        if fence.runtime_scope != house.runtime_scope()?
            || request.direction > 3
            || receipt.is_some_and(|key| {
                key.command.game_session_id() != fence.game_session_id
                    || key.command_type != oteryn_protocol_oteryn::house_podium::COMMAND_SET
            })
            || options.renown.as_ref().is_some_and(|appearance| {
                options.flags.is_none() || !appearance.valid_for(request.display_kind)
            })
        {
            return Ok(Err(HousePodiumRefusal::InvalidInput));
        }
        let receipt = receipt.map(|key| (key.command.command_id(), key.payload.to_vec()));
        let node = node.clone();
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    if !prove_current_incarnation(&mut tx, &node).await? {
                        return Ok(Err(HousePodiumRefusal::StaleSession));
                    }
                    let kind = match fenced(KIND, &node, &fence, &house)
                        .bind(request.item_instance_id.to_vec())
                        .fetch_one(&mut *tx)
                        .await
                    {
                        Ok(row) => row.try_get::<Option<i16>, _>(0)?,
                        Err(error) => {
                            return match HousePodiumRefusal::of(&error) {
                                Some(refusal) => Ok(Err(refusal)),
                                None => Err(error.into()),
                            };
                        }
                    };
                    let Some(kind) = kind
                        .and_then(|kind| u8::try_from(kind).ok())
                        .and_then(PodiumKind::from_ordinal)
                    else {
                        return Ok(Err(HousePodiumRefusal::WrongItem));
                    };
                    let Some(display) = DisplayKind::from_ordinal(request.display_kind) else {
                        return Ok(Err(HousePodiumRefusal::InvalidInput));
                    };
                    let display = Display {
                        kind: display,
                        key: &request.display_key,
                        direction: request.direction,
                    };
                    if let Err(refusal) = admit_kind(kind, display, &content) {
                        return Ok(Err(match refusal {
                            Refusal::WrongItem => HousePodiumRefusal::WrongItem,
                            Refusal::WrongDisplayKind => HousePodiumRefusal::WrongDisplay,
                            Refusal::UnknownContent => HousePodiumRefusal::UnknownContent,
                            Refusal::InvalidVariant => HousePodiumRefusal::InvalidInput,
                        }));
                    }
                    let target = match request.display_kind {
                        1 => Some(EarnedCosmetic::Outfit(&request.display_key)),
                        2 => Some(EarnedCosmetic::Mount(&request.display_key)),
                        _ => None,
                    };
                    // The SET revision check also fences this snapshot against a concurrent edit.
                    let stored = if options.flags.is_none()
                        || (kind == PodiumKind::Renown && options.renown.is_none())
                    {
                        let rows = match fenced(LOAD, &node, &fence, &house)
                            .fetch_all(&mut *tx)
                            .await
                        {
                            Ok(rows) => rows,
                            Err(error) => {
                                return match HousePodiumRefusal::of(&error) {
                                    Some(refusal) => Ok(Err(refusal)),
                                    None => Err(error.into()),
                                };
                            }
                        };
                        if rows.len() > HOUSE_PODIUM_DISPLAYS_MAX {
                            return Err(DurabilityError::InvalidStoredState);
                        }
                        let mut stored = None;
                        for row in &rows {
                            let item: Vec<u8> = row.try_get("item_instance_id")?;
                            if item == request.item_instance_id {
                                stored = Some(decode(row)?);
                                break;
                            }
                        }
                        stored
                    } else {
                        None
                    };
                    // Older clients can rotate the same display without rewriting appearance fields.
                    // A different primary display has its own outfit and addon selection.
                    let renown = options.renown.as_ref().or_else(|| {
                        stored.as_ref()
                            .filter(|row| row.display_kind == request.display_kind
                                && row.display_key == request.display_key)
                            .and_then(|row| row.renown.as_ref())
                    });
                    let sex = renown.and_then(|appearance| appearance.outfit_sex).map(|sex| match sex {
                        OutfitSex::Female => Sex::Female,
                        OutfitSex::Male => Sex::Male,
                    });
                    if let Some(target) = target
                        && !cosmetic_owned_for_sex(&mut tx, fence.character_id, &content, target, sex).await?
                    {
                        return Ok(Err(HousePodiumRefusal::NotOwned));
                    }
                    if let Some(appearance) = renown {
                        if kind != PodiumKind::Renown {
                            return Ok(Err(HousePodiumRefusal::WrongDisplay));
                        }
                        if let Some(mount) = appearance.mount_key.as_ref() {
                            if !content.has_mount(mount) {
                                return Ok(Err(HousePodiumRefusal::UnknownContent));
                            }
                            if !cosmetic_owned_for_sex(
                                &mut tx, fence.character_id, &content, EarnedCosmetic::Mount(mount), None,
                            ).await? {
                                return Ok(Err(HousePodiumRefusal::NotOwned));
                            }
                        }
                        for addon in [1, 2] {
                            if appearance.addons & (1 << (addon - 1)) != 0
                                && !cosmetic_owned_for_sex(
                                    &mut tx, fence.character_id, &content,
                                    EarnedCosmetic::Addon(&request.display_key, addon), sex,
                                ).await?
                            {
                                return Ok(Err(HousePodiumRefusal::NotOwned));
                            }
                        }
                    }
                    if display.kind == DisplayKind::Creature {
                        let boss = kind == PodiumKind::Vigour;
                        let Some(threshold) = content.creature_kill_threshold(&request.display_key, boss) else {
                            return Ok(Err(HousePodiumRefusal::UnknownContent));
                        };
                        let sql = if boss {
                            "SELECT kill_count FROM game_character_bosstiary_progress WHERE character_id=encode($1,'hex')::uuid AND boss_key=$2"
                        } else {
                            "SELECT kill_count FROM game_character_bestiary_progress WHERE character_id=encode($1,'hex')::uuid AND race_key=$2"
                        };
                        let kills: Option<i64> = sqlx::query_scalar(sql)
                            .bind(fence.character_id.as_bytes().as_slice())
                            .bind(&request.display_key)
                            .fetch_optional(&mut *tx)
                            .await?;
                        let kills = u64::try_from(kills.unwrap_or(0))
                            .map_err(|_| DurabilityError::InvalidStoredState)?;
                        if kills < threshold {
                            return Ok(Err(HousePodiumRefusal::NotOwned));
                        }
                    }
                    let flags = options.flags.or_else(|| stored.as_ref().map(|row| row.flags))
                        .unwrap_or(NEW_PODIUM_FLAGS);
                    let mut display_variant = variant(request.direction, flags);
                    if let Some(appearance) = renown {
                        display_variant["renown"] = serde_json::json!({
                            "outfit_sex": appearance.outfit_sex.map(|sex| match sex {
                                OutfitSex::Female => "female",
                                OutfitSex::Male => "male",
                            }),
                            "addons": appearance.addons,
                            "illuminated": appearance.illuminated,
                            "mount_key": appearance.mount_key,
                        });
                    }
                    let sql = if receipt.is_some() { SET_RECEIPTED } else { SET };
                    let query = fenced(sql, &node, &fence, &house)
                        .bind(request.item_instance_id.to_vec())
                        .bind(i16::from(request.display_kind))
                        .bind(request.display_key.clone())
                        .bind(display_variant)
                        .bind(request.expected_revision.to_string());
                    let query = match receipt {
                        Some((command, wire)) => query
                            .bind(command.get().to_string())
                            .bind(encode_receipt_fence(fence))
                            .bind(wire),
                        None => query,
                    };
                    let result = query.fetch_one(&mut *tx).await;
                    let revision: String = match result {
                        Ok(row) => row.try_get(0)?,
                        Err(error) => {
                            return match HousePodiumRefusal::of(&error) {
                                Some(refusal) => Ok(Err(refusal)),
                                None => Err(error.into()),
                            };
                        }
                    };
                    let revision = revision
                        .parse()
                        .map_err(|_| DurabilityError::InvalidStoredState)?;
                    commit_semantic_transaction(tx, deadline).await?;
                    Ok(Ok(revision))
                })
            })
            .await
    }

    pub async fn read_house_podium_set_receipt(
        &self,
        authority: &ReconciledCharacterAuthority<'_, '_>,
        key: ReceiptKey<'_>,
        fence: CurrentCharacterItemFence,
    ) -> Result<Option<u64>, DurabilityError> {
        if key.command.game_session_id() != fence.game_session_id
            || key.command_type != oteryn_protocol_oteryn::house_podium::COMMAND_SET
        {
            return Err(DurabilityError::InvalidStoredState);
        }
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let command = key.command.command_id();
        let wire = key.payload.to_vec();
        self.issue_semantic_pass_in_turn()
            .await?
            .run(move |holder, deadline| {
                Box::pin(async move {
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    let revision: Option<String> = sqlx::query_scalar(
                    "SELECT game_house_podium_set_receipt(encode($1,'hex')::uuid,$2::text::numeric,
                     encode($3,'hex')::uuid,$4,$5)",
                )
                .bind(fence.game_session_id.as_bytes().as_slice())
                .bind(command.get().to_string())
                .bind(fence.character_id.as_bytes().as_slice())
                .bind(encode_receipt_fence(fence))
                .bind(wire)
                .fetch_one(&mut *tx)
                .await?;
                    commit_semantic_read(tx, deadline).await?;
                    revision
                        .map(|revision| {
                            revision
                                .parse()
                                .map_err(|_| DurabilityError::InvalidStoredState)
                        })
                        .transpose()
                })
            })
            .await
    }

    pub async fn house_podium_target(
        &self,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        house: HouseId,
        item: [u8; 16],
    ) -> Result<Option<[u8; 12]>, DurabilityError> {
        if fence.runtime_scope != house.runtime_scope()? {
            return Ok(None);
        }
        let node = node.clone();
        self.run_unfenced_look(move |tx| {
            Box::pin(async move {
                if !observe_house_session(tx, &node, &fence, &house).await? {
                    return Err(DurabilityError::SessionUseAuthorization(
                        crate::foundation::admission_authority_publication::GameSessionUseAuthorizationErrorV1::StaleAuthority,
                    ));
                }
                let row = fenced(TARGET, &node, &fence, &house)
                    .bind(item.to_vec())
                    .fetch_one(&mut **tx)
                    .await?;
                let bytes: Option<Vec<u8>> = row.try_get(0)?;
                bytes
                    .map(|value| {
                        value
                            .try_into()
                            .map_err(|_| DurabilityError::InvalidStoredState)
                    })
                    .transpose()
            })
        })
        .await
    }

    /// Every committed display of the House the fenced session is in, ordered by item.
    pub async fn load_house_podiums(
        &self,
        node: &NodeIncarnationProof,
        fence: CurrentCharacterItemFence,
        house: HouseId,
    ) -> Result<Result<Vec<HousePodiumDisplay>, HousePodiumRefusal>, DurabilityError> {
        if fence.runtime_scope != house.runtime_scope()? {
            return Ok(Err(HousePodiumRefusal::InvalidInput));
        }
        let node = node.clone();
        self.run_unfenced_look(move |tx| {
            Box::pin(async move {
                if !observe_house_session(tx, &node, &fence, &house).await? {
                    return Ok(Err(HousePodiumRefusal::StaleSession));
                }
                let rows = fenced(LOAD, &node, &fence, &house)
                    .fetch_all(&mut **tx)
                    .await?;
                if rows.len() > HOUSE_PODIUM_DISPLAYS_MAX {
                    return Err(DurabilityError::InvalidStoredState);
                }
                Ok(Ok(rows
                    .iter()
                    .map(decode)
                    .collect::<Result<Vec<_>, _>>()?))
            })
        })
        .await
    }
}
