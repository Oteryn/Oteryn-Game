use super::TestResult;
use super::fixture::{Harness, debug, id};
use super::hireling_store_fixtures::{count, uuid};
use super::house_transfer_fixtures::{
    RecoverySource, TRANSFER_TEST_HOUSE as HOUSE, create_other_house_owner,
    initialize_transfer_source, prepare_owned_session, prepare_transfer_scene,
};
use super::kill_reward_e2e_fixtures::scenario_thread;
use crate::gameplay_transport::capabilities::OfferedCapability;
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities;
use oteryn_protocol_oteryn::hireling::management::{Refusal, Reply, Request};
use oteryn_protocol_oteryn::house_transfer::CAPABILITY_HOUSE_TRANSFER_V1;

#[test]
fn hireling_outfit_refuses_missing_identity_unowned_look_and_revoked_house_acl() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run_async(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "f_e12_house", true, false).await?;
        let outcome = refusals(&h).await;
        h.cleanup().await?;
        outcome?;
        println!(
            "POSTGRES_CASE_COMPLETED hireling_outfit_refuses_missing_identity_unowned_look_and_revoked_house_acl"
        );
        Ok(())
    })
}

async fn refusals(h: &Harness) -> TestResult {
    let evidence = RecoverySource::start(h).await?;
    prepare_owned_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let landlord = create_other_house_owner(h, &authority, &evidence.evidence).await?;
    let (content, cells, deps) = prepare_transfer_scene(h).await?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = content.active();
    owner.movement_cells = (&cells).into();
    owner.evidence = &evidence.evidence;
    const OFFERS: &[OfferedCapability] = &[OfferedCapability {
        id: CAPABILITY_HOUSE_TRANSFER_V1,
        requires: &[],
    }];
    owner.required_capabilities = BoundRequiredCapabilities::for_channel_boot(
        &[],
        crate::foundation::RuntimeScopeRefV1::channel(owner.world_id, owner.channel_id),
        1,
        "policy-1",
        OFFERS,
    )
    .map_err(debug)?;
    let mut source =
        initialize_transfer_source(h, &owner, &deps, cells.scope().generation_digest).await?;
    source.continuity.selected_capabilities = owner
        .required_capabilities
        .authenticate_support(&[CAPABILITY_HOUSE_TRANSFER_V1])
        .map_err(debug)?
        .selected();
    let mut transfer = vec![8, 1, 18, u8::try_from(HOUSE.len())?];
    transfer.extend_from_slice(HOUSE.as_bytes());
    let (destination, bytes) = owner
        .house_transfer(source, 1, &transfer)
        .await
        .into_result()
        .map_err(|_| "house handoff")?;
    let inside = destination.ok_or_else(|| format!("House destination: {bytes:?}"))?;
    let fence = inside.item_fence.ok_or("House fence")?;
    let resident = *fence.character_id.as_bytes();
    let world = uuid(inside.world_id.as_bytes());
    let keeper = id(122);

    // A stored pre-lamp hireling is sufficient for the appearance owner. The actor's
    // named-House authority still comes from the real handoff above.
    let mut seed = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *seed)
        .await?;
    sqlx::query("INSERT INTO game_house_hirelings
        (hireling_id,world_id,owner_character_id,name,sex,look_type,colors,active,house_key,x,y,floor,legacy_grant)
        VALUES($1::uuid,$2::uuid,$3::uuid,'Lamp Keeper',1,1108,$4,TRUE,$5,32310,32804,-7,TRUE)")
        .bind(uuid(&keeper)).bind(&world).bind(uuid(&resident))
        .bind([1u8, 2, 3, 4].as_slice()).bind(HOUSE).execute(&mut *seed).await?;
    seed.commit().await?;

    let outfit = async |command, hireling, look_type, colors| {
        h.root
            .set_hireling_outfit(
                &authority,
                &h.node,
                fence,
                *inside.channel_id.as_bytes(),
                command,
                Request::Outfit {
                    hireling,
                    look_type,
                    colors,
                },
            )
            .await
            .map_err(debug)
    };
    for (command, target, look, reason) in [
        (100, id(123), 1108, Refusal::NotOwner),
        (101, keeper, 1126, Refusal::OutfitNotOwned),
    ] {
        assert_eq!(
            outfit(command, target, look, [5, 6, 7, 8]).await?,
            Reply::Refused(reason)
        );
    }
    let appearance = async || -> TestResult<(i32, Vec<u8>)> {
        Ok(sqlx::query_as(
            "SELECT look_type,colors FROM game_house_hirelings WHERE hireling_id=$1::uuid",
        )
        .bind(uuid(&keeper))
        .fetch_one(&h.pool)
        .await?)
    };
    assert_eq!(appearance().await?, (1108, vec![1, 2, 3, 4]));
    assert_eq!(
        outfit(102, keeper, 1108, [5, 6, 7, 8]).await?,
        Reply::Committed
    );

    // Project a later ownership transfer with no guest grant for the resident,
    // leaving the character's in-flight House session and outfit target intact.
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    assert_eq!(
        sqlx::query(
            "UPDATE game_house_properties SET owner_character_id=$1::uuid,
        owner_account_id=(SELECT account_id FROM game_character_roots WHERE character_id=$1::uuid),
        ownership_generation=ownership_generation+1,revision=revision+1,acl_revision=acl_revision+1
        WHERE world_id=$2::uuid AND house_key=$3"
        )
        .bind(uuid(&landlord))
        .bind(&world)
        .bind(HOUSE)
        .execute(&mut *tx)
        .await?
        .rows_affected(),
        1
    );
    assert_eq!(
        sqlx::query(
            "UPDATE game_house_ownership SET owner_character_id=$1::uuid,
        ownership_revision=ownership_revision+1 WHERE world_id=$2::uuid AND house_key=$3"
        )
        .bind(uuid(&landlord))
        .bind(&world)
        .bind(HOUSE)
        .execute(&mut *tx)
        .await?
        .rows_affected(),
        1
    );
    assert_eq!(
        sqlx::query(
            "UPDATE game_account_housing_slots SET
        account_id=(SELECT account_id FROM game_character_roots WHERE character_id=$1::uuid)
        WHERE world_id=$2::uuid AND house_key=$3"
        )
        .bind(uuid(&landlord))
        .bind(&world)
        .bind(HOUSE)
        .execute(&mut *tx)
        .await?
        .rows_affected(),
        1
    );
    tx.commit().await?;
    let role = async |character| -> TestResult<Option<String>> {
        Ok(
            sqlx::query_scalar("SELECT role FROM game_house_access($1::uuid,$2,$3::uuid)")
                .bind(&world)
                .bind(HOUSE)
                .bind(uuid(&character))
                .fetch_optional(&h.pool)
                .await?,
        )
    };
    assert_eq!(role(resident).await?, None);
    assert_eq!(role(landlord).await?.as_deref(), Some("OWNER"));

    assert_eq!(
        outfit(103, keeper, 1108, [9, 10, 11, 12]).await?,
        Reply::Refused(Refusal::Stale)
    );
    assert_eq!(appearance().await?, (1108, vec![5, 6, 7, 8]));
    assert_eq!(
        count(h, "SELECT count(*) FROM game_item_fee_burns").await?,
        0
    );
    assert_eq!(
        count(h, "SELECT count(*) FROM store_delivery_receipts").await?,
        0
    );
    Ok(())
}
