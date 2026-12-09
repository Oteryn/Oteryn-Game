//! Refusal bytes from the admitted Store routes.
use super::fixture::{Harness, debug, run};
use super::store_fixtures::{FakePlatform, Ledger, serve, uuid};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::foundation::CommandStatus;
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, OfferedCapability, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{
    AdmittedSession, FirstEntryOutcome, FreshAdmissionAuthority,
};
use crate::native_admission_source::store::StoreClient;
use oteryn_protocol_oteryn::refusal_detail::{RefusalDetail, split_command_refusal_detail};
use oteryn_protocol_oteryn::store as wire;
use std::sync::{Arc, Mutex as SyncMutex};

fn offers() -> &'static [OfferedCapability] {
    crate::gameplay_transport::store::with_store_offer(BUNDLE_WORLD_OFFERED_CAPABILITIES, true)
}

#[test]
fn store_browse_refuses_stale_cursor_separately_from_unavailable_catalogue() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("store-browse-refusal", || {
        scenario("store_browse_refusal", Case::Browse)
    })
}

#[test]
fn store_action_distinguishes_invalid_request_from_missing_authority() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("store-action-refusal", || {
        scenario("store_action_refusal", Case::Action)
    })
}

#[test]
fn store_catalogue_platform_failure_keeps_negotiated_unavailable() -> TestResult {
    platform_read_failure("store_catalogue_balance_failure", Case::CatalogueBalance)
}

#[test]
fn store_browse_platform_failure_keeps_negotiated_unavailable() -> TestResult {
    platform_read_failure("store_browse_balance_failure", Case::BrowseBalance)
}

fn platform_read_failure(name: &'static str, case: Case) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run(name, move || scenario(name, case))
}

#[derive(Clone, Copy)]
enum Case {
    Browse,
    Action,
    CatalogueBalance,
    BrowseBalance,
}

fn scenario(name: &str, case: Case) -> TestResult {
    run(async |admin| {
        let harness = Harness::create_with_admission_seed(admin, name, true, false).await?;
        prepare_current_session(&harness).await?;
        let seal = harness.recovery.seal_current().map_err(debug)?;
        let authority = harness
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        let (controller, _) =
            crate::content::native_gameplay::test_support::activated_with_loot_tables(
                deps.admitted.world_id,
                None,
            );
        let active = controller.active().ok_or("active")?;
        let mut owner = deps.owner(&harness, &authority);
        owner.active_generation = Some(active);
        deps.initialize(&owner).await;
        owner
            .runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(
            harness.root.clone(),
        )
        .current_session_at(deps.admitted.game_session_id)
        .await?
        .0;
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence =
            Some(crate::gameplay_transport::item_fence_of(current).ok_or("fence")?);
        let ledger = Arc::new(SyncMutex::new(Ledger {
            balance: 60,
            fail_balance: matches!(case, Case::CatalogueBalance | Case::BrowseBalance),
            world: uuid(admitted.world_id.as_bytes()),
            ..Ledger::default()
        }));
        owner.store = Some(Arc::new(tokio::sync::Mutex::new(StoreClient::new(
            Box::new(FakePlatform(ledger)),
            "oteryn-game/store-consumer".into(),
        ))));
        let result = match case {
            Case::Browse => browse(&mut owner, &mut admitted).await,
            Case::Action => action(&owner, &mut admitted).await,
            Case::CatalogueBalance | Case::BrowseBalance => {
                balance_failure(&owner, &mut admitted, case).await
            }
        };
        drop(owner);
        drop(authority);
        drop(seal);
        harness.cleanup().await?;
        result
    })
}

async fn browse(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    let mut query = wire::browse::Query {
        category: "featured".into(),
        search: "no matches expected 4e8df4b9".into(),
        sort: 0,
        cursor: String::new(),
    };
    let good = query.encode().map_err(debug)?;
    query.cursor = format!("{}:32", "0".repeat(64));
    let bad = query.encode().map_err(debug)?;
    let kind = wire::browse::COMMAND_TYPE;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(offers(), &[66, wire::CAPABILITY_STORE_V1])
            .ok_or("legacy Store browse selection")?;
    let cases = [(kind, bad.clone()), (kind, good.clone())];
    let legacy = serve(owner, admitted, &cases).await?;
    assert_eq!(legacy[0], (CommandStatus::Rejected, vec![]));
    assert_eq!(legacy[1].0, CommandStatus::Accepted);
    assert!(
        wire::browse::Page::decode(&legacy[1].1)
            .map_err(debug)?
            .products
            .is_empty()
    );
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(offers(), &[66, wire::CAPABILITY_STORE_V1, 744])
            .ok_or("Store refusal selection")?;
    let success = serve(owner, admitted, &[(kind, good.clone())]).await?;
    assert_eq!(success[0], legacy[1]);
    let first = admitted.continuity.next_command_id;
    let selected = serve(owner, admitted, std::slice::from_ref(&cases[0])).await?;
    assert_refusal(&selected[0], RefusalDetail::InvalidCursor)?;
    let (_, output) = super::daily_reward_fixtures::serve_from(
        owner,
        admitted,
        first,
        &[(kind, cases[0].1.as_slice())],
    )
    .await?;
    let replay = super::daily_reward_fixtures::results(&output)?;
    assert_eq!(replay.len(), 1);
    assert_eq!(replay[0].1, CommandStatus::DuplicateReplay);
    assert_eq!(replay[0].2, selected[0].1);
    owner.active_generation = None;
    let result = serve(owner, admitted, &[(kind, good)]).await?;
    assert_refusal(&result[0], RefusalDetail::CatalogueUnavailable)?;
    eprintln!("STORE-BROWSE-REFUSAL POSTGRES_CASE_COMPLETED");
    Ok(())
}

async fn action(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    let kind = wire::COMMAND_TYPE_STORE_HISTORY_PAGE;
    let request = wire::encode_coin_history_request(&wire::StoreHistoryRequest {
        page_cursor: String::new(),
    })
    .map_err(debug)?;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(offers(), &[66, wire::CAPABILITY_STORE_V1])
            .ok_or("legacy Store action selection")?;
    let malformed = [(kind, vec![0xff])];
    let legacy = serve(owner, admitted, &malformed).await?;
    assert_eq!(legacy[0], (CommandStatus::Rejected, vec![]));
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(offers(), &[66, wire::CAPABILITY_STORE_V1, 744])
            .ok_or("Store refusal selection")?;
    let invalid = serve(owner, admitted, &malformed).await?;
    assert_refusal(&invalid[0], RefusalDetail::InvalidRequest)?;
    let mut without_controller = *admitted;
    without_controller.controller = None;
    let result = owner
        .store_command(
            without_controller,
            admitted.continuity.next_command_id,
            kind,
            request,
        )
        .await;
    assert_refusal(&result, RefusalDetail::AuthorityChanged)?;
    eprintln!("STORE-ACTION-REFUSAL POSTGRES_CASE_COMPLETED");
    Ok(())
}

fn assert_refusal(result: &(CommandStatus, Vec<u8>), reason: RefusalDetail) -> TestResult {
    assert_eq!(result.0, CommandStatus::Rejected);
    assert_eq!(
        split_command_refusal_detail(&result.1).map_err(debug)?,
        (&[][..], Some(reason))
    );
    Ok(())
}

async fn balance_failure(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    case: Case,
) -> TestResult {
    let (kind, body) = if matches!(case, Case::CatalogueBalance) {
        (
            wire::COMMAND_TYPE_STORE_CATALOGUE_PAGE,
            wire::encode_catalogue_request(&wire::StoreCatalogueRequest {
                category: "featured".into(),
                page_cursor: String::new(),
            })
            .map_err(debug)?,
        )
    } else {
        (
            wire::browse::COMMAND_TYPE,
            wire::browse::Query {
                category: "featured".into(),
                search: "no matches expected 4e8df4b9".into(),
                sort: 0,
                cursor: String::new(),
            }
            .encode()
            .map_err(debug)?,
        )
    };
    let command = [(kind, body)];
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(offers(), &[66, wire::CAPABILITY_STORE_V1])
            .ok_or("legacy Store selection")?;
    assert_eq!(
        serve(owner, admitted, &command).await?,
        [(CommandStatus::Rejected, vec![])]
    );
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(offers(), &[66, wire::CAPABILITY_STORE_V1, 744])
            .ok_or("negotiated Store selection")?;
    let reply = serve(owner, admitted, &command).await?;
    assert_eq!(reply.len(), 1);
    eprintln!("STORE_PLATFORM_READ_FAILURE_POSTGRES_EXECUTED command={kind}");
    assert_refusal(&reply[0], RefusalDetail::Unavailable)
}
