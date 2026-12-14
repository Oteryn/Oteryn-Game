//! House ACL editor observes its saved guest list and a stale edit conflict.
use super::super::fixture::{Harness, debug, id};
use super::TestResult;
use super::support::{self, Case};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_runtime::{house, raw_feature};
use oteryn_protocol_oteryn::house::HouseDisposition;

const HOUSE: &str = "oteryn:content.house.admiral_s_avenue_1";
const TOWN: &str = "oteryn:content.area.city.liberty_bay";

#[test]
fn saved_house_guests_are_readable_and_stale_edits_conflict_postgres() -> TestResult {
    support::scenario(Case::S05)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let digest = owner
        .runtime
        .lock()
        .await
        .content_pin()
        .server_artifact_digest();
    sqlx::query("WITH property AS (INSERT INTO game_house_properties(world_id,house_key,kind,state,rent_gold,content_digest,owner_character_id,owner_account_id,acquisition_receipt_ref,paid_until) SELECT encode($1,'hex')::uuid,$2,'private_house',3,100,$4,character_id,account_id,game_character_uuid_v7(),statement_timestamp()+interval '30 days' FROM game_character_roots WHERE character_id=encode($3,'hex')::uuid RETURNING *), slot AS (INSERT INTO game_account_housing_slots(account_id,world_id,house_key) SELECT owner_account_id,world_id,house_key FROM property) INSERT INTO game_house_ownership(world_id,house_key,owner_character_id,ownership_revision,acquisition_receipt_ref) SELECT world_id,house_key,owner_character_id,ownership_generation,acquisition_receipt_ref FROM property")
        .bind(id(42).as_slice()).bind(HOUSE).bind(id(41).as_slice()).bind(digest.as_slice()).execute(&h.pool).await?;
    support::with_client(
        owner,
        admitted,
        oteryn_protocol_oteryn::CharacterId::decode(&id(41)).map_err(debug)?,
        async |mut client| {
            let add = house::mutation(id(42), HOUSE, 1, &house::Action::Guests(vec![id(41)]))?;
            let reply = raw_feature::send(&mut client, &add).await?;
            assert_eq!(
                house::result(&reply.payload)?,
                (HouseDisposition::Ok as u64, 2)
            );
            let stale = house::mutation(id(42), HOUSE, 1, &house::Action::Guests(Vec::new()))?;
            let reply = raw_feature::send(&mut client, &stale).await?;
            assert_eq!(
                house::result(&reply.payload)?,
                (HouseDisposition::Conflict as u64, 0)
            );
            let read = house::acl_query(
                id(42),
                TOWN,
                &house::HouseAclRead {
                    house: HOUSE.into(),
                    selector: house::HouseAclSelector::Guest,
                },
            )?;
            let reply = raw_feature::send(&mut client, &read).await?;
            let saved = house::decode_house_acl_reply(&reply.payload, false)
                .map_err(debug)?
                .ok_or("saved guest list")?;
            assert_eq!((saved.revision, saved.members), (2, vec![id(41)]));
            Ok(())
        },
    )
    .await?;
    let row: (String, Vec<u8>) = sqlx::query_as("SELECT p.acl_revision::text,uuid_send(a.character_id) FROM game_house_properties p JOIN game_house_acl_entries a USING(world_id,house_key) WHERE p.house_key=$1 AND a.list_key='guest'")
        .bind(HOUSE).fetch_one(&h.pool).await?;
    assert_eq!(row, ("2".into(), id(41).to_vec()));
    Ok(())
}
