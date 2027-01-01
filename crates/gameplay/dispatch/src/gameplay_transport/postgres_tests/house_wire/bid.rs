use super::*;
#[test]
fn house_wire_postgres_bid_dispatch_replay_and_conflicting_maximum() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| scenario().map_err(|e| e.to_string()))?
        .join()
        .map_err(|_| "house bid PG thread panicked")??;
    Ok(())
}
#[test]
fn private_house_bid_recovers_lost_ack_postgres() -> TestResult {
    super::super::item_look_fixtures::large_stack(|| scenario_with_fault(true))
}
fn scenario() -> TestResult {
    scenario_with_fault(false)
}
fn scenario_with_fault(lose_ack: bool) -> TestResult {
    run(async move |admin| {
        reset();
        let h = Harness::create_with_admission_seed(admin, "house_wire_bid", true, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        let gate =
            crate::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator::new(
                std::sync::Arc::default(),
                None,
                None,
                Some(h.root.clone()),
            );
        let mut owner = deps.owner(&h, &authority);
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
                    crate::foundation::CharacterLease::new(
                        crate::foundation::CharacterId::decode(&id(41)).map_err(debug)?,
                        2,
                    )
                    .map_err(debug)?,
                )
                .map_err(debug)?;
            runtime.content_pin().server_artifact_digest()
        };
        let (current, _) =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(deps.admitted.game_session_id)
                .await?;
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = item_fence_of(current);
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), &[6, 49])
                .ok_or("House selection")?;
        // Recovery DATA, like HOUSE-1a's native tests: already open, zero first rent.
        // This does not qualify VACANT catalogue activation or a settlement scheduler.
        let mut tx = h.pool.begin().await?;
        sqlx::query("INSERT INTO game_house_properties(world_id,house_key,kind,state,rent_gold,content_digest) VALUES(encode($1,'hex')::uuid,$2,'private_house',2,0,$3)").bind(id(42).as_slice()).bind(HOUSE).bind(digest.as_slice()).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_house_ownership VALUES(encode($1,'hex')::uuid,$2,NULL,1,encode($3,'hex')::uuid)").bind(id(42).as_slice()).bind(HOUSE).bind(id(75).as_slice()).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_house_auctions(auction_id,world_id,house_key,first_rent,ends_at) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,0,clock_timestamp()+interval '2 days')").bind(id(76).as_slice()).bind(id(42).as_slice()).bind(HOUSE).execute(&mut *tx).await?;
        tx.commit().await?;
        let initial = admitted;
        let mut amount = Vec::new();
        scalar(&mut amount, 1, 0);
        let request = intent(1, &amount);
        let ok = wire::encode_house_result(wire::HouseDisposition::Ok, 0);
        if lose_ack {
            let payload = super::super::guild_wire_fixtures::lost_ack(
                &owner,
                admitted,
                56,
                &request,
                &h.pool,
                "game_house_operations",
            )
            .await?;
            assert_eq!(payload, ok);
            let count: i64 = sqlx::query_scalar("SELECT count(*) FROM game_house_operations")
                .fetch_one(&h.pool)
                .await?;
            assert_eq!(count, 1);
            drop(owner);
            drop(authority);
            drop(seal);
            return h.cleanup().await;
        }
        assert_eq!(
            send(&owner, &mut admitted, 56, &request).await?,
            (CommandStatus::Accepted, ok.clone())
        );
        assert_eq!(
            resend(&owner, &mut admitted, 1, 56, &request).await?,
            (CommandStatus::DuplicateReplay, ok.clone())
        );
        let row:(i64,i64)=sqlx::query_as("SELECT maximum,escrow_gold FROM game_house_bids WHERE auction_id=encode($1,'hex')::uuid AND account_id=encode($2,'hex')::uuid").bind(id(76).as_slice()).bind(id(40).as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(row, (0, 0));
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM game_house_operations")
            .fetch_one(&h.pool)
            .await?;
        assert_eq!(count, 1);
        let mut amount = Vec::new();
        scalar(&mut amount, 1, 1);
        let changed = intent(1, &amount);
        // FND-02 §13.4: replacement bytes under a reserved ID are not a new bid.
        assert_eq!(
            resend(&owner, &mut admitted, 1, 56, &changed).await?,
            (CommandStatus::DuplicateReplay, ok)
        );
        let page = send(&owner, &mut admitted, 57, &query()).await?.1;
        assert!(page.windows(HOUSE.len()).any(|w| w == HOUSE.as_bytes()));
        const ACTIVE: &str = "oteryn:content.house.admiral_s_avenue_2";
        let mut tx = h.pool.begin().await?;
        sqlx::query("INSERT INTO game_house_properties(world_id,house_key,kind,state,rent_gold,content_digest) VALUES(encode($1,'hex')::uuid,$2,'private_house',2,0,$3)")
            .bind(id(42).as_slice()).bind(ACTIVE).bind(digest.as_slice()).execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_house_ownership VALUES(encode($1,'hex')::uuid,$2,NULL,1,encode($3,'hex')::uuid)")
            .bind(id(42).as_slice()).bind(ACTIVE).bind(id(77).as_slice()).execute(&mut *tx).await?;
        let earlier_end: i64 = sqlx::query_scalar("INSERT INTO game_house_auctions(auction_id,world_id,house_key,first_rent,ends_at) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,$3,0,statement_timestamp()+interval '1 day') RETURNING (extract(epoch FROM ends_at)*1000)::bigint")
            .bind(id(78).as_slice()).bind(id(42).as_slice()).bind(ACTIVE).fetch_one(&mut *tx).await?;
        tx.commit().await?;
        assert_eq!(
            send(&owner, &mut admitted, 6390, &query()).await?,
            (CommandStatus::Rejected, Vec::new())
        );
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), &[6, 49, 614])
                .ok_or("House auction ordering selection")?;
        let first =
            |page: &[u8], key: &str| page.windows(key.len()).position(|w| w == key.as_bytes());
        let (status, ordered) = send(&owner, &mut admitted, 6390, &query()).await?;
        assert_eq!(status, CommandStatus::Accepted);
        assert!(
            matches!((first(&ordered, ACTIVE), first(&ordered, HOUSE)), (Some(a), Some(b)) if a < b)
        );
        let (status, legacy) = send(&owner, &mut admitted, 57, &query()).await?;
        assert_eq!(status, CommandStatus::Accepted);
        assert!(
            matches!((first(&legacy, ACTIVE), first(&legacy, HOUSE)), (Some(a), Some(b)) if a > b)
        );
        let mut after_active = query();
        let cursor = format!("{earlier_end}/{ACTIVE}");
        bytes(&mut after_active, 3, cursor.as_bytes());
        let (status, continuation) = send(&owner, &mut admitted, 6390, &after_active).await?;
        assert_eq!(status, CommandStatus::Accepted);
        assert!(first(&continuation, ACTIVE).is_none());
        assert!(first(&continuation, HOUSE).is_some());
        sqlx::query("UPDATE game_house_auctions SET ends_at=statement_timestamp()-interval '1 second' WHERE house_key=$1")
            .bind(ACTIVE).execute(&h.pool).await?;
        let (status, continuation_after_expiry) =
            send(&owner, &mut admitted, 6390, &after_active).await?;
        assert_eq!(status, CommandStatus::Accepted);
        assert!(first(&continuation_after_expiry, HOUSE).is_some());
        assert!(first(&continuation_after_expiry, ACTIVE).is_none());

        // A fresh session directory has no retained result, so the changed maximum under
        // command 1 reaches the native House receipt conflict check.
        let mut restarted = deps.owner(&h, &authority);
        restarted.premium_coordinator = Some(&gate);
        let mut reloaded = initial;
        assert_eq!(
            send(&restarted, &mut reloaded, 56, &changed).await?.1,
            wire::encode_house_result(wire::HouseDisposition::Conflict, 0)
        );
        let count: i64 = sqlx::query_scalar("SELECT count(*) FROM game_house_operations")
            .fetch_one(&h.pool)
            .await?;
        assert_eq!(count, 1);
        drop(restarted);
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}
