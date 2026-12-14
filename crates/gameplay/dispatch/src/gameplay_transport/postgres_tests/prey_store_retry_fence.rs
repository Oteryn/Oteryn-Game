use super::*;
use crate::durability::store::{PreyStoreProduct, PurchaseRequest, PurchaseRequestState};
use oteryn_gameplay_economy::store as rules;

/// A replacement request id is linked to a reserved Prey purchase only under the
/// session generation that read the reservation. A relogin between the fenced read
/// and the link must refuse the link and leave no retry journal or link row.
#[test]
fn prey_store_retry_link_is_refused_after_the_session_is_replaced() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("prey-store-retry-fence", scenario)
}

fn scenario() -> TestResult {
    run(async |admin| {
        reset();
        let h = Harness::create_with_admission_seed(admin, "prey_store_retry_fence", true, false)
            .await?;
        prepare_current_session(&h).await?;
        super::daily_reward_fixtures::epoch(&h, 1).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (generation, pin) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                world,
                "content-1",
            )?;
        let room = pin.qualified_room().clone();
        let (channel_pin, _, _, _) = pin.into_channel_parts();
        let deps = Dependencies::with_content(
            channel_pin,
            room,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = generation.active();
        deps.initialize(&owner).await;
        let admitted = deps.admitted;
        let current = crate::gameplay_transport::character_gameplay_fence::current(
            &owner,
            admitted.game_session_id,
            false,
        )
        .await
        .ok_or("current character fence")?;
        let account = id(40);
        let journal = |purchase: [u8; 16]| -> TestResult<PurchaseRequest> {
            let binding = rules::PurchaseStoreOffer {
                purchase_request_id: rules::PurchaseRequestId::from_bytes(purchase)
                    .map_err(debug)?,
                account_id: crate::domain::AccountId::from_bytes(account).map_err(debug)?,
                character_id: current.character_id,
                offer_key: "store:prey-list-expansion".into(),
                catalog_revision: "retry-fence".into(),
                price: 1,
                currency: rules::CurrencyKind::TibiaCoin,
            };
            Ok(PurchaseRequest {
                purchase_request_id: purchase,
                account_id: account,
                character_id: *current.character_id.as_bytes(),
                binding: binding.binding_digest().into(),
            })
        };
        let original = journal(id(230))?;
        owner
            .root
            .record_purchase_request(original.clone())
            .await
            .map_err(debug)?;
        assert!(
            owner
                .root
                .reserve_prey_store_purchase(
                    owner.character,
                    owner.holder,
                    current,
                    original.clone(),
                    PreyStoreProduct::ListExpansion,
                )
                .await
                .map_err(debug)?
        );
        // The fenced read the retry path performs first.
        let state = owner
            .root
            .read_prey_store_purchase(
                owner.character,
                owner.holder,
                current,
                original,
                PreyStoreProduct::ListExpansion,
            )
            .await
            .map_err(debug)?;
        assert!(matches!(state, Some(PurchaseRequestState::Sent)));

        // The session is replaced before the link commits.
        super::antidup::relogin(&h, admitted).await?;
        let linked = owner
            .root
            .record_store_purchase_retry(
                owner.character,
                owner.holder,
                current,
                journal(id(231))?,
                id(230),
                *world.as_bytes(),
            )
            .await;
        assert!(
            matches!(
                linked,
                Err(crate::durability::store::StoreDurabilityError::AuthorityRejected)
            ),
            "stale session linked a retry: {linked:?}"
        );
        let retries: i64 = sqlx::query_scalar("SELECT count(*) FROM game_store_purchase_retries")
            .fetch_one(&h.pool)
            .await?;
        assert_eq!(retries, 0);
        let journals: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM store_purchase_requests WHERE purchase_request_id=encode($1,'hex')::uuid",
        )
        .bind(id(231).as_slice())
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(journals, 0);
        eprintln!("prey_store_retry_fence: stale link refused, no rows");
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}
