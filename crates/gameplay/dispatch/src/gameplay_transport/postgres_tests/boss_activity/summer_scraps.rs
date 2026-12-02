//! Native boss reward acquisition with an isolated admission room and unchanged loot.
use super::*;
use oteryn_gameplay_encounters::bosses::reward_chest::{
    FrozenBossContribution, RewardParticipation, contribution_loot_factors,
};
use oteryn_protocol_oteryn::boss_difficulty::{Reply, Request};

pub(super) const ITEM: &str = "oteryn:item.tibia.i54640";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Fight {
    pub creature: &'static str,
    pub level: u16,
}

pub(super) fn source_boss(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    creature: &str,
) -> TestResult<(String, crate::foundation::CompiledCreaturePolicy)> {
    let native = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .ok_or("native Summer generation")?;
    let policy = native
        .policies()
        .policies()
        .iter()
        .find(|policy| policy.definition_key == creature && policy.reward_boss == Some(true))
        .ok_or("native Summer reward-boss policy")?;
    let row = native.reward_table().row(creature).map_err(debug)?;
    let key = row.boss.as_ref().map_or(creature, |boss| boss.key.as_str());
    Ok((key.to_owned(), policy.as_ref().clone()))
}

pub(super) fn positive_roll_instance(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    world: crate::foundation::WorldId,
    policy: &crate::foundation::CompiledCreaturePolicy,
    creature: &str,
) -> TestResult<u8> {
    let native = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .ok_or("native Summer generation")?;
    let row = native.reward_table().row(creature).map_err(debug)?;
    let table = row
        .loot_table_ref
        .as_ref()
        .ok_or("native Summer loot ref")?;
    let character = fixture::id(41);
    let factor = contribution_loot_factors(&[FrozenBossContribution {
        character,
        contribution: RewardParticipation {
            damage_dealt: u64::try_from(policy.maximum_health)?,
            damage_received: 0,
            healing_others: 0,
        },
    }])[0];
    // Exercise a true positive roll on both sides of the gate. Only the
    // fixture's Instance identity varies. Actor and scope generations are
    // checked immediately after the fresh room's first spawn.
    for tag in 88..=200 {
        let scope = RuntimeScopeRefV1::instance(world, fixture::id(tag)).map_err(debug)?;
        let death =
            crate::durability::boss_encounter::reward_chest::scoped_death_id(scope, 1, 1, 1);
        let plan = oteryn_gameplay_items::loot_plan::plan_boss_loot(
            death,
            character,
            table,
            &row.loot_table,
            factor,
            true,
        )?;
        if plan
            .entries
            .iter()
            .any(|entry| entry.item.production_key == ITEM)
        {
            return Ok(tag);
        }
    }
    Err(format!("{creature} needs a positive scrap occurrence from its pinned loot table").into())
}

pub(super) async fn enter_and_claim(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    boss: &str,
    policy: &crate::foundation::CompiledCreaturePolicy,
    level: u16,
) -> TestResult {
    let character = admitted
        .item_fence
        .ok_or("source Character fence")?
        .character_id;
    // Only prior unlock history is fixture state. Selection, the current
    // victory, loot rolls, entitlement and collection all use normal owners.
    sqlx::query(
        "INSERT INTO game_character_boss_difficulty_records(character_id,boss_key,highest_defeated)
         VALUES(encode($1,'hex')::uuid,$2,$3)",
    )
    .bind(character.as_bytes().as_slice())
    .bind(boss)
    .bind(i16::try_from(level - 1)?)
    .execute(&h.pool)
    .await?;
    let Reply::Window {
        context,
        unlocked_max,
        ..
    } = super::difficulty::action(
        owner,
        admitted,
        Request::OpenWithProgress {
            boss_key: boss.into(),
        },
    )
    .await?
    else {
        return Err("Summer difficulty selection window".into());
    };
    assert_eq!(unlocked_max, level);
    let old = admitted.game_session_id;
    assert_eq!(
        super::difficulty::action(
            owner,
            admitted,
            Request::Start {
                context,
                difficulty: level
            }
        )
        .await?,
        Reply::Closed { context }
    );
    assert_ne!(admitted.game_session_id, old);
    let difficulty: i16 = sqlx::query_scalar("SELECT difficulty FROM game_boss_room_activities")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(difficulty, i16::try_from(level)?);
    let instance = owner
        .resolve_runtime_view(*admitted)
        .await
        .map_err(|_| "Summer Instance owner")?
        .ok_or("current Summer Instance owner")?;
    super::rewards::settle_and_collect(
        h,
        owner,
        &instance,
        *admitted,
        policy,
        super::rewards::RewardExpectations {
            late: false,
            require_corpse: false,
            radiant_scraps: Some(level >= 5),
        },
    )
    .await
}
