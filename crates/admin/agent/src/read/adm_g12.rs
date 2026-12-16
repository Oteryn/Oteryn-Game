//! Read the current native inputs for a scoped moderation plan.
use super::{
    Config, E, GuildDisbandImpact, GuildGetParams, HouseGetParams, HouseModerationImpact,
    Operation, Policy, Target, db_error,
};
use sqlx::{PgConnection, types::Json};

pub(crate) fn available<'a>(
    config: &'a Config,
    policy: &'a Policy,
    connected: bool,
) -> impl Iterator<Item = String> + 'a {
    [Operation::GuildGet, Operation::HouseGet]
        .into_iter()
        .filter(move |op| {
            connected
                && config.environment_trust.is_some()
                && policy.operations.get(op.name()).is_some_and(|rule| {
                    config
                        .worlds
                        .iter()
                        .any(|world| rule.worlds.contains(world))
                })
        })
        .map(|op| op.name().into())
}

pub(super) async fn guild(
    conn: &mut PgConnection,
    target: &Target,
    worlds: &[String],
    params: GuildGetParams,
) -> Result<GuildDisbandImpact, E> {
    let Json(impact) =
        sqlx::query_scalar("SELECT game_guild_admin_plan_read($1::text::uuid,$2::text::uuid)")
            .bind(world(target, worlds)?)
            .bind(params.guild_id.as_str())
            .fetch_one(conn)
            .await
            .map_err(read_error)?;
    Ok(impact)
}

pub(super) async fn house(
    conn: &mut PgConnection,
    target: &Target,
    worlds: &[String],
    params: HouseGetParams,
) -> Result<HouseModerationImpact, E> {
    let Json(impact) =
        sqlx::query_scalar("SELECT game_house_admin_plan_read($1::text::uuid,$2,$3::text::uuid)")
            .bind(world(target, worlds)?)
            .bind(&params.house_key)
            .bind(params.offer_id.as_ref().map(|id| id.as_str()))
            .fetch_one(conn)
            .await
            .map_err(read_error)?;
    Ok(impact)
}

fn world<'a>(target: &'a Target, worlds: &[String]) -> Result<&'a str, E> {
    target
        .world_id
        .as_deref()
        .filter(|id| worlds.iter().any(|world| world == id))
        .ok_or(E::AdmTargetNotFound)
}

fn read_error(error: sqlx::Error) -> E {
    let code = error.as_database_error().and_then(|db| db.code());
    match code.as_deref() {
        Some("OH901" | "OG901") => E::AdmTargetNotFound,
        Some("OH904" | "OG904") => E::AdmPreconditionFailed,
        Some("54000") => E::AdmLimitExceeded,
        _ => db_error(error),
    }
}
