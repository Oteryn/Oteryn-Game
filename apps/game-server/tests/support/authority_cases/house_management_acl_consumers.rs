//! House Management's committed ACL is the input to the spell and bed owners.
use crate::house_scope_handoff_postgres_cases::fixture as handoff;

use crate::bestiary_postgres_harness::{Harness, TestResult, debug, id, item_fence, runtime};
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::house_management::{HouseManagementError, HouseManagementRequest};
use crate::durability::house_scope_handoff::{HouseCommitOutcome, HouseId, HousePrepareOutcome};
use crate::durability::house_spell_acl::{house_access_for_character, house_access_for_characters};
use crate::durability::spell_house_abi::HouseAccess;
use crate::foundation::{CommandId, CommandRef, WorldId};
use oteryn_gameplay_housing::house_management::{
    HOUSE_ACL_MEMBERS_MAX, HouseManagementAction, HouseManagementList,
};

use super::house_spell_acl::{HOUSE, activate_session, edit};

const GUEST_ACCOUNT: u8 = 92;
const GUEST_NAME: &str = "Fixture Guest";

#[test]
fn managed_house_acl_is_visible_to_spell_editors_and_access_checks() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    scenario_thread(move || runtime()?.block_on(spell_case(admin)))
}

#[test]
fn bed_sleep_enforces_current_managed_house_acl() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    scenario_thread(move || runtime()?.block_on(bed_case(admin)))
}

fn scenario_thread(run: impl FnOnce() -> TestResult + Send + 'static) -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || run().map_err(|err| err.to_string()))?
        .join()
        .map_err(|_| "House Management ACL worker failed")?
        .map_err(Into::into)
}

async fn create_member(
    h: &Harness,
    recovery: &ReconciledCharacterAuthority<'_, '_>,
    operation: u8,
    revision: i64,
    name: String,
) -> TestResult<[u8; 16]> {
    let mut wire = crate::Wire::new(operation, GUEST_ACCOUNT, revision)?;
    wire.world = crate::bestiary_postgres_harness::WORLD;
    wire.name = name;
    // Account evidence is fresh for 5 s only, less than the capacity sweep can take.
    crate::allow(&h.root, &h.node, GUEST_ACCOUNT).await?;
    h.root.await_ready().await?;
    let created = h
        .root
        .bootstrap_character(recovery, &h.node, &wire.decode()?)
        .await
        .map_err(debug)?;
    Ok(*created.character_id.as_bytes())
}

async fn managed_house(admin: String, tag: &str, key: &str) -> TestResult<(Harness, [u8; 16])> {
    let h = Harness::create(admin, tag, true).await?;
    let guest = {
        let seal = h.recovery.seal_current().map_err(debug)?;
        let recovery = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        crate::initialize_s2(&h.root, &h.node).await?;
        // The harness consumed revision one. Keep operation IDs 54..=254
        // available for the capacity sweep.
        create_member(&h, &recovery, 53, 2, GUEST_NAME.into()).await?
    };
    assert_eq!(h.count("game_character_creation_receipts").await?, 2);
    sqlx::query(include_str!("../owned_house_fixture.sql"))
        .bind(id(42).as_slice())
        .bind(key)
        .bind(id(41).as_slice())
        .execute(&h.pool)
        .await?;
    activate_session(&h).await?;
    Ok((h, guest))
}

async fn replace(
    h: &Harness,
    recovery: &ReconciledCharacterAuthority<'_, '_>,
    key: &str,
    command: u64,
    expected_revision: u64,
    list: HouseManagementList,
    members: Vec<[u8; 16]>,
) -> TestResult<Result<u64, HouseManagementError>> {
    let fence = item_fence()?;
    let request = HouseManagementRequest {
        house: HouseId::new(fence.runtime_scope.world_id(), key).ok_or("House key")?,
        command: CommandRef::new(
            fence.game_session_id,
            CommandId::new(command).map_err(debug)?,
        ),
        action: HouseManagementAction::ReplaceAcl {
            names: Vec::new(),
                ordered: false,
            list,
            expected_revision,
            members,
            guild_selectors: None,
        },
        content_digest: [7; 32],
    };
    h.root.await_ready().await?;
    Ok(h.root
        .commit_house_management(recovery, &h.node, fence, request)
        .await)
}

async fn access(h: &Harness, key: &str, character: [u8; 16]) -> TestResult<(u64, HouseAccess)> {
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
        .execute(&mut *tx)
        .await?;
    let result = house_access_for_character(&mut tx, world, key, character)
        .await
        .map_err(debug)?;
    tx.rollback().await?;
    Ok(result)
}

async fn spell_case(admin: String) -> TestResult {
    let (h, guest) = managed_house(admin, "managed_spell_acl", HOUSE).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let recovery = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    assert_eq!(
        access(&h, HOUSE, guest).await?,
        (1, HouseAccess::NotInvited)
    );

    for _ in 0..2 {
        assert_eq!(
            replace(
                &h,
                &recovery,
                HOUSE,
                1,
                1,
                HouseManagementList::Guest,
                vec![guest]
            )
            .await?
            .map_err(debug)?,
            2
        );
    }
    h.root.await_ready().await?;
    let editor = edit(&h, &recovery, 2, None).await?.map_err(debug)?;
    assert_eq!(editor.members, vec![guest]);
    assert_eq!(editor.text, format!("{GUEST_NAME}\n"));
    assert_eq!(editor.acl_revision, 2);
    assert!(!editor.allow_everyone);
    assert_eq!(access(&h, HOUSE, guest).await?, (1, HouseAccess::Guest));

    const UNOWNED: &str = "oteryn:content.house.acl_unowned";
    sqlx::query(
        "WITH property AS (
             INSERT INTO game_house_properties(world_id,house_key,kind,state,rent_gold,content_digest)
             VALUES (encode($1,'hex')::uuid,$2,'private_house',1,0,decode(repeat('07',32),'hex'))
             RETURNING *
         )
         INSERT INTO game_house_ownership(world_id,house_key,owner_character_id,ownership_revision,acquisition_receipt_ref)
         SELECT world_id,house_key,NULL,ownership_generation,game_character_uuid_v7() FROM property",
    )
    .bind(id(42).as_slice()).bind(UNOWNED).execute(&h.pool).await?;
    assert_eq!(
        access(&h, UNOWNED, guest).await?,
        (1, HouseAccess::NotInvited)
    );
    assert_eq!(
        access(&h, HOUSE, id(93)).await?,
        (1, HouseAccess::NotInvited)
    );

    assert_eq!(
        replace(
            &h,
            &recovery,
            HOUSE,
            3,
            2,
            HouseManagementList::Subowner,
            vec![guest]
        )
        .await?
        .map_err(debug)?,
        3
    );
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
        .execute(&mut *tx)
        .await?;
    assert_eq!(
        house_access_for_characters(
            &mut tx,
            WorldId::decode(&id(42)).map_err(debug)?,
            [(HOUSE, guest), (UNOWNED, guest), (UNOWNED, id(41))]
        )
        .await
        .map_err(debug)?,
        [
            (1, HouseAccess::Subowner),
            (1, HouseAccess::NotInvited),
            (1, HouseAccess::NotInvited)
        ]
    );
    tx.rollback().await?;

    for (command, list) in [
        (4, HouseManagementList::Subowner),
        (5, HouseManagementList::Guest),
    ] {
        assert_eq!(
            replace(&h, &recovery, HOUSE, command, command - 1, list, vec![])
                .await?
                .map_err(debug)?,
            command
        );
    }
    assert_eq!(
        access(&h, HOUSE, guest).await?,
        (1, HouseAccess::NotInvited)
    );
    h.root.await_ready().await?;
    let editor = edit(&h, &recovery, 6, None).await?.map_err(debug)?;
    assert_eq!(
        (editor.members, editor.text, editor.acl_revision),
        (vec![], String::new(), 5)
    );
    let mut members = Vec::with_capacity(HOUSE_ACL_MEMBERS_MAX + 1);
    for index in 0..=HOUSE_ACL_MEMBERS_MAX {
        let operation = u8::try_from(index + 54)?;
        members.push(
            create_member(
                &h,
                &recovery,
                operation,
                i64::try_from(index)? + 3,
                crate::name_for(operation),
            )
            .await?,
        );
    }
    members.sort_unstable();
    assert_eq!(members.len(), HOUSE_ACL_MEMBERS_MAX + 1);
    assert_eq!(
        h.count("game_character_creation_receipts").await?,
        i64::try_from(HOUSE_ACL_MEMBERS_MAX)? + 3
    );
    let over_limit = replace(
        &h,
        &recovery,
        HOUSE,
        7,
        5,
        HouseManagementList::Guest,
        members.clone(),
    )
    .await?;
    assert!(
        matches!(over_limit, Err(HouseManagementError::Rejected)),
        "{over_limit:?}"
    );
    members.truncate(HOUSE_ACL_MEMBERS_MAX);
    assert_eq!(
        replace(
            &h,
            &recovery,
            HOUSE,
            8,
            5,
            HouseManagementList::Guest,
            members.clone()
        )
        .await?
        .map_err(debug)?,
        6
    );
    h.root.await_ready().await?;
    let editor = edit(&h, &recovery, 9, None).await?.map_err(debug)?;
    assert_eq!(editor.members, members);
    assert_eq!(editor.acl_revision, 6);
    drop(recovery);
    drop(seal);
    h.cleanup().await
}

async fn bed_case(admin: String) -> TestResult {
    let key = handoff::HOUSE_KEY;
    let (h, guest) = managed_house(admin, "managed_bed_acl", key).await?;
    handoff::seed(&h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let recovery = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;

    assert_eq!(
        replace(
            &h,
            &recovery,
            key,
            1,
            1,
            HouseManagementList::Guest,
            vec![guest]
        )
        .await?
        .map_err(debug)?,
        2
    );
    enter_as_guest(&h, &recovery, guest).await?;
    let handoffs: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_house_scope_handoffs h
         JOIN game_durability_reconnect_sessions s ON s.game_session_id=h.source_game_session_id
         WHERE h.destination_game_session_id=encode($1,'hex')::uuid AND h.state=2 AND s.session_state=3",
    )
    .bind(id(94).as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(handoffs, 1);
    // A guest must be admitted while entitled. Remove the grant while
    // inside, then re-grant for the skill sweep and again for durable replay.
    for revision in [2, 4] {
        assert_eq!(
            replace(
                &h,
                &recovery,
                key,
                revision,
                revision,
                HouseManagementList::Guest,
                vec![]
            )
            .await?
            .map_err(debug)?,
            revision + 1
        );
        assert_eq!(sleep(&h, guest, 1, 6, 100, true).await?, "denied");
        assert_eq!(h.count("game_house_bed_sleep_receipts").await?, 0);
        assert_eq!(
            replace(
                &h,
                &recovery,
                key,
                revision + 1,
                revision + 1,
                HouseManagementList::Guest,
                vec![guest]
            )
            .await?
            .map_err(debug)?,
            revision + 2
        );
        if revision == 2 {
            // Execute SQL's skill guard at both ends and across the entire allowed range.
            for skill in 0..=7 {
                assert_eq!(
                    sleep(&h, guest, 1, skill, 100, false).await?,
                    if (1..=6).contains(&skill) {
                        "slept"
                    } else {
                        "denied"
                    },
                    "bed training skill {skill}"
                );
            }
        }
    }
    assert_eq!(sleep(&h, guest, 1, 6, 100, true).await?, "slept");
    assert_eq!(sleep(&h, guest, 1, 6, 100, true).await?, "slept");
    assert_eq!(sleep(&h, guest, 1, 6, 101, true).await?, "conflict");
    assert_eq!(h.count("game_house_bed_sleep_receipts").await?, 1);
    assert_eq!(h.count("game_house_bed_sleepers").await?, 1);
    drop(recovery);
    drop(seal);
    h.cleanup().await
}

async fn enter_as_guest(
    h: &Harness,
    recovery: &ReconciledCharacterAuthority<'_, '_>,
    guest: [u8; 16],
) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query(
        "INSERT INTO game_durability_reconnect_sessions(game_session_id,account_id,character_id,world_id,
             runtime_scope_kind,runtime_scope_world_id,runtime_scope_channel_id,control_loss_epoch,
             original_grace_deadline,predecessor_generation,character_lease_generation,
             scope_ownership_generation,current_generation,current_transport_ref,session_state)
         SELECT encode($1,'hex')::uuid,account_id,character_id,world_id,
             1,world_id,encode($2,'hex')::uuid,1,999999,1,1,1,1,$3,1
         FROM game_character_roots WHERE character_id=encode($4,'hex')::uuid",
    )
    .bind(id(93).as_slice()).bind(id(43).as_slice()).bind(id(96).as_slice())
    .bind(guest.as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_durability_session_use_ledgers VALUES (encode($1,'hex')::uuid,1,true,1,1)")
        .bind(guest.as_slice()).execute(&mut *tx).await?;
    sqlx::query("INSERT INTO game_durability_session_use_memberships VALUES (encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL)")
        .bind(id(93).as_slice()).bind(guest.as_slice()).execute(&mut *tx).await?;
    tx.commit().await?;

    let mut entry = handoff::request(handoff::HANDOFF)?;
    entry.character_id = crate::foundation::CharacterId::decode(&guest).map_err(debug)?;
    entry.source_game_session_id =
        crate::foundation::GameSessionId::decode(&id(93)).map_err(debug)?;
    entry.acl_revision = 2;
    let prepared = h
        .root
        .prepare_house_entry(recovery, &h.node, entry)
        .await
        .map_err(debug)?;
    assert!(
        matches!(prepared, HousePrepareOutcome::Prepared(_)),
        "{prepared:?}"
    );
    let mut commit = handoff::commit(handoff::HANDOFF)?;
    commit.destination_game_session_id =
        crate::foundation::GameSessionId::decode(&id(94)).map_err(debug)?;
    let committed = h
        .root
        .commit_house_entry(recovery, &h.node, commit)
        .await
        .map_err(debug)?;
    assert!(
        matches!(committed, HouseCommitOutcome::Committed(_)),
        "{committed:?}"
    );
    sqlx::query(
        "UPDATE game_durability_reconnect_sessions SET current_transport_ref=$1
                 WHERE game_session_id=encode($2,'hex')::uuid",
    )
    .bind(id(95).as_slice())
    .bind(id(94).as_slice())
    .execute(&h.pool)
    .await?;
    Ok(())
}

async fn sleep(
    h: &Harness,
    guest: [u8; 16],
    command: u64,
    skill: i32,
    x: i32,
    commit: bool,
) -> TestResult<String> {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL ROLE oteryn_game_runtime")
        .execute(&mut *tx)
        .await?;
    let node = h.node.fact();
    let outcome = sqlx::query_scalar(
        "SELECT game_house_bed_sleep(encode($1,'hex')::uuid,encode($2,'hex')::uuid,
             encode($3,'hex')::uuid,$4,1,2,1,$5,$6::text::numeric,$7,200,-7,'female',$8,
             encode($9,'hex')::uuid,$10::text::numeric)",
    )
    .bind(id(94).as_slice())
    .bind(guest.as_slice())
    .bind(id(42).as_slice())
    .bind(handoff::HOUSE_KEY)
    .bind(id(95).as_slice())
    .bind(command.to_string())
    .bind(x)
    .bind(skill)
    .bind(node.node_id().as_bytes().as_slice())
    .bind(node.registration_revision().to_string())
    .fetch_one(&mut *tx)
    .await?;
    if commit {
        tx.commit().await?;
    } else {
        tx.rollback().await?;
    }
    Ok(outcome)
}
