//! Quest reward facts use the existing account appearance owner and immutable receipts.
//! The caller has already fenced and locked the granting Character and accepted its Quest
//! transition in this same transaction. A recorded grant does not manufacture a catalogue:
//! selection still requires an admitted, explicit grant mapping compatible with its provenance.
use crate::content::native_gameplay::NativeGameplayState;
use crate::domain::CharacterId;
use crate::domain::appearance::{AppearanceContent, EarnedCosmetic, UnlockFact};
use crate::durability::DurabilityError;
use oteryn_gameplay_quests::quest::reward_callbacks::PROVENANCE;
use sha2::{Digest, Sha256};
use sqlx::{Postgres, Transaction};

/// Zero denotes the base look. Validation and delivery must enumerate the
/// same targets, including when an NPC grants just one addon.
fn outfit_targets(addons: u8, include_base: bool) -> impl Iterator<Item = u8> {
    (u8::from(!include_base)..=2)
        .filter(move |&addon| addon == 0 || addons & (1 << (addon - 1)) != 0)
}

/// Both NPC and world rewards use the admitted generation's explicit mappings.
pub(crate) fn outfit_compatible(
    native: &NativeGameplayState,
    reward: &oteryn_gameplay_quests::quest::reward_callbacks::OutfitReward,
) -> bool {
    outfit_targets_compatible(native, reward, true)
}

pub(crate) fn outfit_targets_compatible(
    native: &NativeGameplayState,
    reward: &oteryn_gameplay_quests::quest::reward_callbacks::OutfitReward,
    include_base: bool,
) -> bool {
    let Some(cosmetics) = native.cosmetics() else {
        return false;
    };
    reward.addons <= 3
        && (include_base || reward.addons != 0)
        && outfit_targets(reward.addons, include_base).all(|addon| {
            let key = reward.grant_key(addon);
            let target = if addon == 0 {
                EarnedCosmetic::Outfit(&reward.outfit)
            } else {
                EarnedCosmetic::Addon(&reward.outfit, addon)
            };
            (match reward.sex {
                None => cosmetics.earned_unlock(&key, PROVENANCE, target),
                Some(sex) => cosmetics.earned_unlock_for_sex(
                    &key,
                    PROVENANCE,
                    target,
                    match sex {
                        oteryn_gameplay_quests::quest::reward_callbacks::CreationSex::Female => {
                            crate::domain::appearance::Sex::Female
                        }
                        oteryn_gameplay_quests::quest::reward_callbacks::CreationSex::Male => {
                            crate::domain::appearance::Sex::Male
                        }
                    },
                ),
            }) == UnlockFact::Compatible
        })
}

/// The canonical mapping was checked against the current native generation before
/// entering this transaction. All selected bits and the base share the quest receipt.
pub(crate) async fn grant_content_outfit(
    tx: &mut Transaction<'_, Postgres>,
    character: CharacterId,
    occurrence: &[u8],
    reward: &oteryn_gameplay_quests::quest::reward_callbacks::OutfitReward,
    native: &NativeGameplayState,
) -> Result<Vec<String>, DurabilityError> {
    grant_content_outfit_targets(tx, character, occurrence, reward, native, true).await
}

/// Keep the selected targets in the same transaction and quest receipt.
pub(crate) async fn grant_content_outfit_targets(
    tx: &mut Transaction<'_, Postgres>,
    character: CharacterId,
    occurrence: &[u8],
    reward: &oteryn_gameplay_quests::quest::reward_callbacks::OutfitReward,
    native: &NativeGameplayState,
    include_base: bool,
) -> Result<Vec<String>, DurabilityError> {
    if !outfit_targets_compatible(native, reward, include_base) {
        return Err(DurabilityError::InvalidStoredState);
    }
    grant_qualified_outfit_targets(tx, character, occurrence, reward, include_base).await
}

/// The caller holds the current Character fence and has qualified the targets.
pub(crate) async fn grant_qualified_outfit_targets(
    tx: &mut Transaction<'_, Postgres>,
    character: CharacterId,
    occurrence: &[u8],
    reward: &oteryn_gameplay_quests::quest::reward_callbacks::OutfitReward,
    include_base: bool,
) -> Result<Vec<String>, DurabilityError> {
    if occurrence.is_empty()
        || occurrence.len() > 4096
        || reward.addons > 3
        || (!include_base && reward.addons == 0)
    {
        return Err(DurabilityError::InvalidStoredState);
    }
    let account: sqlx::types::Uuid = sqlx::query_scalar(
        "SELECT account_id FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(character.as_bytes().as_slice())
    .fetch_one(&mut **tx)
    .await?;
    super::lock_account_grants(tx, account).await?;
    let mut granted = Vec::new();
    for addon in outfit_targets(reward.addons, include_base) {
        let key = reward.grant_key(addon);
        let owned:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM game_account_appearance_unlocks WHERE account_id=$1 AND unlock_key=$2)").bind(account).bind(&key).fetch_one(&mut **tx).await?;
        if owned {
            continue;
        }
        let mut event = b"oteryn:quest-callback-outfit:v1\0".to_vec();
        event.extend_from_slice(character.as_bytes());
        event.extend_from_slice(occurrence);
        event.extend_from_slice(key.as_bytes());
        let digest = Sha256::digest(&event);
        let mut id = [0; 16];
        id.copy_from_slice(&digest[..16]);
        id[6] = (id[6] & 15) | 0x80;
        id[8] = (id[8] & 63) | 0x80;
        if sqlx::query("INSERT INTO game_account_appearance_unlock_receipts(grant_occurrence_id,account_id,unlock_key,content_revision,granting_character_id,source_kind,source_event_id) VALUES(encode($1,'hex')::uuid,$2,$3,$4,encode($5,'hex')::uuid,'quest',$6)")
            .bind(id.as_slice()).bind(account).bind(&key).bind(PROVENANCE).bind(character.as_bytes().as_slice()).bind(event).execute(&mut **tx).await?.rows_affected() != 1 { return Err(DurabilityError::InvalidStoredState); }
        if sqlx::query("INSERT INTO game_account_appearance_unlocks(account_id,unlock_key,grant_occurrence_id) VALUES($1,$2,encode($3,'hex')::uuid)").bind(account).bind(&key).bind(id.as_slice()).execute(&mut **tx).await?.rows_affected() != 1 { return Err(DurabilityError::InvalidStoredState); }
        granted.push(key);
    }
    Ok(granted)
}

impl crate::durability::DurabilityRoot {
    /// Publish the base outfit to the fenced physical damage roster in one commit.
    /// Existing entitlements retain their original receipt on death replay.
    pub async fn grant_native_death_outfit(
        &self,
        authority: &crate::durability::character_authority::ReconciledCharacterAuthority<'_, '_>,
        node: &crate::durability::runtime_scope_assignment::NodeIncarnationProof,
        death: crate::foundation::CreatureDeathOccurrenceKey,
        outfit: &str,
        recipients: &[crate::durability::account_achievement::BossDeathAchievementRecipient],
        native: &NativeGameplayState,
    ) -> Result<(), DurabilityError> {
        use crate::durability::{
            account_achievement::{boss_earning_account, qualify_boss_recipient},
            character_authority::assert_recovery_fence,
            character_progression::assert_runtime_scope_fence,
            db::{
                begin_semantic_transaction, commit_semantic_transaction, lock_admission_relations,
            },
        };

        let reward = oteryn_gameplay_quests::quest::reward_callbacks::OutfitReward {
            outfit: outfit.into(),
            addons: 0,
            sex: None,
        };
        if !outfit_compatible(native, &reward) {
            return Err(DurabilityError::InvalidStoredState);
        }
        let recovery = authority
            .record_for(self)
            .map_err(|_| DurabilityError::Unavailable)?;
        let node = node.clone();
        let mut recipients = recipients.to_vec();
        recipients.sort_unstable_by_key(|recipient| *recipient.character_id.as_bytes());
        let mut context = (native, reward);
        self.issue_semantic_pass_in_turn()
            .await?
            .run_with_context(&mut context, move |holder, deadline, context| {
                Box::pin(async move {
                    let (native, reward) = context;
                    let mut tx = begin_semantic_transaction(holder, deadline).await?;
                    assert_recovery_fence(&mut tx, &recovery).await?;
                    lock_admission_relations(&mut tx).await?;
                    let scope = death.runtime_scope();
                    let generation = death.scope_ownership_generation();
                    if !assert_runtime_scope_fence(&mut tx, scope, generation, &node).await? {
                        return Err(DurabilityError::CommitRejected);
                    }
                    // Fence Character roots first, then acquire account locks in account order.
                    let mut accounts = std::collections::BTreeMap::new();
                    for recipient in recipients {
                        if qualify_boss_recipient(&mut tx, &node, scope, generation, recipient)
                            .await?
                        {
                            let account = boss_earning_account(&mut tx, recipient)
                                .await?
                                .ok_or(DurabilityError::InvalidStoredState)?;
                            accounts.entry(account).or_insert(recipient.character_id);
                        }
                    }
                    let occurrence = death.native_bytes();
                    for character in accounts.into_values() {
                        grant_content_outfit(&mut tx, character, &occurrence, reward, native)
                            .await?;
                    }
                    commit_semantic_transaction(tx, deadline).await
                })
            })
            .await
    }
}

/// The canonical mapping was checked against the current native generation before
/// entering this transaction. All selected bits and the base share the quest receipt.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuestOutfitGrant<'a> {
    /// Ancient Aucar Outfits Quest, TibiaWiki BR revision 409735.
    AncientAucarSecondAddon,
    /// Crystal 201189f data-global/npc/flickering_soul.lua:122-138.
    Revenant,
    /// PR2784 answer6547536027: base only; no unverified addon.
    DecayingDefender,
    /// Crystal 201189f8 arbaziloth_death.lua:35-39.
    FiendSlayer,
    /// Crystal 201189f8 lord_retro_death.lua.
    FormalDress,
    EncounterBase(&'a str),
}

impl<'a> QuestOutfitGrant<'a> {
    fn key(self) -> &'a str {
        match self {
            Self::EncounterBase(key) => key,
            Self::AncientAucarSecondAddon => OUTFIT_GRANTS.aucar,
            Self::FiendSlayer => OUTFIT_GRANTS.fiend_slayer,
            Self::FormalDress => OUTFIT_GRANTS.formal_dress,
            Self::Revenant => OUTFIT_GRANTS.revenant,
            Self::DecayingDefender => {
                OUTFIT_GRANTS.defender
            }
        }
    }

    fn provenance(self) -> &'static str {
        match self {
            Self::AncientAucarSecondAddon
            | Self::FiendSlayer
            | Self::FormalDress
            | Self::EncounterBase(_) => PROVENANCE,
            Self::Revenant => "crystal-201189f-soul-war-revenant-v1",
            Self::DecayingDefender => "owner-pr2784-decaying-defender-base-v1",
        }
    }
}

fn identity(
    character: CharacterId,
    occurrence: &[u8],
    grant_key: &str,
) -> Result<([u8; 16], Vec<u8>), DurabilityError> {
    if occurrence.is_empty() || occurrence.len() > 256 {
        return Err(DurabilityError::InvalidStoredState);
    }
    let mut event = b"oteryn:quest-outfit-grant:v1\0".to_vec();
    event.extend_from_slice(character.as_bytes());
    event.extend_from_slice(&(occurrence.len() as u16).to_be_bytes());
    event.extend_from_slice(occurrence);
    event.extend_from_slice(grant_key.as_bytes());
    let digest = Sha256::digest(&event);
    let mut id = [0; 16];
    id.copy_from_slice(&digest[..16]);
    // This is a deterministic receipt UUID, not a new time-ordered actor or session ID.
    id[6] = (id[6] & 0x0f) | 0x80;
    id[8] = (id[8] & 0x3f) | 0x80;
    Ok((id, event))
}

/// Return true only when this transaction earns a new account entitlement. Concurrent
/// Characters on the same account serialize on the same grant key; a second completion
/// retains the original receipt. The caller must roll back on every error.
pub(crate) async fn grant_quest_outfit(
    tx: &mut Transaction<'_, Postgres>,
    character: CharacterId,
    occurrence: &[u8],
    grant: QuestOutfitGrant<'_>,
) -> Result<bool, DurabilityError> {
    grant_quest_outfit_mapping(tx, character, occurrence, grant.key(), grant.provenance()).await
}

pub(crate) async fn grant_quest_outfit_mapping(
    tx: &mut Transaction<'_, Postgres>,
    character: CharacterId,
    occurrence: &[u8],
    grant_key: &str,
    provenance: &str,
) -> Result<bool, DurabilityError> {
    let (id, event) = identity(character, occurrence, grant_key)?;
    let account: sqlx::types::Uuid = sqlx::query_scalar(
        "SELECT account_id FROM game_character_roots \
         WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(character.as_bytes().as_slice())
    .fetch_one(&mut **tx)
    .await?;
    super::lock_account_grants(tx, account).await?;
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1,0))")
        .bind(format!("oteryn:quest-appearance:{account}:{grant_key}"))
        .execute(&mut **tx)
        .await?;
    let owned: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_account_appearance_unlocks \
         WHERE account_id=$1 AND unlock_key=$2)",
    )
    .bind(account)
    .bind(grant_key)
    .fetch_one(&mut **tx)
    .await?;
    if owned {
        return Ok(false);
    }
    if sqlx::query(
        "INSERT INTO game_account_appearance_unlock_receipts \
         (grant_occurrence_id,account_id,unlock_key,content_revision,granting_character_id,source_kind,source_event_id) \
         VALUES(encode($1,'hex')::uuid,$2,$3,$4,encode($5,'hex')::uuid,'quest',$6)",
    )
    .bind(id.as_slice())
    .bind(account)
    .bind(grant_key)
    .bind(provenance)
    .bind(character.as_bytes().as_slice())
    .bind(event)
    .execute(&mut **tx)
    .await?.rows_affected() != 1 {
        return Err(DurabilityError::InvalidStoredState);
    }
    if sqlx::query(
        "INSERT INTO game_account_appearance_unlocks(account_id,unlock_key,grant_occurrence_id) \
         VALUES($1,$2,encode($3,'hex')::uuid)",
    )
    .bind(account)
    .bind(grant_key)
    .bind(id.as_slice())
    .execute(&mut **tx)
    .await?
    .rows_affected()
        != 1
    {
        return Err(DurabilityError::InvalidStoredState);
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base_and_addon_only_grants_select_exactly_the_earned_targets() {
        for (bits, expected) in [(0, vec![]), (1, vec![1]), (2, vec![2]), (3, vec![1, 2])] {
            assert_eq!(outfit_targets(bits, false).collect::<Vec<_>>(), expected);
            let mut with_base = vec![0];
            with_base.extend(expected);
            assert_eq!(outfit_targets(bits, true).collect::<Vec<_>>(), with_base);
        }
    }

    fn character(n: u8) -> Result<CharacterId, DurabilityError> {
        let mut bytes = [n; 16];
        bytes[6] = 0x70;
        bytes[8] = 0x80;
        CharacterId::from_bytes(bytes).map_err(|_| DurabilityError::InvalidStoredState)
    }

    #[test]
    fn quest_outfit_receipt_identity_binds_character_event_and_exact_base_grant()
    -> Result<(), DurabilityError> {
        let a = identity(character(1)?, &[7; 32], QuestOutfitGrant::Revenant.key())?;
        assert_eq!(
            a,
            identity(character(1)?, &[7; 32], QuestOutfitGrant::Revenant.key())?
        );
        for other in [
            identity(character(2)?, &[7; 32], QuestOutfitGrant::Revenant.key())?,
            identity(character(1)?, &[8; 32], QuestOutfitGrant::Revenant.key())?,
            identity(
                character(1)?,
                &[7; 32],
                QuestOutfitGrant::DecayingDefender.key(),
            )?,
        ] {
            assert_ne!(a.0, other.0);
            assert_ne!(a.1, other.1);
        }
        assert!(identity(character(1)?, &[], QuestOutfitGrant::Revenant.key()).is_err());
        assert!(identity(character(1)?, &[1; 257], QuestOutfitGrant::Revenant.key()).is_err());
        assert!(identity(character(1)?, &[1; 256], QuestOutfitGrant::Revenant.key()).is_ok());
        Ok(())
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct OutfitGrants {
    aucar: &'static str,
    fiend_slayer: &'static str,
    formal_dress: &'static str,
    revenant: &'static str,
    defender: &'static str,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static OUTFIT_GRANTS: std::sync::LazyLock<OutfitGrants> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/cosmetics/quest-grants.json"
    ))
    .expect("invalid cosmetics/quest-grants.json")
});

#[test]
fn loads_outfit_grants() {
    assert!(OUTFIT_GRANTS.revenant != OUTFIT_GRANTS.defender);
}
