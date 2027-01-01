//! Dirty-water catch admission joins the existing fenced craft transaction and mint owner.
use super::*;
use oteryn_gameplay_world_change::contribution::{
    LakeState, PERSONAL_CATCH_INTERVAL_MS, can_catch_shimmer,
};

pub(super) struct Catch {
    pub yield_item: Option<u16>,
    pub caught_at: Option<i64>,
}

pub(super) async fn prepare(
    tx: &mut super::super::item_mint_audit::Type2Transaction<'_>,
    fence: CurrentCharacterItemFence,
    gathering: &GatheringCraft,
) -> Result<Option<Catch>, DurabilityError> {
    if !(TWISTED.water_first..=TWISTED.water_last).contains(&gathering.mutation.before)
        || ![
            oteryn_gameplay_items::fishing::FISHING_ROD,
            TWISTED.mechanical_rod,
        ]
        .contains(&gathering.mutation.tool_key.as_str())
        || gathering.mutation.after != gathering.mutation.before - 3
        || gathering.attempt.after.map(u32::from) != Some(gathering.mutation.after)
        || !gathering.attempt.consumes_bait
        || gathering
            .attempt
            .yield_item
            .is_some_and(|id| ![TWISTED.bones, TWISTED.rare].contains(&id))
        || gathering.mutation.decay != vec![(gathering.mutation.before, TWISTED.recovery_ms)]
    {
        return Ok(None);
    }
    let Ok(epoch) = u64::try_from(gathering.scope.reset_epoch) else {
        return Ok(None);
    };
    let world = fence.runtime_scope.world_id();
    let Some(in_lake) = is_lake_placement(gathering) else {
        return Ok(None);
    };
    if in_lake || gathering.mutation.tool_key == oteryn_gameplay_items::fishing::FISHING_ROD {
        let Some(day) = super::super::world_event::changes::load(tx, world, epoch).await? else {
            return Ok(None);
        };
        if day.lake_state == LakeState::Clean || !matches_water(gathering, day.lake_state) {
            return Ok(None);
        }
    }
    let mut catch = Catch {
        yield_item: gathering.attempt.yield_item,
        caught_at: None,
    };
    if catch.yield_item == Some(TWISTED.rare) {
        // assert_current_equipment_in_transaction already holds the Character root;
        // every session/channel for this Character therefore serializes this cooldown.
        let last: Option<i64> = sqlx::query_scalar(
            "SELECT last_catch_at FROM game_twisted_water_catches \
             WHERE character_id=encode($1,'hex')::uuid FOR UPDATE",
        )
        .bind(fence.character_id.as_bytes().as_slice())
        .fetch_optional(&mut ***tx)
        .await?;
        let now: i64 =
            sqlx::query_scalar("SELECT (extract(epoch FROM clock_timestamp())*1000)::bigint")
                .fetch_one(&mut ***tx)
                .await?;
        if can_catch_shimmer(now, last) && claim_shimmer(tx, fence, now).await? {
            catch.caught_at = Some(now);
        } else {
            // Crystal fishing.lua:119-126: a restricted rare catch becomes fishbones.
            catch.yield_item = Some(TWISTED.bones);
        }
    }
    Ok(Some(catch))
}

async fn claim_shimmer(
    tx: &mut super::super::item_mint_audit::Type2Transaction<'_>,
    fence: CurrentCharacterItemFence,
    now: i64,
) -> Result<bool, DurabilityError> {
    // The enclosing craft commits the reservation with the terrain receipt and mint.
    let claimed = sqlx::query_scalar::<_, bool>(
        "WITH claimed AS (
            INSERT INTO game_fishing_shimmer_cooldowns(character_id,available_at)
            VALUES(encode($1,'hex')::uuid,to_timestamp($2::bigint / 1000.0)
                   + $3::bigint * interval '1 millisecond')
            ON CONFLICT(character_id) DO UPDATE SET available_at=EXCLUDED.available_at
            WHERE game_fishing_shimmer_cooldowns.available_at <= to_timestamp($2::bigint / 1000.0)
            RETURNING 1
         ) SELECT EXISTS(SELECT 1 FROM claimed)",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .bind(now)
    .bind(PERSONAL_CATCH_INTERVAL_MS)
    .fetch_one(&mut ***tx)
    .await?;
    Ok(claimed)
}

pub(super) async fn record(
    tx: &mut super::super::item_mint_audit::Type2Transaction<'_>,
    fence: CurrentCharacterItemFence,
    transaction: &str,
    caught_at: i64,
) -> Result<(), DurabilityError> {
    sqlx::query(
        "INSERT INTO game_twisted_water_catches(character_id,world_id,last_catch_at,transaction_id) \
         VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,$4::uuid) \
         ON CONFLICT(character_id) DO UPDATE SET last_catch_at=EXCLUDED.last_catch_at, \
         world_id=EXCLUDED.world_id, transaction_id=EXCLUDED.transaction_id",
    )
    .bind(fence.character_id.as_bytes().as_slice())
    .bind(fence.runtime_scope.world_id().as_bytes().as_slice())
    .bind(caught_at)
    .bind(transaction)
    .execute(&mut ***tx)
    .await?;
    Ok(())
}

fn is_lake_placement(gathering: &GatheringCraft) -> Option<bool> {
    let key = u64::from_be_bytes(gathering.mutation.placement.get(32..)?.try_into().ok()?);
    if key >> 48 != 0 {
        return None;
    }
    let x = ((key >> 32) & 0xffff) as u16;
    let y = ((key >> 16) & 0xffff) as u16;
    Some((key >> 8) as u8 == 7 && LakeState::contains(x, y, -7))
}

fn matches_water(gathering: &GatheringCraft, state: LakeState) -> bool {
    is_lake_placement(gathering) == Some(true)
        && (u32::from(state.water()) == gathering.mutation.before
            || (state != LakeState::Clean
                && u32::from(state.water() - 3) == gathering.mutation.before))
}

pub(super) async fn deposit(
    tx: &mut super::super::item_mint_audit::Type2Transaction<'_>,
    fence: CurrentCharacterItemFence,
    gathering: &GatheringCraft,
    transaction: &str,
) -> Result<bool, DurabilityError> {
    use super::super::world_event::changes::{self, ContributionWrite};
    use oteryn_gameplay_world_change::owner::ContributionKind;
    let Ok(epoch) = u64::try_from(gathering.scope.reset_epoch) else {
        return Ok(false);
    };
    let world = fence.runtime_scope.world_id();
    let Some(day) = changes::load(tx, world, epoch).await? else {
        return Ok(false);
    };
    if !matches_water(gathering, day.lake_state) {
        return Ok(false);
    }
    let expired: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM game_spell_field_temporal_schedules
         WHERE item_instance_id=encode($1,'hex')::uuid AND source_ordinal=0 AND source_stage=4
           AND expires_at_unix_ms<=floor(extract(epoch FROM statement_timestamp())*1000)::bigint)",
    )
    .bind(gathering.mutation.tool.as_slice())
    .fetch_one(&mut ***tx)
    .await?;
    if expired {
        return Ok(false);
    }

    Ok(matches!(
        changes::contribute_fenced(
            tx,
            world,
            epoch,
            super::super::item_mint::uuid_text(transaction)?,
            ContributionKind::Corpses,
            1,
        )
        .await?,
        ContributionWrite::Applied(_)
    ))
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Twisted {
    water_first: u32,
    water_last: u32,
    mechanical_rod: &'static str,
    bones: u16,
    rare: u16,
    recovery_ms: i64,
}

// Invalid embedded content is a build defect.
#[allow(clippy::expect_used)]
static TWISTED: std::sync::LazyLock<Twisted> = std::sync::LazyLock::new(|| {
    serde_json::from_str(include_str!(
        "../../../../../../content/craft/twisted-waters.json"
    ))
    .expect("invalid craft/twisted-waters.json")
});

#[test]
fn loads_twisted() {
    assert!(TWISTED.water_first <= TWISTED.water_last && TWISTED.recovery_ms > 0);
}
