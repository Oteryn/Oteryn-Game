//! Guild membership and the private roster boundary.
use super::super::fixture::{Harness, debug, id};
use super::TestResult;
use super::support::{self, Case};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_runtime::guild::{self, CommandStatus, GuildCommand, GuildReply, guild as wire};
use wire::{GuildQuery, GuildQueryResult};

#[test]
fn member_sees_own_guild_but_cannot_browse_another_roster_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    support::scenario(Case::S03)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query("INSERT INTO game_guilds(guild_id,world_id,name,state,formation_deadline,vice_deficit_since,revision,created_at) VALUES(encode($1,'hex')::uuid,encode($3,'hex')::uuid,'Home Guild',2,9999999999999,1,1,1),(encode($2,'hex')::uuid,encode($3,'hex')::uuid,'Private Guild',2,9999999999999,1,1,1)")
        .bind(id(90).as_slice()).bind(id(91).as_slice()).bind(id(42).as_slice())
        .execute(&mut *tx).await?;
    sqlx::query(
        "INSERT INTO game_guild_ranks(guild_id,level,name)
         SELECT guild_id,level,name
         FROM (VALUES (encode($1,'hex')::uuid),(encode($2,'hex')::uuid)) AS guilds(guild_id)
         CROSS JOIN (VALUES (1,'Leader'),(2,'Vice Leader'),(3,'Member')) AS ranks(level,name)",
    )
    .bind(id(90).as_slice())
    .bind(id(91).as_slice())
    .execute(&mut *tx)
    .await?;
    sqlx::query("INSERT INTO game_guild_members(character_id,guild_id,rank_level,title,joined_at) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,'Founder',1)")
        .bind(id(41).as_slice()).bind(id(90).as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;

    support::with_client(
        owner,
        admitted,
        oteryn_protocol_oteryn::CharacterId::decode(&id(41)).map_err(debug)?,
        async |mut client| {
            let own = GuildCommand::Query(GuildQuery::Own);
            let GuildReply::Query {
                status: CommandStatus::Accepted,
                result: Some(GuildQueryResult::Own(Some(summary))),
            } = guild::send(&mut client, &own).await?
            else {
                return Err("client could not see its guild".into());
            };
            assert_eq!(
                (
                    summary.guild,
                    summary.name.as_str(),
                    summary.own_rank,
                    summary.title.as_str()
                ),
                (id(90), "Home Guild", 1, "Founder")
            );
            let private = GuildCommand::Query(GuildQuery::Roster {
                guild: id(91),
                after: None,
            });
            assert_eq!(
                guild::send(&mut client, &private).await?,
                GuildReply::Query {
                    status: CommandStatus::Rejected,
                    result: None
                },
            );
            Ok(())
        },
    )
    .await?;
    let row: (Vec<u8>, i16, String) = sqlx::query_as(
        "SELECT uuid_send(guild_id),rank_level,title FROM game_guild_members WHERE character_id=encode($1,'hex')::uuid",
    ).bind(id(41).as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(row, (id(90).to_vec(), 1, "Founder".into()));
    Ok(())
}
