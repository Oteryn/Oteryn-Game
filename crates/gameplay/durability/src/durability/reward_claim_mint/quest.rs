//! Quest exchanges borrow the existing complete backpack MINT and custody owners.

use super::*;
use crate::durability::quest_world_callback::QUEST_ITEMS;
mod progress_requirements;
mod questpc7_counter_claim;
use crate::domain::appearance::{AppearanceContent, EarnedCosmetic};
use crate::durability::account_achievement::{
    AchievementCatalogueLookup, AchievementGrantRequest, AchievementSourceEvent,
    FencedGrantingCharacter, record_achievement_grant,
};
use crate::durability::character_progression::CurrentCharacterGameplayFence;
use crate::durability::quest_state::QuestTransitionRequest;
use oteryn_gameplay_content::content::native_gameplay::NativeGameplayState;
use oteryn_gameplay_quests::quest::QuestRefusal;
use oteryn_gameplay_quests::quest::reward_callbacks::{
    AccountReservation, GNOMADNESS_RIPPTOR, RewardCallback,
};

type QuestRewardResult<T> =
    std::result::Result<std::result::Result<T, QuestRefusal>, DurabilityError>;

pub(crate) mod captain_stock;
mod claim;
mod twenty_miles_recovery;
mod winterlight_sleighs;
pub(crate) use claim::QuestMintClaim;

pub(crate) fn prepare_achievement(
    callback: Option<&RewardCallback>,
) -> std::result::Result<Option<AchievementGrantRequest>, DurabilityError> {
    let Some(callback) = callback else {
        return Ok(None);
    };
    if callback.achievement.is_none() && callback.achievement_progress.is_empty() {
        return Ok(None);
    }

    let catalogue = oteryn_gameplay_progression::achievement_catalogue::parse_shards(
        &oteryn_gameplay_progression::achievement_catalogue::SHARDS,
    )
    .map_err(|_| DurabilityError::InvalidStoredState)?;
    for progress in &callback.achievement_progress {
        if catalogue
            .get(&progress.key)
            .is_none_or(|entry| entry.retired)
        {
            return Err(DurabilityError::InvalidStoredState);
        }
    }
    let Some(key) = callback.achievement.as_ref() else {
        return Ok(None);
    };
    let entry = catalogue
        .get(key)
        .ok_or(DurabilityError::InvalidStoredState)?;
    if entry.retired {
        return Err(DurabilityError::InvalidStoredState);
    }
    Ok(Some(AchievementGrantRequest {
        achievement_key: key.clone(),
        catalogue: AchievementCatalogueLookup::Earnable {
            revision: entry.revision.clone(),
        },
        source: AchievementSourceEvent {
            kind: "oteryn:quest-reward".into(),
            event_id: Vec::new(),
        },
    }))
}

pub(crate) use super::super::character_appearance::quest_grants::outfit_compatible;

/// Retained native coin/change identities; the source price remains in the callback.
#[derive(Clone, Debug)]
pub struct QuestRewardFeePayment {
    pub command: crate::foundation::CommandRef,
    pub occurrence: [u8; 16],
    pub transaction_id: [u8; 16],
    pub event_id: [u8; 16],
    pub coins: crate::durability::item_fee_burn::FeeChangeFacts,
    pub expected_backpack: Option<[u8; 16]>,
    pub occurred_at_unix_ms: i64,
}

/// Exact selected carried instance and ingress bytes, bound to its consumption proof.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct QuestCarriedUse {
    pub source: [u8; 16],
    /// Exact second carried instance; absent for legacy tools and peer actions.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recipe_target: Option<[u8; 16]>,
    pub intent: Vec<u8>,
}

/// The runtime supplies its admitted generation and the normal wheel-aware capacity lookup.
#[derive(Clone, Copy)]
pub struct QuestRewardAdmission<'a> {
    pub selected_fish: Option<[u8; 16]>,
    pub native: &'a NativeGameplayState,
    pub weights: &'a dyn super::super::item_transfer::ItemWeightLookup,
    pub fee_payment: Option<&'a QuestRewardFeePayment>,
    pub actor_conditions: Option<&'a super::QuestActorConditionProof>,
    pub carried_use: Option<&'a QuestCarriedUse>,
    pub creature_use: Option<&'a super::quest_creature::QuestCreatureUseProof<'a>>,
    pub peer_use: Option<&'a super::quest_peer::QuestPeerUseProof>,
}

#[allow(
    clippy::too_many_arguments,
    reason = "one fenced Quest transaction binds authority, receipt, admitted content and value participants"
)]
pub(crate) async fn apply(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    tuple: SelectedType2Tuple,
    owner: (
        &super::super::DurabilityRoot,
        &crate::character_recovery_fence::CharacterRecoveryFenceV1,
    ),
    node: &NodeIncarnationProof,
    fence: CurrentCharacterGameplayFence,
    request: &QuestTransitionRequest,
    callback: &RewardCallback,
    admission: QuestRewardAdmission<'_>,
    achievement: Option<&AchievementGrantRequest>,
    catalogue: &oteryn_gameplay_quests::quest::QuestStateCatalogue,
    now: i64,
    reserve_primary_state: bool,
) -> QuestRewardResult<()> {
    let command = match request.cause {
        super::super::quest_state::QuestCause::Command(command)
            if callback.world_claim.is_none() =>
        {
            command
        }
        super::super::quest_state::QuestCause::Use(command) if callback.world_claim.is_some() => {
            command
        }
        _ => return Ok(Err(QuestRefusal::StageMismatch)),
    };
    let refund_eligible = if let Some(turn_in) = &callback.blessing_turn_in {
        let character = fence.character_id.as_bytes().as_slice();
        let all_held: bool = sqlx::query_scalar(
            "SELECT count(*) = cardinality($2::text[]) FROM game_character_blessings
             WHERE character_id=encode($1,'hex')::uuid AND blessing_key=ANY($2::text[])",
        )
        .bind(character)
        .bind(&turn_in.required)
        .fetch_one(&mut **tx)
        .await?;
        if !all_held {
            return Ok(Err(QuestRefusal::StageMismatch));
        }
        let level = sqlx::query_scalar(
            "SELECT level FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid",
        ).bind(character).fetch_one(&mut **tx).await?;
        turn_in.refund_applies(level)
    } else {
        true
    };
    if callback.key == "oteryn:quest-reward/qc-twenty-miles-guardian-skulls-laid" {
        use oteryn_gameplay_world_change::counter::{CounterKind, CounterState};
        let state: Option<sqlx::types::Json<CounterState>> = sqlx::query_scalar(
            "SELECT c.state FROM game_world_change_counters c
             JOIN game_world_reset_active a USING (world_id,reset_epoch)
             WHERE c.world_id=encode($1,'hex')::uuid AND c.change_key=$2 FOR SHARE OF c,a",
        )
        .bind(fence.runtime_scope.world_id().as_bytes().as_slice())
        .bind(CounterKind::FireFeathered.key())
        .fetch_optional(&mut **tx)
        .await?;
        if let Some(sqlx::types::Json(counter)) = state {
            counter
                .validate(CounterKind::FireFeathered)
                .map_err(|_| DurabilityError::InvalidStoredState)?;
            if counter.stage == 3 && !counter.condition {
                return Ok(Err(QuestRefusal::StageMismatch));
            }
        }
    }
    if let Some(event) =
        oteryn_gameplay_world_change::owner::timed_hatch::reward(&callback.key, &callback.quest)
        && !super::super::world_event::changes::timed_hatch::claim(
            tx,
            fence.runtime_scope.world_id(),
            fence.character_id,
            event,
            now,
        )
        .await?
    {
        return Ok(Err(QuestRefusal::StageMismatch));
    }
    if callback.carried_target.is_some()
        != admission
            .carried_use
            .and_then(|u| u.recipe_target)
            .is_some()
        || admission.carried_use.is_some_and(|u| {
            u.recipe_target
                .is_some_and(|target| target == u.source || target == [0; 16])
        })
        || callback.carried_item.is_some() != admission.carried_use.is_some()
        || admission.carried_use.is_some_and(|use_| {
            use_.source == [0; 16] || use_.intent.is_empty() || use_.intent.len() > 4096
        })
    {
        return Ok(Err(QuestRefusal::StageMismatch));
    }
    match (
        callback.creature_target.is_some() || callback.self_target.is_some(),
        admission.creature_use,
        admission.carried_use,
    ) {
        (false, None, _) => {}
        (true, Some(proof), carried) if callback.fresh_corpse => {
            if !proof
                .permits_corpse(
                    tx,
                    owner,
                    node,
                    fence,
                    request,
                    callback,
                    carried,
                    admission.native,
                )
                .await?
            {
                return Ok(Err(QuestRefusal::StageMismatch));
            }
        }
        (true, Some(proof), Some(carried))
            if !callback.fresh_corpse
                && proof.corpse().is_some() == callback.corpse_target.is_some()
                && proof.permits(fence, request, callback, carried) => {}
        _ => return Ok(Err(QuestRefusal::StageMismatch)),
    }
    if callback.capture_creature {
        let (Some(proof), Some(carried)) = (admission.creature_use, admission.carried_use) else {
            return Ok(Err(QuestRefusal::StageMismatch));
        };
        if !proof
            .claim_capture(tx, fence, request, callback, carried)
            .await?
        {
            return Ok(Err(QuestRefusal::StageMismatch));
        }
    }
    if admission.weights.generation_digest() != admission.native.source_digest() {
        return Ok(Err(QuestRefusal::StageMismatch));
    }
    // The Character root is locked by the caller. Receipts are immutable, so an
    // optional source reset cannot erase an earlier earned milestone.
    for requirement in &callback.required_receipts {
        let alternate =
            oteryn_gameplay_quests::quest::world_callbacks::nomads_window_alternate_receipt(
                &callback.quest,
                &requirement.transition,
                &requirement.track,
                requirement.value,
            );
        let earned: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM game_character_quest_receipts \
             WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2 \
               AND (transition_key=$3 OR transition_key=$6) \
               AND values_after[array_position(track_keys,$4)]=$5)",
        )
        .bind(fence.character_id.as_bytes().as_slice())
        .bind(&callback.quest)
        .bind(&requirement.transition)
        .bind(&requirement.track)
        .bind(requirement.value)
        .bind(alternate)
        .fetch_one(&mut **tx)
        .await?;
        if !earned {
            return Ok(Err(QuestRefusal::StageMismatch));
        }
    }
    match (
        &callback.peer_requires,
        admission.peer_use,
        admission.carried_use,
    ) {
        (None, None, _) => {}
        (Some(requirement), Some(peer), Some(carried)) => {
            if !super::quest_peer::holds_in_transaction(
                tx,
                node,
                fence,
                peer,
                requirement,
                catalogue,
                carried,
            )
            .await?
            {
                return Ok(Err(QuestRefusal::StageMismatch));
            }
        }
        _ => return Ok(Err(QuestRefusal::StageMismatch)),
    }
    if callback.cosmetic_targets().any(|reward| {
        !super::super::character_appearance::quest_grants::outfit_targets_compatible(
            admission.native,
            reward,
            !callback.addon_only,
        )
    }) {
        return Ok(Err(QuestRefusal::StageMismatch));
    }
    if !callback.requires_actor_conditions.is_empty()
        && admission.actor_conditions.is_none_or(|proof| {
            !proof.permits(
                fence,
                request,
                admission.native.source_digest(),
                &callback.requires_actor_conditions,
            )
        })
    {
        return Ok(Err(QuestRefusal::StageMismatch));
    }
    // Reuse questpc7's read-only completion predicate. The caller holds the
    // Character root lock, which serializes this character's quest writes.
    if !callback.requires_completed_quests.is_empty() {
        let completed:i64=sqlx::query_scalar("SELECT count(*) FROM game_character_quest_states WHERE character_id=encode($1,'hex')::uuid AND quest_key=ANY($2::text[]) AND completed_character_revision IS NOT NULL")
            .bind(fence.character_id.as_bytes().as_slice()).bind(&callback.requires_completed_quests).fetch_one(&mut **tx).await?;
        if completed
            != i64::try_from(callback.requires_completed_quests.len())
                .map_err(|_| DurabilityError::InvalidStoredState)?
        {
            return Ok(Err(QuestRefusal::StageMismatch));
        }
    }
    if let Some(requirement) = &callback.requires_raid_reset {
        let world = fence.runtime_scope.world_id();
        let defeat_epoch = super::super::raid_schedule::defeat::first_defeat_epoch(
            tx,
            world,
            &requirement.raid_key,
        )
        .await?;
        let current_epoch: Option<String> = sqlx::query_scalar(
            "SELECT reset_epoch::text FROM game_world_reset_active WHERE world_id=encode($1,'hex')::uuid",
        )
        .bind(world.as_bytes().as_slice())
        .fetch_optional(&mut **tx)
        .await?;
        let current_epoch = current_epoch
            .map(|epoch| {
                epoch
                    .parse()
                    .map_err(|_| DurabilityError::InvalidStoredState)
            })
            .transpose()?
            .unwrap_or(0);
        if !oteryn_gameplay_quests::quest::reward_callbacks::RaidResetRequirement::holds(
            defeat_epoch,
            current_epoch,
        ) {
            return Ok(Err(QuestRefusal::StageMismatch));
        }
    }
    if let Some(minimum) = callback.minimum_level {
        let level:Option<i64>=sqlx::query_scalar("SELECT level::bigint FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid")
            .bind(fence.character_id.as_bytes().as_slice()).fetch_optional(&mut **tx).await?;
        if level.is_none_or(|level| level < i64::from(minimum)) {
            return Ok(Err(QuestRefusal::StageMismatch));
        }
    }
    if !callback.required_claims.is_empty() {
        let earned: i64 = sqlx::query_scalar("SELECT count(*) FROM game_reward_claims c JOIN game_reward_claim_mint_receipts r ON r.transaction_id=c.claimed_transaction_id WHERE c.character_id=encode($1,'hex')::uuid AND c.claim_family='RewardClaim' AND c.claim_production_key=ANY($2::text[]) AND r.character_id=c.character_id AND r.claim_family=c.claim_family AND r.claim_production_key=c.claim_production_key")
            .bind(fence.character_id.as_bytes().as_slice()).bind(&callback.required_claims).fetch_one(&mut **tx).await?;
        if earned
            != i64::try_from(callback.required_claims.len())
                .map_err(|_| DurabilityError::InvalidStoredState)?
        {
            return Ok(Err(QuestRefusal::StageMismatch));
        }
    }
    let mut achievement = achievement;
    if !callback.forbids_addons.is_empty()
        || !callback.forbids_outfits.is_empty()
        || callback.account_reservation.is_some()
    {
        // Keep a negative ownership predicate stable through costs and grant.
        // Reuse the account grant owner's lock; another character cannot win
        // the same addon after this read and still let this transaction charge.
        let account: sqlx::types::Uuid = sqlx::query_scalar(
            "SELECT account_id FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
        )
        .bind(fence.character_id.as_bytes().as_slice())
        .fetch_one(&mut **tx)
        .await?;
        super::super::character_appearance::lock_account_grants(tx, account).await?;
        let Some(cosmetics) = admission.native.cosmetics() else {
            return Ok(Err(QuestRefusal::StageMismatch));
        };
        for outfit in &callback.forbids_outfits {
            if super::super::character_appearance::podium_cosmetic_owned(
                tx,
                fence.character_id,
                cosmetics,
                EarnedCosmetic::Outfit(outfit),
            )
            .await?
            {
                return Ok(Err(QuestRefusal::StageMismatch));
            }
        }
        for reward in &callback.forbids_addons {
            let Some(count) = cosmetics.outfit_addon_count(&reward.outfit) else {
                return Ok(Err(QuestRefusal::StageMismatch));
            };
            for addon in 1..=2 {
                if reward.addons & (1 << (addon - 1)) != 0 && addon > count {
                    return Ok(Err(QuestRefusal::StageMismatch));
                }
                if reward.addons & (1 << (addon-1)) != 0
                    && super::super::character_appearance::cosmetic_owned_for_sex(
                        tx,fence.character_id,cosmetics,EarnedCosmetic::Addon(&reward.outfit,addon),reward.sex.map(|sex|match sex {
                        oteryn_gameplay_quests::quest::reward_callbacks::CreationSex::Female=>crate::domain::appearance::Sex::Female,
                        oteryn_gameplay_quests::quest::reward_callbacks::CreationSex::Male=>crate::domain::appearance::Sex::Male,
                    })
                    ).await? { return Ok(Err(QuestRefusal::StageMismatch)); }
            }
        }
        if callback.achievement_requires_full_outfit {
            let outfit = callback
                .outfit
                .as_ref()
                .ok_or(DurabilityError::InvalidStoredState)?;
            if !super::super::character_appearance::cosmetic_owned_for_sex(
                tx,
                fence.character_id,
                cosmetics,
                EarnedCosmetic::Addon(&outfit.outfit, 3 - outfit.addons),
                None,
            )
            .await?
            {
                achievement = None;
            }
        }
        if let Some(reservation) = &callback.account_reservation
            && !apply_account_reservation(tx, account, fence.character_id, reservation).await?
        {
            return Ok(Err(QuestRefusal::StageMismatch));
        }
    }
    if !callback.requires_outfits.is_empty() {
        let Some(cosmetics) = admission.native.cosmetics() else {
            return Ok(Err(QuestRefusal::StageMismatch));
        };
        for outfit in &callback.requires_outfits {
            if !super::super::character_appearance::podium_cosmetic_owned(
                tx,
                fence.character_id,
                cosmetics,
                EarnedCosmetic::Outfit(outfit),
            )
            .await?
            {
                return Ok(Err(QuestRefusal::StageMismatch));
            }
        }
    }
    if !callback.requires_addons.is_empty() {
        let Some(cosmetics) = admission.native.cosmetics() else {
            return Ok(Err(QuestRefusal::StageMismatch));
        };
        for reward in &callback.requires_addons {
            for addon in 1..=2 {
                if reward.addons & (1 << (addon-1)) != 0
                    && !super::super::character_appearance::cosmetic_owned_for_sex(
                        tx,fence.character_id,cosmetics,EarnedCosmetic::Addon(&reward.outfit,addon),reward.sex.map(|sex|match sex {
                        oteryn_gameplay_quests::quest::reward_callbacks::CreationSex::Female=>crate::domain::appearance::Sex::Female,
                        oteryn_gameplay_quests::quest::reward_callbacks::CreationSex::Male=>crate::domain::appearance::Sex::Male,
                    })).await? {return Ok(Err(QuestRefusal::StageMismatch));}
            }
        }
    }
    if let Some(required) = callback.creation_sex {
        use oteryn_gameplay_quests::quest::reward_callbacks::CreationSex;
        let sex =
            super::super::character_appearance::item_action_sex(tx, fence.character_id).await?;
        let expected = match required {
            CreationSex::Female => crate::domain::appearance::Sex::Female,
            CreationSex::Male => crate::domain::appearance::Sex::Male,
        };
        if sex != expected {
            return Ok(Err(QuestRefusal::StageMismatch));
        }
    }
    if let Some(requirements) = &callback.progress_requirements
        && !progress_requirements::hold(tx, fence, requirements, admission.native).await?
    {
        return Ok(Err(QuestRefusal::StageMismatch));
    }
    if !super::quest_participants::apply(
        tx,
        fence,
        request,
        callback,
        catalogue,
        reserve_primary_state,
    )
    .await?
    {
        return Ok(Err(QuestRefusal::StageMismatch));
    }
    use oteryn_gameplay_quests::quest::authored_bindings::{
        HORSE_RENTAL_CALLBACKS, HORSE_RENTAL_MOUNTS,
    };
    if HORSE_RENTAL_CALLBACKS.contains(&callback.key.as_str()) {
        let Some(cosmetics) = admission.native.cosmetics() else {
            return Ok(Err(QuestRefusal::StageMismatch));
        };
        if !HORSE_RENTAL_MOUNTS
            .iter()
            .all(|key| cosmetics.mount_metadata(key).is_some())
            || !crate::durability::world_event::creature_cycle::rent_station_horse(
                tx,
                fence.runtime_scope.world_id(),
            )
            .await?
        {
            return Ok(Err(QuestRefusal::StageMismatch));
        }
    }
    if let Some(fee) = &callback.fee {
        use crate::durability::item_fee_burn::{
            FeeBurnCause, FeeBurnError, FeeBurnRequest, burn_quest_reward_fee_in_transaction,
        };
        let Some(payment) = admission.fee_payment else {
            return Ok(Err(QuestRefusal::StageMismatch));
        };
        if payment.command != command {
            return Ok(Err(QuestRefusal::StageMismatch));
        }
        let current: Option<Vec<u8>> = sqlx::query_scalar("SELECT uuid_send(s.item_instance_id) FROM game_item_container_slots s JOIN game_item_instances i USING(item_instance_id) WHERE s.character_id=encode($1,'hex')::uuid FOR UPDATE OF i")
            .bind(fence.character_id.as_bytes().as_slice()).fetch_optional(&mut **tx).await?;
        if current.as_deref() != payment.expected_backpack.as_ref().map(|id| id.as_slice()) {
            return Ok(Err(QuestRefusal::StageMismatch));
        }
        let request = FeeBurnRequest {
            cause: FeeBurnCause::QuestRewardPayment {
                callback: callback.key.clone(),
                occurrence: payment.occurrence,
                gold: fee.gold,
                include_bank: fee.include_bank,
            },
            fee_gold_units: fee.gold,
            transaction_id: payment.transaction_id,
            event_id: payment.event_id,
            occurred_at_unix_ms: payment.occurred_at_unix_ms,
            server_build_id: crate::durability::character_authority::SERVER_BUILD_ID.into(),
            change: payment.coins.clone(),
        };
        match burn_quest_reward_fee_in_transaction(tx, &fence, &request, tuple).await {
            Ok(_) => {}
            Err(
                FeeBurnError::InsufficientFunds
                | FeeBurnError::ChangeDoesNotFit
                | FeeBurnError::CapacityExceeded,
            ) => return Ok(Err(QuestRefusal::StageMismatch)),
            Err(FeeBurnError::Unavailable(error)) => return Err(error),
            Err(_) => return Err(DurabilityError::InvalidStoredState),
        }
    }
    if let (Some(fee), Some(payment)) = (&callback.fee, admission.fee_payment) {
        let committed = fence
            .expected_character_revision
            .get()
            .checked_add(1)
            .ok_or(DurabilityError::InvalidStoredState)?;
        sqlx::query("INSERT INTO game_quest_reward_fees(character_id,fee_occurrence,cause_id,cause_ordinal,transition_key,fee_gold_units,include_bank,committed_character_revision) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,$4::text::numeric,$5,$6,$7,$8::text::numeric)")
            .bind(fence.character_id.as_bytes().as_slice()).bind(payment.occurrence.as_slice())
            .bind(command.game_session_id().as_bytes().as_slice()).bind(command.command_id().get().to_string())
            .bind(&callback.key).bind(i64::try_from(fee.gold).map_err(|_|DurabilityError::InvalidStoredState)?)
            .bind(fee.include_bank).bind(committed.to_string()).execute(&mut **tx).await?;
    }
    // Crystal trades the entire carried supply and rolls a second stack for
    // each orb independently. Resolve the plan inside the fenced transaction
    // so the input proof, mint and command receipt all use the same quantities.
    let mut soul_exchange;
    let callback = if callback.key == "oteryn:quest-reward/qc-friends-soul-orbs" {
        let orbs: i64 = sqlx::query_scalar(
            "SELECT coalesce(sum(i.quantity), 0)::bigint
             FROM game_quest_callback_carried(encode($1,'hex')::uuid,encode($2,'hex')::uuid) c
             JOIN game_item_instances i ON i.item_instance_id=c.item
             WHERE i.lifecycle=1 AND i.definition_production_key=$3",
        )
        .bind(fence.character_id.as_bytes().as_slice())
        .bind(fence.runtime_scope.world_id().as_bytes().as_slice())
        .bind(QUEST_ITEMS.soul_orb)
        .fetch_one(&mut **tx)
        .await?;
        // No orb is a missing payment, like every other exchange of this NPC.
        if orbs == 0 {
            return Ok(Err(QuestRefusal::SourceOfferingMissing));
        }
        if !(1..=i64::from(GAMEITEM01_CONTAINER_ENTRIES_MAX)).contains(&orbs) {
            return Ok(Err(QuestRefusal::StageMismatch));
        }
        let bonus: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM generate_series(1, $1::bigint) WHERE random() < 0.01",
        )
        .bind(orbs)
        .fetch_one(&mut **tx)
        .await?;
        if orbs + bonus > i64::from(GAMEITEM01_CONTAINER_ENTRIES_MAX) {
            return Ok(Err(QuestRefusal::StageMismatch));
        }
        soul_exchange = callback.clone();
        let [input] = soul_exchange.take.as_mut_slice() else {
            return Err(DurabilityError::InvalidStoredState);
        };
        input.count = u16::try_from(orbs).map_err(|_| DurabilityError::InvalidStoredState)?;
        let reward = soul_exchange
            .give
            .as_mut()
            .ok_or(DurabilityError::InvalidStoredState)?;
        let stack = oteryn_gameplay_quests::quest::reward_callbacks::ItemAmount {
            item: reward.item.clone(),
            count: reward.count,
            fluid_subtype: None,
        };
        reward.additional = (1..orbs + bonus).map(|_| stack.clone()).collect();
        &soul_exchange
    } else {
        callback
    };
    let mut winterlight_season = None;
    if let Some(mount) = callback
        .mount
        .as_deref()
        .filter(|_| callback.npc == QUEST_ITEMS.frosty)
    {
        let Some(season) =
            super::super::world_event::winterlight_season(tx, fence.runtime_scope.world_id())
                .await?
        else {
            return Ok(Err(QuestRefusal::StageMismatch));
        };
        if !winterlight_sleighs::eligible(tx, fence, mount, season).await? {
            return Ok(Err(QuestRefusal::StageMismatch));
        }
        winterlight_season = Some(season);
    }
    // The Quest writer holds the Character root. The unlocked level is durable
    // and monotone, and selection can remain below the reward threshold.
    if callback.key == GNOMADNESS_RIPPTOR {
        let unlocked: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM game_character_hazard
             WHERE character_id=encode($1,'hex')::uuid AND unlocked >= 6)",
        )
        .bind(fence.character_id.as_bytes().as_slice())
        .fetch_one(&mut **tx)
        .await?;
        if !unlocked {
            return Ok(Err(QuestRefusal::StageMismatch));
        }
    }
    // Crystal places Gnomally's equipment while the payment still occupies its slots.
    // A missing payment rolls the mint back in this same fenced transaction.
    let equipment_exchange = callback.npc == QUEST_ITEMS.gnomally && callback.give.is_some();
    let missing_payment = if callback.world_claim.is_none() {
        QuestRefusal::SourceOfferingMissing
    } else {
        QuestRefusal::StageMismatch
    };
    if !equipment_exchange
        && !super::super::quest_world_callback::consume_reward_inputs(
            tx,
            fence,
            request,
            callback,
            admission.carried_use,
            admission.selected_fish,
        )
        .await?
    {
        return Ok(Err(missing_payment));
    }
    if let Some(item) = callback.recovery_item()
        && !twenty_miles_recovery::missing(tx, fence, callback, item).await?
    {
        return Ok(Err(QuestRefusal::StageMismatch));
    }
    use super::super::world_event::changes::escort;
    if matches!(
        callback.key.as_str(),
        escort::COLLAR | escort::CLAIM | escort::RETURN
    ) {
        let epoch = if callback.key == escort::CLAIM {
            admission.creature_use.and_then(|proof| proof.npc_epoch())
        } else {
            admission.actor_conditions.and_then(|proof| {
                proof.npc_epoch(
                    fence,
                    request,
                    admission.native.source_digest(),
                    oteryn_gameplay_world_change::escort::KING,
                )
            })
        };
        let Some(epoch) = epoch else {
            return Ok(Err(QuestRefusal::StageMismatch));
        };
        if !escort::apply(tx, fence, request, epoch, admission.carried_use).await? {
            return Ok(Err(QuestRefusal::StageMismatch));
        }
    }
    let mut grant_keys = Vec::new();
    if let Some(mount) = &callback.mount {
        let Some(_) = super::super::quest_mount_rewards::grant_mount(
            tx,
            fence,
            request,
            &callback.key,
            mount,
            admission.native,
        )
        .await?
        else {
            return Ok(Err(QuestRefusal::StageMismatch));
        };
        grant_keys.push(oteryn_gameplay_quests::quest::reward_callbacks::mount_grant_key(mount));
    }
    for reward in callback.cosmetic_targets() {
        let occurrence = serde_json::to_vec(&(
            command.game_session_id().as_bytes(),
            command.command_id().get(),
            &callback.key,
        ))
        .map_err(|_| DurabilityError::InvalidStoredState)?;
        grant_keys.extend(
            super::super::character_appearance::quest_grants::grant_content_outfit_targets(
                tx,
                fence.character_id,
                &occurrence,
                reward,
                admission.native,
                !callback.addon_only,
            )
            .await?,
        );
    }
    // A historical quest receipt returns before this transaction reaches the
    // draw. A failed mint rolls back consumption, progress and the whole draw.
    let weighted = if let Some(exchange) = &callback.weighted_exchange {
        let draw: i64 = sqlx::query_scalar("SELECT random(1::bigint, $1::bigint)")
            .bind(exchange.total_weight())
            .fetch_one(&mut **tx)
            .await?;
        let outcome = exchange
            .outcome(draw)
            .ok_or(DurabilityError::InvalidStoredState)?;
        let mut selected = callback.clone();
        selected.give = Some(outcome.give.clone());
        selected.repeatable = exchange.world_change.is_some();
        Some((
            selected,
            serde_json::json!({"draw": draw, "reply": outcome.reply}),
        ))
    } else {
        None
    };
    let callback = weighted.as_ref().map_or(callback, |(selected, _)| selected);
    let (reward, percentile) = if let Some(rule) = callback.corpse_transform() {
        let (Some(proof), Some(carried)) = (admission.creature_use, admission.carried_use) else {
            return Ok(Err(QuestRefusal::StageMismatch));
        };
        let Some((_, _, permit)) = proof.corpse() else {
            return Ok(Err(QuestRefusal::StageMismatch));
        };
        let Some(draw) = super::quest_corpse::transform(
            tx,
            fence,
            command,
            callback,
            carried,
            proof,
            permit,
            admission.native,
        )
        .await?
        else {
            return Ok(Err(QuestRefusal::StageMismatch));
        };
        let selected = rule
            .outcome(draw)
            .ok_or(DurabilityError::InvalidStoredState)?;
        let reward = match &selected.effect {
            oteryn_gameplay_quests::quest::world_callbacks::CorpseOutcomeEffect::Item {
                reward,
            } => Some(reward),
            _ => None,
        };
        (reward, None)
    } else if callback.weighted_rewards.is_empty() {
        (callback.give.as_ref().filter(|_| refund_eligible), None)
    } else {
        let draws = i32::try_from(callback.reward_draws())
            .map_err(|_| DurabilityError::InvalidStoredState)?;
        let draw: i16 = sqlx::query_scalar("SELECT floor(random() * $1::int4)::smallint")
            .bind(draws)
            .fetch_one(&mut **tx)
            .await?;
        let percentile = u8::try_from(draw).map_err(|_| DurabilityError::InvalidStoredState)?;
        let reward = callback
            .reward_for_percentile(percentile)
            .ok_or(DurabilityError::InvalidStoredState)?;
        (Some(reward), Some(percentile))
    };
    let minted = if let Some(reward) = reward {
        match mint_npc(tx, tuple, node, fence, command, callback, reward, admission).await? {
            Ok(transaction) => Some(transaction),
            Err(reason) if equipment_exchange => return Ok(Err(reason)),
            Err(reason @ (QuestRefusal::RewardInventoryFull | QuestRefusal::RewardTooHeavy))
                if admission.carried_use.is_none()
                    && callback.world_claim.is_none()
                    && catalogue.authored_bindings().is_some_and(|bindings| {
                        bindings
                            .reward_callbacks()
                            .any(|authored| authored.key == callback.key)
                    }) =>
            {
                return Ok(Err(reason));
            }
            Err(_) => return Ok(Err(QuestRefusal::StageMismatch)),
        }
    } else {
        None
    };
    if callback.completes
        && let Some(target) = super::super::consume_transform::completion_kit(&callback.quest)?
        && !mint_completion_kit(
            tx,
            tuple,
            fence,
            command,
            admission.native,
            &callback.quest,
            target,
        )
        .await?
    {
        return Ok(Err(QuestRefusal::StageMismatch));
    }
    if equipment_exchange
        && !super::super::quest_world_callback::consume_reward_inputs(
            tx,
            fence,
            request,
            callback,
            admission.carried_use,
            admission.selected_fish,
        )
        .await?
    {
        return Ok(Err(missing_payment));
    }
    let progress_event = Sha256::new()
        .chain_update(fence.character_id.as_bytes())
        .chain_update(command.game_session_id().as_bytes())
        .chain_update(command.command_id().get().to_be_bytes())
        .chain_update(callback.key.as_bytes())
        .finalize();
    if let Some(key) = &callback.world_contribution {
        let [input] = callback.take.as_slice() else {
            return Err(DurabilityError::InvalidStoredState);
        };
        let mut operation = [0; 16];
        operation.copy_from_slice(&progress_event[..16]);
        if !super::super::world_event::changes::contribute_reward(
            tx,
            owner.1,
            fence.runtime_scope.world_id(),
            key,
            input,
            operation,
        )
        .await?
        {
            return Ok(Err(QuestRefusal::StageMismatch));
        }
    }
    for progress in &callback.achievement_progress {
        if progress.key == QUEST_ITEMS.completionist {
            // Both NPC routes hold the appearance account lock and have already
            // written this purchase. Bazaar transfers Character progress but
            // keeps the addon unlocks with the account that bought them.
            let cosmetics = admission
                .native
                .cosmetics()
                .ok_or(DurabilityError::InvalidStoredState)?;
            let mut owned = 0;
            for addon in 1..=2 {
                if super::super::character_appearance::podium_cosmetic_owned(
                    tx,
                    fence.character_id,
                    cosmetics,
                    EarnedCosmetic::Addon(QUEST_ITEMS.explorer, addon),
                )
                .await?
                {
                    owned += 1;
                }
            }
            super::super::account_achievement::record_owned_progress(
                tx,
                fence.character_id,
                &progress.key,
                progress.target,
                "oteryn:quest-reward",
                &progress_event,
                owned,
            )
            .await?;
        } else {
            super::super::account_achievement::add_progress(
                tx,
                fence.character_id,
                &progress.key,
                progress.target,
                "oteryn:quest-reward",
                &progress_event,
            )
            .await?;
        }
    }
    if let Some(achievement) = achievement {
        let mut grant = achievement.clone();
        grant.source.event_id = Sha256::new()
            .chain_update(fence.character_id.as_bytes())
            .chain_update(callback.key.as_bytes())
            .finalize()
            .to_vec();
        let granter = FencedGrantingCharacter::in_transaction(tx, fence.character_id).await?;
        record_achievement_grant(tx, granter, &grant)
            .await?
            .map_err(|_| DurabilityError::InvalidStoredState)?;
    }
    let mut plan = oteryn_gameplay_quests::quest::reward_callbacks::durable_plan(callback)
        .map_err(|_| DurabilityError::InvalidStoredState)?;
    if let Some((_, outcome)) = weighted.as_ref() {
        plan["weighted_outcome"] = outcome.clone();
    }
    if !refund_eligible {
        plan["give"] = serde_json::Value::Null;
    }
    if callback.corpse_transform().is_some() {
        plan["give"] =
            serde_json::to_value(reward).map_err(|_| DurabilityError::InvalidStoredState)?;
    }
    if let Some(season) = winterlight_season {
        plan["winterlight_season"] = season.into();
    }
    if let Some(percentile) = percentile {
        // Bind the exact minted bundle, its draw and the authored alternatives
        // in the same receipt. The receipt guard checks the bundle in plan.give.
        let selected = reward.ok_or(DurabilityError::InvalidStoredState)?;
        plan["give"] =
            serde_json::to_value(selected).map_err(|_| DurabilityError::InvalidStoredState)?;
        plan["reward_percentile"] = percentile.into();
    }
    if callback.temporary_creature.is_some()
        && let Some(use_) = admission.carried_use
    {
        plan["temporary_creature_use"] = serde_json::json!({
            "source": use_.source,
            "intent_sha256": super::super::bazaar::hex(&Sha256::digest(&use_.intent)),
        });
    }
    let retained = admission
        .carried_use
        .filter(|_| callback.retains_carried_source());
    sqlx::query("INSERT INTO game_quest_reward_sources(character_id,cause_id,cause_ordinal,transition_key,plan,mint_transaction_id,grant_keys,retained_detector,detector_intent) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3::text::numeric,$4,$5,CASE WHEN $6::bytea IS NULL THEN NULL ELSE encode($6,'hex')::uuid END,$7,$8,$9)")
        .bind(fence.character_id.as_bytes().as_slice()).bind(command.game_session_id().as_bytes().as_slice()).bind(command.command_id().get().to_string()).bind(&request.transition_key).bind(plan).bind(minted.map(|i|i.to_vec())).bind(grant_keys)
        .bind(retained.map(|tool| sqlx::types::Uuid::from_bytes(tool.source)))
        .bind(retained.map(|tool| tool.intent.as_slice())).execute(&mut **tx).await?;
    if callback.key == "oteryn:quest-reward/qc-friends-melt-gold" {
        let transaction = minted.ok_or(DurabilityError::InvalidStoredState)?;
        schedule_quest_item_expiry(tx, admission.native, QUEST_ITEMS.melted_gold, transaction)
            .await?;
    }
    if let Some(decay) = &callback.mint_decay {
        let (Some(transaction), Some(reward)) = (minted, reward) else {
            return Err(DurabilityError::InvalidStoredState);
        };
        if admission
            .native
            .item_index()
            .and_then(|index| index.definition_ref("Item", &decay.target, "definition-r1"))
            .is_none()
        {
            return Err(DurabilityError::InvalidStoredState);
        }
        schedule_quest_item(
            tx,
            admission.native,
            &reward.item,
            transaction,
            i64::from(decay.duration_millis),
            Some(&decay.target),
        )
        .await?;
    }
    if callback.corpse_target.is_some() && callback.corpse_transform().is_none() {
        let (Some(proof), Some(carried)) = (admission.creature_use, admission.carried_use) else {
            return Ok(Err(QuestRefusal::StageMismatch));
        };
        let Some((_, _, permit)) = proof.corpse() else {
            return Ok(Err(QuestRefusal::StageMismatch));
        };
        if !super::quest_corpse::record(
            tx,
            fence,
            request,
            callback,
            carried,
            proof,
            permit,
            admission.native,
        )
        .await?
        {
            return Ok(Err(QuestRefusal::StageMismatch));
        }
    }
    if let Some(entrant) =
        oteryn_gameplay_quests::quest::reward_callbacks::colours_competition_entrant(&callback.key)
    {
        super::super::world_event::competition::credit_colours(
            tx,
            fence.runtime_scope.world_id(),
            entrant,
        )
        .await?;
    }
    Ok(Ok(()))
}

/// Literal world USE borrows the same admitted backpack MINT as NPC exchanges.
#[allow(
    clippy::too_many_arguments,
    reason = "binds the original world occurrence to the shared MINT participants"
)]
pub(crate) async fn give_world(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    tuple: SelectedType2Tuple,
    node: &NodeIncarnationProof,
    fence: CurrentCharacterGameplayFence,
    request: &QuestTransitionRequest,
    callback: &oteryn_gameplay_quests::quest::world_callbacks::Callback,
    admission: QuestRewardAdmission<'_>,
) -> std::result::Result<bool, DurabilityError> {
    let (super::super::quest_state::QuestCause::Use(command), Some(reward)) =
        (request.cause, callback.item_reward())
    else {
        return Ok(false);
    };
    if admission.weights.generation_digest() != admission.native.source_digest() {
        return Ok(false);
    }
    // The quest receipt returns before this draw on replay. Only the selected
    // item and its eligibility snapshot enter the mint receipt.
    let mut selected = None;
    let mut reward_draw = None;
    if let Some(pool) = &callback.effects.mount_filtered_rewards {
        use crate::domain::appearance::{
            AppearanceContent, EarnedCosmetic, EarnedCosmetics, UnlockFact,
        };
        let Some(cosmetics) = admission.native.cosmetics() else {
            return Ok(false);
        };
        if !cosmetics.mount_exists(&pool.mount) {
            return Ok(false);
        }
        let facts = super::super::character_appearance::earned_unlocks::read(
            tx,
            fence.character_id,
            &cosmetics.earned_grant_keys(),
        )
        .await
        .map_err(|_| DurabilityError::InvalidStoredState)?;
        let owns_mount = EarnedCosmetics {
            content: cosmetics,
            facts: &facts,
        }
        .fact_for(EarnedCosmetic::Mount(&pool.mount), None)
            == UnlockFact::Compatible;
        let mut eligible = pool.eligible_items(reward, owns_mount);
        let bound = i32::try_from(eligible.clone().count())
            .map_err(|_| DurabilityError::InvalidStoredState)?;
        let index: i32 = sqlx::query_scalar("SELECT floor(random() * $1::integer)::integer")
            .bind(bound)
            .fetch_one(&mut **tx)
            .await?;
        let item = eligible
            .nth(usize::try_from(index).map_err(|_| DurabilityError::InvalidStoredState)?)
            .ok_or(DurabilityError::InvalidStoredState)?;
        let mut bundle = reward.clone();
        bundle.item = item.into();
        selected = Some(bundle);
        reward_draw = Some(serde_json::json!({"owns_mount": owns_mount, "index": index}));
    }
    let reward = selected.as_ref().unwrap_or(reward);
    let claim_key = if callback.has_repeating_clock()
        || callback.storage.iter().any(|storage| storage.add.is_some())
    {
        claim::key(
            fence.character_id,
            command,
            &callback.key,
            QuestMintClaim::PaidExchange,
        )?
    } else {
        callback.key.clone()
    };
    let Ok(transaction) = mint_with_source(
        tx,
        tuple,
        node,
        fence,
        command,
        &callback.key,
        &claim_key,
        reward,
        admission,
        None,
    )
    .await?
    else {
        return Ok(false);
    };
    // The deferred reward guard reconciles every BURN against this authored
    // cost list. Reusable tools are checked by the World callback owner.
    let mut take = callback.effects.carried_inputs.clone();
    if let Some(input) = &callback.item_on_target
        && !input.reusable
    {
        take.push(
            oteryn_gameplay_quests::quest::reward_callbacks::ItemAmount {
                fluid_subtype: None,
                item: input.item.clone(),
                count: input.count,
            },
        );
    }
    take.sort_by(|left, right| left.item.cmp(&right.item));
    let mut plan = serde_json::json!({"key": callback.key, "quest": callback.quest,
        "storage": callback.storage, "take": take, "present": [], "give": reward,
        "outfit": null, "completes": callback.completes, "world_callback": callback});
    if let Some(draw) = reward_draw {
        plan["world_reward_draw"] = draw;
    }
    if !callback.state_operations.is_empty() {
        plan["state_ops"] = serde_json::to_value(&callback.state_operations)
            .map_err(|_| DurabilityError::InvalidStoredState)?;
    }
    sqlx::query("INSERT INTO game_quest_reward_sources(character_id,cause_id,cause_ordinal,transition_key,plan,mint_transaction_id,grant_keys) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3::text::numeric,$4,$5,encode($6,'hex')::uuid,ARRAY[]::text[])")
        .bind(fence.character_id.as_bytes().as_slice()).bind(command.game_session_id().as_bytes().as_slice())
        .bind(command.command_id().get().to_string()).bind(&request.transition_key).bind(plan)
        .bind(transaction.as_slice()).execute(&mut **tx).await?;
    if reward.item == QUEST_ITEMS.timed_reward {
        schedule_quest_item_expiry(tx, admission.native, &reward.item, transaction).await?;
    }
    Ok(true)
}

async fn schedule_quest_item_expiry(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    native: &NativeGameplayState,
    item: &str,
    transaction: [u8; 16],
) -> std::result::Result<(), DurabilityError> {
    use oteryn_gameplay_content::content::{
        ReferenceItemField::{Known, NotApplicable},
        ReferenceItemTemporal, ReferenceMilliseconds, ReferenceTemporalMode,
    };
    let policy = native
        .item_policy(item, "definition-r1")
        .ok_or(DurabilityError::InvalidStoredState)?;
    let Known(ReferenceItemTemporal {
        consumption_mode: Known(ReferenceTemporalMode::DurableAbsoluteDeadline),
        duration: Known(ReferenceMilliseconds(duration)),
        decay_target: NotApplicable,
        stop_duration: Known(false),
    }) = &policy.record().semantics.temporal
    else {
        return Err(DurabilityError::InvalidStoredState);
    };
    schedule_quest_item(
        tx,
        native,
        item,
        transaction,
        i64::try_from(*duration).map_err(|_| DurabilityError::InvalidStoredState)?,
        None,
    )
    .await
}

async fn schedule_quest_item(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    native: &NativeGameplayState,
    item: &str,
    transaction: [u8; 16],
    duration: i64,
    target: Option<&str>,
) -> std::result::Result<(), DurabilityError> {
    let scheduled = sqlx::query(
        "INSERT INTO game_spell_item_temporal_schedules(
            item_instance_id,source_transaction_id,source_ordinal,duration_millis,
            expires_at_unix_ms,definition_family,definition_production_key,
            definition_revision,content_digest,target_family,target_production_key,target_revision
         )
         SELECT i.item_instance_id,r.transaction_id,1,$2,r.occurred_at+$2,i.definition_family,
                i.definition_production_key,i.definition_revision_ref,$3,
                CASE WHEN $5::text IS NOT NULL THEN 'Item' END,$5,
                CASE WHEN $5 IS NOT NULL THEN 'definition-r1' END
         FROM game_reward_claim_mint_receipts r JOIN game_item_instances i USING(item_instance_id)
         WHERE r.transaction_id=$1 AND i.definition_production_key=$4",
    )
    .bind(sqlx::types::Uuid::from_bytes(transaction))
    .bind(duration)
    .bind(native.source_digest().as_slice())
    .bind(item)
    .bind(target)
    .execute(&mut **tx)
    .await?;
    if scheduled.rows_affected() != 1 {
        return Err(DurabilityError::InvalidStoredState);
    }
    Ok(())
}

#[allow(
    clippy::too_many_arguments,
    reason = "the existing MINT owner requires the same Quest, authority, content and request tuple"
)]
async fn mint_npc(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    tuple: SelectedType2Tuple,
    node: &NodeIncarnationProof,
    fence: CurrentCharacterGameplayFence,
    command: CommandRef,
    callback: &RewardCallback,
    reward: &oteryn_gameplay_quests::quest::reward_callbacks::ItemReward,
    admission: QuestRewardAdmission<'_>,
) -> QuestRewardResult<[u8; 16]> {
    // The MINT owner still permits each claim exactly once. A repeatable paid
    // exchange supplies its own stable per-command occurrence, not a bypass of
    // the claim ledger or its pending/reservation checks.
    let claim_key = if let Some(binding) = &callback.world_claim {
        if callback.counter.is_some()
            || callback.repeatable
            || callback.is_paid_exchange()
            || callback.per_occurrence_mint
        {
            return Err(DurabilityError::InvalidStoredState);
        }
        binding.key.clone()
    } else if callback.counter.is_some() {
        questpc7_counter_claim::key(
            &callback.key,
            command.game_session_id().as_bytes(),
            command.command_id().get(),
        )
    } else if callback.repeatable || callback.is_paid_exchange() {
        claim::key(
            fence.character_id,
            command,
            &callback.key,
            QuestMintClaim::PaidExchange,
        )?
    } else if callback.per_occurrence_mint || callback.corpse_transform().is_some() {
        let plan =
            serde_json::to_value(callback).map_err(|_| DurabilityError::InvalidStoredState)?;
        sqlx::query_scalar("SELECT game_quest_reward_mint_claim_key(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3::text::numeric,$4,$5)")
            .bind(fence.character_id.as_bytes().as_slice())
            .bind(command.game_session_id().as_bytes().as_slice())
            .bind(command.command_id().get().to_string()).bind(&callback.key).bind(plan)
            .fetch_one(&mut **tx).await?
    } else {
        callback.key.clone()
    };
    mint_with_source(
        tx,
        tuple,
        node,
        fence,
        command,
        &callback.key,
        &claim_key,
        reward,
        admission,
        callback.world_claim.as_ref(),
    )
    .await
}

// The completion receipt and its inbox mint share the same fenced transaction.
async fn mint_completion_kit(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    tuple: SelectedType2Tuple,
    fence: CurrentCharacterGameplayFence,
    command: CommandRef,
    native: &NativeGameplayState,
    quest: &str,
    target: u32,
) -> std::result::Result<bool, DurabilityError> {
    use crate::durability::character_inbox::{
        RewardClaimInboxError, RewardClaimInboxMintCandidate, RewardClaimInboxMintOutput,
        RewardClaimInboxMintRequest, RewardClaimInboxPlan,
    };
    let crate::foundation::RuntimeScopeRefV1::Channel {
        world_id,
        channel_id,
    } = fence.runtime_scope
    else {
        return Ok(false);
    };
    let target = format!("oteryn:item.tibia.i{target}");
    if !native
        .item_policy(&target, "definition-r1")
        .is_some_and(|policy| policy.record().admission.materializable)
    {
        return Ok(false);
    }
    let definition = TypedDefinitionRef {
        family: "Item".into(),
        production_key: QUEST_ITEMS.kit.into(),
        revision_ref: "definition-r1".into(),
    };
    let item =
        oteryn_gameplay_items::item_ref_admission::generation_inbox_item_facts(native, &definition)
            .map_err(|_| DurabilityError::InvalidStoredState)?;
    let (transaction, instance, content_revision, ruleset_revision, sim_revision): (
        String,
        String,
        String,
        String,
        String,
    ) = sqlx::query_as(
        "SELECT game_character_uuid_v7()::text,game_character_uuid_v7()::text,
            content_revision,ruleset_revision,simulation_revision
            FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .fetch_one(&mut **tx)
    .await?;
    let binding = Sha256::new()
        .chain_update(b"oteryn:quest-completion-furniture:v1\0")
        .chain_update(fence.character_id.as_bytes())
        .chain_update(quest.as_bytes())
        .chain_update(target.as_bytes())
        .finalize()
        .into();
    let result = RewardClaimInboxMintCandidate::mint_atomic_in_transaction(
        tx,
        tuple,
        fence.item_fence(),
        RewardClaimInboxPlan {
            command,
            world_id,
            channel_id,
            character_id: fence.character_id,
            transaction_id: uuid_text(&transaction)?,
            source_binding: binding,
            item_instance_ids: vec![uuid_text(&instance)?],
        },
        RewardClaimInboxMintRequest {
            claim: TypedDefinitionRef {
                family: "QuestFurniture".into(),
                production_key: quest.into(),
                revision_ref: target,
            },
            content_revision,
            ruleset_revision,
            sim_revision,
            outputs: vec![RewardClaimInboxMintOutput {
                source_line: 0,
                item,
                quantity: 1,
                key_number: None,
            }],
        },
    )
    .await;
    match result {
        Ok(_) => Ok(true),
        Err(RewardClaimInboxError::CapacityExceeded | RewardClaimInboxError::SourceRefused) => {
            Ok(false)
        }
        Err(RewardClaimInboxError::Unavailable(error)) => Err(error),
        Err(_) => Err(DurabilityError::InvalidStoredState),
    }
}

/// The typed World owner retains its original occurrence/epoch claim identity.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn mint(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    tuple: SelectedType2Tuple,
    node: &NodeIncarnationProof,
    fence: CurrentCharacterGameplayFence,
    command: CommandRef,
    callback_key: &str,
    claim: QuestMintClaim<'_>,
    reward: &oteryn_gameplay_quests::quest::reward_callbacks::ItemReward,
    admission: QuestRewardAdmission<'_>,
    native_claim: Option<&oteryn_gameplay_quests::quest::reward_callbacks::NativeClaimBinding>,
) -> std::result::Result<Option<[u8; 16]>, DurabilityError> {
    if native_claim.is_some() && !matches!(claim, QuestMintClaim::Once) {
        return Err(DurabilityError::InvalidStoredState);
    }
    let claim_key = if let Some(binding) = native_claim {
        binding.key.clone()
    } else {
        claim::key(fence.character_id, command, callback_key, claim)?
    };
    mint_with_source(
        tx,
        tuple,
        node,
        fence,
        command,
        callback_key,
        &claim_key,
        reward,
        admission,
        native_claim,
    )
    .await
    .map(std::result::Result::ok)
}

/// The mint reports one opaque stored-state error. The event names the failed step; only test
/// builds add the error text.
pub(super) fn invalid_mint(stage: &str, error: impl std::fmt::Debug) -> DurabilityError {
    use oteryn_error_codes::{FieldValue, Level, Line};
    let line = Line::new(Level::Warn, "durability", "reward_mint_invalid")
        .field("stage", FieldValue::Owned(stage.to_owned()));
    #[cfg(any(test, feature = "test-support"))]
    let line = line.field("error", FieldValue::Owned(format!("{error:?}")));
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = error;
    oteryn_error_codes::emit("oteryn-game-server", &line);
    DurabilityError::InvalidStoredState
}

#[allow(clippy::too_many_arguments)]
pub(in crate::durability) async fn mint_with_source(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    tuple: SelectedType2Tuple,
    node: &NodeIncarnationProof,
    fence: CurrentCharacterGameplayFence,
    command: CommandRef,
    key: &str,
    claim_key: &str,
    reward: &oteryn_gameplay_quests::quest::reward_callbacks::ItemReward,
    admission: QuestRewardAdmission<'_>,
    native_claim: Option<&oteryn_gameplay_quests::quest::reward_callbacks::NativeClaimBinding>,
) -> QuestRewardResult<[u8; 16]> {
    if !reward.valid_literal_text() {
        return Err(invalid_mint(key, "literal text"));
    }
    if reward.premium {
        let account: Vec<u8> = sqlx::query_scalar("SELECT uuid_send(account_id) FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid AND lifecycle=1 FOR UPDATE")
            .bind(fence.character_id.as_bytes().as_slice()).fetch_one(&mut **tx).await?;
        let account = account
            .try_into()
            .map_err(|_| DurabilityError::InvalidStoredState)?;
        if !admission.weights.wheel_premium_current(account) {
            return Ok(Err(QuestRefusal::StageMismatch));
        }
    }
    let resolve = |key: &str| {
        let id = key
            .strip_prefix("oteryn:item.tibia.i")
            .and_then(|s| s.parse::<u32>().ok())
            .ok_or_else(|| invalid_mint(key, "item key"))?;
        let policy = admission
            .native
            .item_policy_for_source_id(id)
            .ok_or_else(|| invalid_mint(key, "no item policy"))?
            .record();
        oteryn_gameplay_items::item_ref_admission::generation_item_facts(
            admission.native,
            &TypedDefinitionRef {
                family: policy.production_definition.family.clone(),
                production_key: key.into(),
                revision_ref: policy.production_definition.revision_ref.clone(),
            },
        )
        .map_err(|error| invalid_mint(key, error))
    };
    if reward.key_number.is_some() {
        use oteryn_gameplay_content::content::{ReferenceItemField, ReferenceItemType};
        let id = reward
            .item
            .strip_prefix("oteryn:item.tibia.i")
            .and_then(|id| id.parse::<u32>().ok())
            .ok_or(DurabilityError::InvalidStoredState)?;
        let policy = admission
            .native
            .item_policy_for_source_id(id)
            .ok_or(DurabilityError::InvalidStoredState)?
            .record();
        if !matches!(&policy.semantics.classification, ReferenceItemField::Known(c)
            if c.item_type == ReferenceItemField::Known(ReferenceItemType::Key))
        {
            return Ok(Err(QuestRefusal::StageMismatch));
        }
    }
    let backpack:Option<String>=sqlx::query_scalar("SELECT i.definition_production_key FROM game_item_container_slots s JOIN game_item_instances i USING(item_instance_id) WHERE s.character_id=encode($1,'hex')::uuid AND i.lifecycle=1 FOR UPDATE OF i").bind(fence.character_id.as_bytes().as_slice()).fetch_optional(&mut **tx).await?;
    let Some(backpack) = backpack else {
        return Ok(Err(QuestRefusal::RewardInventoryFull));
    };
    let (ruleset_revision,sim_revision):(String,String)=sqlx::query_as("SELECT ruleset_revision,simulation_revision FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid").bind(fence.character_id.as_bytes().as_slice()).fetch_one(&mut **tx).await?;
    let content_revision = format!(
        "sha256:{}",
        admission
            .native
            .source_digest()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    );
    let request = RewardClaimMintRequest {
        cooldown_hours: None,
        backpack_outputs: !reward.backpack_outputs.is_empty(),
        additional_items: reward
            .additional
            .iter()
            .map(|item| {
                if item.fluid_subtype.is_some() {
                    return Err(invalid_mint(key, "additional fluid"));
                }
                Ok(RewardClaimMintContent {
                    fluid_subtype: None,
                    charges_remaining: None,
                    item: resolve(&item.item)?,
                    quantity: u32::from(item.count),
                    key_number: None,
                    text: None,
                })
            })
            .collect::<std::result::Result<Vec<_>, DurabilityError>>()?,
        command,
        claim: TypedDefinitionRef {
            family: "RewardClaim".into(),
            production_key: claim_key.into(),
            revision_ref: native_claim.map_or_else(
                || content_revision.clone(),
                |binding| binding.revision.clone(),
            ),
        },
        source_placement: key.into(),
        item: resolve(&reward.item)?,
        quantity: u32::from(reward.count),
        contents: (if reward.backpack_outputs.is_empty() {
            &reward.contents
        } else {
            &reward.backpack_outputs
        })
        .iter()
        .enumerate()
        .map(|(index, i)| {
            if i.fluid_subtype.is_some() {
                use oteryn_gameplay_content::content::{ReferenceItemField, ReferenceItemFluid};
                let policy = admission
                    .native
                    .item_policy(&i.item, "definition-r1")
                    .ok_or(DurabilityError::InvalidStoredState)?;
                if !matches!(
                    &policy.record().semantics.fluid,
                    ReferenceItemField::Known(ReferenceItemFluid {
                        fluid_type: ReferenceItemField::NotApplicable
                    })
                ) {
                    return Err(DurabilityError::InvalidStoredState);
                }
            }
            Ok(RewardClaimMintContent {
                fluid_subtype: i.fluid_subtype,
                charges_remaining: None,
                item: resolve(&i.item)?,
                quantity: u32::from(i.count),
                key_number: None,
                text: reward
                    .text
                    .as_ref()
                    .and_then(|text| text.content(index))
                    .map(str::to_owned),
            })
        })
        .collect::<std::result::Result<Vec<_>, DurabilityError>>()?,
        root_text: reward
            .text
            .as_ref()
            .and_then(|text| text.root())
            .map(str::to_owned),
        root_fluid_subtype: None,
        root_charges_remaining: None,
        backpack: resolve(&backpack)?,
        content_revision,
        ruleset_revision,
        sim_revision,
        achievement: None,
        quest_transition: None,
        key_number: reward.key_number,
    };
    validate_request(&request).map_err(|error| invalid_mint("request", error))?;
    let binding = intent_binding(&request, fence.character_id)
        .map_err(|error| invalid_mint("binding", error))?;
    let (world, channel) =
        scope_of(&fence.item_fence()).map_err(|error| invalid_mint("scope", error))?;
    let row=sqlx::query("SELECT game_character_uuid_v7()::text AS transaction_id,game_character_uuid_v7()::text AS event_id,game_character_uuid_v7()::text AS item_instance_id,floor(extract(epoch FROM statement_timestamp())*1000)::bigint AS occurred_at").fetch_one(&mut **tx).await?;
    let reservation = Reservation {
        character_id: fence.character_id,
        world_id: *world.as_bytes(),
        channel_id: *channel.as_bytes(),
        transaction_id: uuid_text(row.try_get("transaction_id")?)?,
        event_id: uuid_text(row.try_get("event_id")?)?,
        item_instance_id: uuid_text(row.try_get("item_instance_id")?)?,
        occurred_at_unix_ms: row.try_get("occurred_at")?,
        work_units_used: 0,
    };
    let destination = match admit(tx, node, &fence.item_fence(), &request, &reservation).await? {
        Ok((destination, _)) => Some(destination),
        Err(RewardClaimMintError::Refused(
            RewardClaimRefusal::MainBackpackFull | RewardClaimRefusal::NoMainBackpack,
        )) => None,
        Err(RewardClaimMintError::Refused(_)) => return Ok(Err(QuestRefusal::StageMismatch)),
        Err(error) => return Err(invalid_mint("admission", error)),
    };
    match contents::check_capacity(
        tx,
        fence.character_id,
        reservation.world_id,
        &request,
        admission.weights,
    )
    .await?
    {
        Ok(()) => {}
        Err(RewardClaimMintError::Refused(RewardClaimRefusal::CarryingCapacity)) => {
            return Ok(Err(QuestRefusal::RewardTooHeavy));
        }
        Err(RewardClaimMintError::Refused(_)) => return Ok(Err(QuestRefusal::StageMismatch)),
        Err(error) => return Err(invalid_mint("capacity", error)),
    }
    let Some(destination) = destination else {
        return Ok(Err(QuestRefusal::RewardInventoryFull));
    };
    insert_reservation(tx, &request, &binding, &reservation).await?;
    sqlx::query("UPDATE game_reward_claim_mint_reservations SET work_units_used=1 WHERE game_session_id=encode($1,'hex')::uuid AND command_id=$2::text::numeric").bind(command.game_session_id().as_bytes().as_slice()).bind(command.command_id().get().to_string()).execute(&mut **tx).await?;
    let frozen = FrozenClaim {
        request,
        character_id: fence.character_id,
        transaction_id: reservation.transaction_id,
        event_id: reservation.event_id,
        item_instance_id: reservation.item_instance_id,
        occurred_at_unix_ms: reservation.occurred_at_unix_ms,
        intent_binding: binding,
    };
    let message = claim_message(&frozen, &reservation, &fence.item_fence(), destination);
    let envelope = audit::encode_reward_claim_mint_event(
        RewardClaimMintEventIdentity {
            event_id: frozen.event_id,
            transaction_id: frozen.transaction_id,
            occurred_at_unix_ms: frozen.occurred_at_unix_ms,
            channel_id: reservation.channel_id,
            server_build_id: SERVER_BUILD_ID,
        },
        message,
        tuple.tuple(),
    )
    .map_err(|error| invalid_mint("event", error))?;
    apply_claim(tx, &frozen, &reservation, destination, &envelope, tuple).await?;
    Ok(Ok(reservation.transaction_id))
}

/// Serialize paid reservations with other appearance grants using the caller's
/// account lock. The enclosing quest transaction rolls back on any refusal.
async fn apply_account_reservation(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    account: sqlx::types::Uuid,
    character: crate::domain::CharacterId,
    reservation: &AccountReservation,
) -> std::result::Result<bool, DurabilityError> {
    let key = reservation.key();
    // A reset, a finalized character deletion or a transfer to another
    // account releases the old payment's reservation. The timer itself
    // never expires a valid payment; the donor permits a later collection.
    sqlx::query(
        "DELETE FROM game_quest_account_reservations r
         WHERE r.account_id=$1 AND r.reservation_key=$2 AND NOT EXISTS (
             SELECT 1 FROM game_character_quest_tracks t
             JOIN game_character_roots c USING(character_id)
             WHERE t.character_id=r.character_id AND t.track_key=r.pending_track
               AND t.value=r.pending_value AND c.account_id=r.account_id AND c.lifecycle<>4
         )",
    )
    .bind(account)
    .bind(key)
    .execute(&mut **tx)
    .await?;
    let character = character.as_bytes().as_slice();
    match reservation {
        AccountReservation::Start {
            track,
            pending_value,
            ..
        } => {
            let inserted = sqlx::query(
                "INSERT INTO game_quest_account_reservations
                 (account_id,reservation_key,character_id,pending_track,pending_value)
                 VALUES ($1,$2,encode($3,'hex')::uuid,$4,$5)
                 ON CONFLICT (account_id,reservation_key) DO NOTHING",
            )
            .bind(account)
            .bind(key)
            .bind(character)
            .bind(track)
            .bind(pending_value)
            .execute(&mut **tx)
            .await?;
            Ok(inserted.rows_affected() == 1)
        }
        AccountReservation::Finish { .. } => {
            sqlx::query(
                "DELETE FROM game_quest_account_reservations
                 WHERE account_id=$1 AND reservation_key=$2 AND character_id=encode($3,'hex')::uuid",
            )
            .bind(account)
            .bind(key)
            .bind(character)
            .execute(&mut **tx)
            .await?;
            Ok(sqlx::query_scalar(
                "SELECT NOT EXISTS (SELECT 1 FROM game_quest_account_reservations
                 WHERE account_id=$1 AND reservation_key=$2)",
            )
            .bind(account)
            .bind(key)
            .fetch_one(&mut **tx)
            .await?)
        }
    }
}
