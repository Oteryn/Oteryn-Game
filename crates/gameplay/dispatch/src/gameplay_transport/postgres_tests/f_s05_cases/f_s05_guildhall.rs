use super::super::fixture::{Harness, debug, id, run};
use super::super::guild_wire_fixtures::{exchange, lost_ack};
use super::super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::domain::{CharacterId, guild::GuildId};
use crate::durability::{fresh_admission::FreshAdmissionStore, guild_chat_fixture as seed};
use crate::foundation::CharacterLease;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use crate::gameplay_transport::item_fence_of;
use crate::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator;
use oteryn_protocol_oteryn::CommandStatus;
use oteryn_protocol_oteryn::guild::decode_guild_intent_result;
use oteryn_protocol_oteryn::house::{
    COMMAND_TYPE_GUILDHALL_LEADERSHIP, GuildhallLeadershipIntent, encode_guildhall_leadership,
};

const HALL: &str = "oteryn:content.house.bamboo_fortress";

async fn access(h: &Harness, character: [u8; 16], guild: GuildId) -> TestResult<(String, String)> {
    Ok(sqlx::query_as(
        "SELECT role,guild_revisions->>encode($4,'hex')::uuid::text
         FROM game_house_access(encode($1,'hex')::uuid,$2,encode($3,'hex')::uuid)",
    )
    .bind(id(42).as_slice())
    .bind(HALL)
    .bind(character.as_slice())
    .bind(guild.as_bytes().as_slice())
    .fetch_one(&h.pool)
    .await?)
}

async fn hall_title(h: &Harness) -> TestResult<(Vec<u8>, String, i64)> {
    Ok(sqlx::query_as(
        "SELECT uuid_send(owner_guild_id),ownership_revision::text,
          (SELECT count(*) FROM game_house_bids b JOIN game_house_auctions a USING(auction_id) WHERE a.house_key=$1)
         FROM game_house_ownership WHERE house_key=$1",
    )
    .bind(HALL)
    .fetch_one(&h.pool)
    .await?)
}

#[test]
fn f_s05_guildhall_leadership_replay_updates_projected_owner_once() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::super::item_look_fixtures::large_stack(scenario)
}

fn scenario() -> TestResult {
    run(async |admin| {
        reset();
        let h = Harness::create_with_admission_seed(admin, "f_s05_guildhall", true, false).await?;
        h.run_case(async |h| {
            prepare_current_session(h).await?;
            let guild = GuildId::from_bytes(id(85)).map_err(debug)?;
            let leader = CharacterId::from_bytes(id(41)).map_err(debug)?;
            for (n, name) in [(90, "Fixture Vice"), (91, "Fixture Member")] {
                let character = CharacterId::from_bytes(seed::sid(n, 1)).map_err(debug)?;
                let account = seed::sid(n, 2);
                seed::historical_character(&h.pool, n, character, account, id(42), name).await?;
            }

            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let deps = Dependencies::new()?;
            let gate = SpellPremiumCoordinator::new(
                std::sync::Arc::default(),
                None,
                None,
                Some(h.root.clone()),
            );
            let mut owner = deps.owner(h, &authority);
            owner.premium_coordinator = Some(&gate);
            deps.initialize(&owner).await;
            let digest = {
                let mut runtime = owner.runtime.lock().await;
                runtime
                    .initialize_first_entry_position(deps.actor)
                    .map_err(debug)?;
                runtime
                    .bind_attacker_lease(
                        deps.actor,
                        deps.admitted.game_session_id,
                        CharacterLease::new(
                            crate::foundation::CharacterId::decode(&id(41)).map_err(debug)?,
                            2,
                        )
                        .map_err(debug)?,
                    )
                    .map_err(debug)?;
                runtime.content_pin().server_artifact_digest()
            };

            // Retained, already-acquired hall. The live resignation still runs with all guards.
            let mut tx = h.pool.begin().await?;
            sqlx::query("SET LOCAL session_replication_role=replica")
                .execute(&mut *tx)
                .await?;
            seed::initial_guild_on_connection(
                &mut tx,
                guild,
                id(42),
                "Fixture Hall Guild",
                leader,
                id(40),
            )
            .await?;
            for (n, rank) in [(90, 2_i16), (91, 3_i16)] {
                sqlx::query(
                    "INSERT INTO game_guild_members(character_id,guild_id,rank_level,title,joined_at)
                    VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,'',1)",
                )
                .bind(seed::sid(n, 1).as_slice())
                .bind(guild.as_bytes().as_slice())
                .bind(rank)
                .execute(&mut *tx)
                .await?;
            }
            sqlx::query("INSERT INTO game_account_guild_leadership VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid)")
                .bind(seed::sid(90, 2).as_slice()).bind(guild.as_bytes().as_slice()).bind(seed::sid(90, 1).as_slice())
                .execute(&mut *tx).await?;
            sqlx::query("INSERT INTO game_house_properties(world_id,house_key,kind,state,rent_gold,content_digest,owner_guild_id,ownership_generation,revision,acl_revision,acquisition_receipt_ref,paid_until)
                 VALUES(encode($1,'hex')::uuid,$2,'guildhall',3,100,$3,encode($4,'hex')::uuid,2,2,1,encode($5,'hex')::uuid,clock_timestamp()+interval '30 days')")
                .bind(id(42).as_slice()).bind(HALL).bind(digest.as_slice()).bind(guild.as_bytes().as_slice()).bind(id(86).as_slice())
                .execute(&mut *tx).await?;
            sqlx::query("INSERT INTO game_house_ownership(world_id,house_key,ownership_revision,acquisition_receipt_ref,owner_guild_id)
                 SELECT world_id,house_key,2,acquisition_receipt_ref,owner_guild_id FROM game_house_properties WHERE house_key=$1")
                .bind(HALL).execute(&mut *tx).await?;
            tx.commit().await?;

            let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(deps.admitted.game_session_id)
                .await?;
            let mut admitted = deps.admitted;
            admitted.first_entry = FirstEntryOutcome::Positioned;
            admitted.item_fence = item_fence_of(current);
            admitted.continuity.selected_capabilities =
                SelectedCapabilities::select(owner.offered_capabilities(), &[6, 40, 49, 55, 59, 99])
                    .ok_or("Guildhall selection")?;
            let title = hall_title(h).await?;
            let successor = seed::sid(90, 1);
            assert_eq!(
                access(h, id(41), guild).await?,
                ("OWNER".into(), "1".into())
            );
            assert_eq!(
                access(h, successor, guild).await?,
                ("SUBOWNER".into(), "1".into())
            );

            let kind = COMMAND_TYPE_GUILDHALL_LEADERSHIP;
            for (target, revision, code) in [(seed::sid(91, 1), 1, 2), (successor, 2, 13)] {
                let request = encode_guildhall_leadership(GuildhallLeadershipIntent {
                    guild: *guild.as_bytes(),
                    successor: target,
                    expected_revision: revision,
                })
                .map_err(debug)?;
                let command = admitted.continuity.next_command_id;
                let (status, reply) = exchange(&owner, &mut admitted, command, kind, &request).await?;
                assert_eq!(status, CommandStatus::Accepted);
                let reply = decode_guild_intent_result(&reply).map_err(debug)?;
                assert_eq!(
                    (reply.code, reply.revision),
                    (code, Some(1)),
                    "successor {target:?}, revision {revision}"
                );
                assert_eq!(hall_title(h).await?, title);
                assert_eq!(
                    access(h, id(41), guild).await?,
                    ("OWNER".into(), "1".into())
                );
            }

            let request = encode_guildhall_leadership(GuildhallLeadershipIntent {
                guild: *guild.as_bytes(),
                successor,
                expected_revision: 1,
            })
            .map_err(debug)?;
            let payload = lost_ack(
                &owner,
                admitted,
                kind,
                &request,
                &h.pool,
                "game_guild_operations",
            )
            .await?;
            let receipt = decode_guild_intent_result(&payload).map_err(debug)?;
            assert_eq!(
                (receipt.code, receipt.guild, receipt.revision),
                (1, *guild.as_bytes(), Some(2))
            );
            assert_eq!(
                access(h, successor, guild).await?,
                ("OWNER".into(), "2".into())
            );
            assert_eq!(
                access(h, id(41), guild).await?,
                ("SUBOWNER".into(), "2".into())
            );
            assert_eq!(hall_title(h).await?, title);

            drop(owner);
            drop(authority);
            drop(seal);
            Ok(())
        }).await?;
        println!(
            "POSTGRES_CASE_COMPLETED f_s05_guildhall_leadership_replay_updates_projected_owner_once"
        );
        Ok(())
    })
}
