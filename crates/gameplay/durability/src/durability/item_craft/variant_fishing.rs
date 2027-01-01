//! Re-prove the active reset and exact water placement inside the craft transaction.
use super::*;
use crate::foundation::WorldId;
use oteryn_gameplay_quests::quest::QuestStateCatalogue;
use oteryn_gameplay_world_change::fishing::{FishingSite, site_for_appearance};

#[derive(Clone, Debug)]
pub struct FishingQuestCredit {
    pub(crate) site: &'static FishingSite,
    pub(crate) pin: String,
    pub(crate) hash: [u8; 32],
}

impl FishingQuestCredit {
    pub fn from_catalogue(
        site: &'static FishingSite,
        catalogue: &QuestStateCatalogue,
    ) -> Option<Self> {
        let track = catalogue.track(site.track)?;
        (track.quest == site.quest && track.initial == 0 && track.max == 1).then_some(Self {
            site,
            pin: catalogue.content_revision().into(),
            hash: catalogue.definition_hash(site.quest)?,
        })
    }
}

pub(super) async fn admit(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    world: WorldId,
    request: &ItemCraftRequest,
    gathering: &GatheringCraft,
    native: &NativeGameplayState,
) -> Result<bool, DurabilityError> {
    let mutation = &gathering.mutation;
    // Only the site's own water belongs to this owner. Authored spent desert water has the
    // spent appearance too; `desert_fishing_admitted` has already gated its sandfish cast.
    let Some(site) = u16::try_from(mutation.before)
        .ok()
        .and_then(site_for_appearance)
        .filter(|site| mutation.before == u32::from(site.water))
    else {
        return Ok(gathering.fishing_credit.is_none());
    };
    let Ok(placement) = <&[u8; 40]>::try_from(mutation.placement.as_slice()) else {
        return Ok(false);
    };
    let (digest, key) = placement.split_at(32);
    let Some(hex) = gathering.scope.map_revision.strip_prefix("sha256:") else {
        return Ok(false);
    };
    let digest_matches = hex.len() == 64
        && digest
            .iter()
            .zip(hex.as_bytes().as_chunks::<2>().0)
            .all(|(&byte, pair)| {
                std::str::from_utf8(pair)
                    .ok()
                    .and_then(|hex| u8::from_str_radix(hex, 16).ok())
                    == Some(byte)
            });
    let Ok(key) = <[u8; 8]>::try_from(key) else {
        return Ok(false);
    };
    let roll = gathering_roll(
        native.source_digest(),
        request.command.game_session_id(),
        request.command.command_id().get(),
        &request.intent,
    )
    .ok_or(DurabilityError::InvalidStoredState)?;
    let reward = site.yield_item(roll);
    if !digest_matches
        || mutation.before != u32::from(site.water)
        || mutation.after != u32::from(site.spent)
        || mutation.tool_key != fishing::FISHING_ROD
        || request.tool != Some(mutation.tool)
        || !gathering.attempt.consumes_bait
        || gathering.attempt.after != Some(site.spent)
        || gathering.attempt.yield_item != reward
        || mutation.decay.as_slice() != [(u32::from(site.water), site.decay_ms)]
        || match (&gathering.fishing_credit, reward) {
            (Some(credit), Some(_)) => !std::ptr::eq(credit.site, site),
            (None, None) => false,
            _ => true,
        }
    {
        return Ok(false);
    }
    let epoch = u64::try_from(gathering.scope.reset_epoch)
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    let day = super::super::world_event::changes::load(tx, world, epoch).await?;
    if !day.is_some_and(|day| site.admits_day(&day, u64::from_be_bytes(key))) {
        return Ok(false);
    }
    let current_map: String = sqlx::query_scalar(
        "SELECT map_revision FROM game_world_reset_epochs
         WHERE world_id=encode($1,'hex')::uuid AND reset_epoch=$2::text::numeric",
    )
    .bind(world.as_bytes().as_slice())
    .bind(epoch.to_string())
    .fetch_one(&mut **tx)
    .await?;
    Ok(current_map == hex || current_map == gathering.scope.map_revision)
}
