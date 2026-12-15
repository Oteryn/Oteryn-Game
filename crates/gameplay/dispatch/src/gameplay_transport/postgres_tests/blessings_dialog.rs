//! The pre-death view reads current owners through the admitted protocol caller.
use super::fixture::{Harness, id, run};
use super::{Dependencies, TestResult, debug, prepare_current_session, reset};
use crate::gameplay_transport::{
    capabilities::{OfferedCapability, SelectedCapabilities},
    connection::FirstEntryOutcome,
};
use oteryn_protocol_oteryn::{
    CommandStatus,
    cyclopedia_character::{COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB, protection},
};
#[test]
fn blessings_dialog_real_dispatch() -> TestResult {
    let Ok(_admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else { return Ok(()) };
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| scenario().map_err(|e| e.to_string()))?
        .join()
        .map_err(|_| "death forecast dispatch thread failed")??;
    Ok(())
}
fn scenario() -> TestResult {
    use super::cyclopedia_fixtures::support::exchange;
    run(async |admin| {
        reset();
        let h = Harness::create_with_admission_seed(admin, "blessings_dialog", true, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        deps.runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        let owner = deps.owner(&h, &authority);
        deps.initialize(&owner).await;
        let current =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone())
                .current_session_at(deps.admitted.game_session_id)
                .await?
                .0;
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
        let command = COMMAND_TYPE_CYCLOPEDIA_CHARACTER_TAB;
        assert_eq!(
            exchange(&owner, &mut admitted, 1, command, &[protection::SELECTOR])
                .await?
                .0,
            CommandStatus::Rejected
        );
        let offers = [OfferedCapability {
            id: 199,
            requires: &[],
        }];
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(&offers, &[199]).ok_or("select cyclopedia")?;
        assert_eq!(
            exchange(
                &owner,
                &mut admitted,
                2,
                command,
                &[protection::SELECTOR, 0]
            )
            .await?
            .0,
            CommandStatus::Rejected
        );
        let receipts_before: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_death_receipts WHERE character_id=encode($1,'hex')::uuid").bind(id(41).as_slice()).fetch_one(&h.pool).await?;
        let (status, bytes) =
            exchange(&owner, &mut admitted, 3, command, &[protection::SELECTOR]).await?;
        assert_eq!(status, CommandStatus::Accepted);
        assert_eq!(
            exchange(&owner, &mut admitted, 4, command, &[134]).await?.0,
            CommandStatus::Rejected,
            "503 must be selected"
        );
        let offers = [
            OfferedCapability {
                id: 199,
                requires: &[],
            },
            OfferedCapability {
                id: 503,
                requires: &[199],
            },
            OfferedCapability { id: 382, requires: &[] },
            OfferedCapability { id: 584, requires: &[382, 503] },
        ];
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(&offers, &[199, 503]).ok_or("select blessings")?;
        assert_eq!(
            exchange(&owner, &mut admitted, 5, command, &[134, 0])
                .await?
                .0,
            CommandStatus::Rejected
        );
        let (dialog_status, dialog_bytes) =
            exchange(&owner, &mut admitted, 6, command, &[134]).await?;
        assert_eq!(
            dialog_status,
            CommandStatus::Accepted,
            "blessings dialog request"
        );
        let snapshot =
            oteryn_protocol_oteryn::cyclopedia_character::blessings_dialog::Snapshot::decode(
                &dialog_bytes,
            )
            .ok_or("dialog codec")?;
        assert_eq!(snapshot.skill_protection_percent, 100);
        assert_eq!(
            snapshot.experience_protection_percent,
            snapshot.forecast.regular_blessings * 8
                + if snapshot.forecast.promotion_benefit {
                    30
                } else {
                    0
                }
        );
        assert!(snapshot.history.is_empty());
        if let Some(path) = std::env::var_os("OTERYN_BLESSINGS_DIALOG_CAPTURE") {
            std::fs::write(path, &dialog_bytes)?;
        }
        let value = protection::Forecast::decode(&bytes).ok_or("forecast codec")?;
        let stored:i64=sqlx::query_scalar("SELECT level FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid").bind(id(41).as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(u64::from(value.level), u64::try_from(stored)?);
        let expected = crate::domain::death::death_experience_loss_for_experience(
            value.level,
            oteryn_simulation_determinism::ExactI64::new(i64::try_from(value.experience)?),
            value.regular_blessings,
            value.promotion_benefit,
            0,
        )
        .map_err(debug)?
        .min(u128::from(value.experience));
        assert_eq!(u128::from(value.pve.experience_lost), expected);
        assert!(value.observed_at_unix_ms > 0);
        if let Some(pvp) = value.pvp {
            assert_eq!(
                pvp.experience_lost,
                if value.adventurer {
                    0
                } else {
                    value.pve.experience_lost
                }
            );
        }
        assert!(!value.adventurer || value.pvp.is_some());
        let receipts:i64=sqlx::query_scalar("SELECT count(*) FROM game_character_death_receipts WHERE character_id=encode($1,'hex')::uuid").bind(id(41).as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(
            receipts, receipts_before,
            "a forecast never commits a death"
        );
        use oteryn_protocol_oteryn::cyclopedia_character::blessings_dialog::{
            COMMAND_TYPE_BLESSINGS_HOLDINGS, decode_holdings,
        };
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role = replica").execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_character_blessings (character_id, blessing_key, provenance)
                     VALUES (encode($1,'hex')::uuid, 'oteryn:blessing.the_spiritual_shielding', 'fixture')")
            .bind(id(41).as_slice()).execute(&mut *tx).await?;
        tx.commit().await?;
        sqlx::query("INSERT INTO game_character_store_blessing_copies (character_id, blessing_key, copies)
                     VALUES (encode($1,'hex')::uuid, 'oteryn:blessing.twist_of_fate', 2)")
            .bind(id(41).as_slice()).execute(&h.pool).await?;
        assert_eq!(
            exchange(&owner, &mut admitted, 7, COMMAND_TYPE_BLESSINGS_HOLDINGS, &[]).await?.0,
            CommandStatus::Rejected,
        );
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(&offers, &[199, 382, 503, 584]).ok_or("select holdings")?;
        let (status, bytes) = exchange(&owner, &mut admitted, 8, COMMAND_TYPE_BLESSINGS_HOLDINGS, &[]).await?;
        assert_eq!(status, CommandStatus::Accepted);
        let holdings = decode_holdings(&bytes).ok_or("holdings codec")?;
        assert_eq!(holdings.len(), 8);
        let active = holdings.iter().find(|row| row.key == "oteryn:blessing.the_spiritual_shielding").ok_or("active holding")?;
        assert_eq!((active.held, active.store_copies), (true, 0));
        let store = holdings.iter().find(|row| row.key == "oteryn:blessing.twist_of_fate").ok_or("Store holding")?;
        assert_eq!((store.held, store.store_copies), (false, 2));
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}
