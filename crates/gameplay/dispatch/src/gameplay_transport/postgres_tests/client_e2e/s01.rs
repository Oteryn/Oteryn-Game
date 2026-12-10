//! Leaving a party updates the party view and removes durable membership.
use super::super::fixture::{Harness, debug, id};
use super::TestResult;
use super::support::{self, Case};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_runtime::party::{self, CommandStatus, PartyCommand, party as wire};
use wire::{PartyDisposition, PartyIntent, decode_party_result};

#[test]
fn party_view_clears_after_leaving_and_nonmember_kick_is_refused_postgres() -> TestResult {
    support::scenario(Case::S01)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("INSERT INTO game_parties(party_id,world_id,leader_character_id,revision,next_seq) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,1,2)")
        .bind(id(90).as_slice()).bind(id(42).as_slice()).bind(id(41).as_slice())
        .execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_party_members(character_id,party_id,seq,presence_state,presence_channel_id) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,1,encode($3,'hex')::uuid)")
        .bind(id(41).as_slice()).bind(id(90).as_slice()).bind(id(43).as_slice())
        .execute(&mut *tx).await?;
    tx.commit().await?;

    support::with_client(
        owner,
        admitted,
        oteryn_protocol_oteryn::CharacterId::decode(&id(41)).map_err(debug)?,
        async |mut client| {
            let response = party::send(&mut client, &PartyCommand::query()).await?;
            let before = decode_party_result(&response.view.ok_or("party view")?).map_err(debug)?;
            assert_eq!(before.members.len(), 1);
            assert!(before.members[0].leader);

            let leave = PartyCommand::intent(PartyIntent::Leave).map_err(debug)?;
            let response = party::send(&mut client, &leave).await?;
            assert_eq!(response.status, CommandStatus::Accepted);
            assert_eq!(
                decode_party_result(&response.operation)
                    .map_err(debug)?
                    .disposition,
                PartyDisposition::Ok
            );
            let after = decode_party_result(&response.view.ok_or("party view after leave")?)
                .map_err(debug)?;
            assert!(after.members.is_empty());

            let kick = PartyCommand::intent(PartyIntent::Kick(1)).map_err(debug)?;
            let refused = party::send(&mut client, &kick).await?;
            assert_eq!(
                decode_party_result(&refused.operation)
                    .map_err(debug)?
                    .disposition,
                PartyDisposition::NotMember
            );
            Ok(())
        },
    )
    .await?;
    assert_eq!(
        support::count(h, "SELECT count(*) FROM game_party_members").await?,
        0
    );
    assert_eq!(
        support::count(h, "SELECT count(*) FROM game_parties").await?,
        0
    );
    Ok(())
}
