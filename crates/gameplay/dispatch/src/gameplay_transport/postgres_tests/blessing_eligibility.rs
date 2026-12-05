//! The inventory glow consumes only eligibility projected by the admitted handler.
use super::fixture::{Harness, id, run};
use super::{Dependencies, TestResult, debug, prepare_current_session, reset};
use crate::gameplay_transport::{
    capabilities::{OfferedCapability, SelectedCapabilities},
    connection::FirstEntryOutcome,
};
use oteryn_protocol_oteryn::{
    CommandStatus,
    cyclopedia_character::blessings_dialog::{
        ADVENTURERS_BLESSING_KEY, CAPABILITY_BLESSINGS_DIALOG_V1,
        COMMAND_TYPE_BLESSINGS_HOLDINGS, decode_holdings,
    },
};

#[test]
fn blessing_eligibility_real_cyclopedia_handler() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(|| scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "blessing eligibility dispatch thread failed")??;
    Ok(())
}

fn scenario() -> TestResult {
    use super::cyclopedia_fixtures::support::exchange;
    run(async |admin| {
        reset();
        let h = Harness::create_with_admission_seed(admin, "blessing_eligibility", true, false)
            .await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h.root.open_character_authority(&seal).await.map_err(debug)?;
        let deps = Dependencies::new()?;
        deps.runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        let owner = deps.owner(&h, &authority);
        deps.initialize(&owner).await;
        let current = crate::durability::fresh_admission::FreshAdmissionStore::from_root(
            h.root.clone(),
        )
        .current_session_at(deps.admitted.game_session_id)
        .await?
        .0;
        let mut admitted = deps.admitted;
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
        let offers = [
            OfferedCapability { id: 199, requires: &[] },
            OfferedCapability { id: CAPABILITY_BLESSINGS_DIALOG_V1, requires: &[199] },
            OfferedCapability { id: 382, requires: &[] },
            OfferedCapability { id: 584, requires: &[382, CAPABILITY_BLESSINGS_DIALOG_V1] },
        ];
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(&offers, &[199, 382, 503, 584])
                .ok_or("select blessing holdings")?;

        sqlx::query("INSERT INTO game_character_pvp_state(character_id,world_id,adventurer_forfeited,skull) VALUES(encode($1,'hex')::uuid,encode($2,'hex')::uuid,false,0) ON CONFLICT (character_id) DO UPDATE SET adventurer_forfeited=false,skull=0,skull_until=NULL")
            .bind(id(41).as_slice()).bind(id(42).as_slice()).execute(&h.pool).await?;
        for (command, level, world_type, expected_adventurer, expected_regular) in [
            (1, 21_i64, 2_i16, false, true),
            (2, 20_i64, 2_i16, true, true),
            (3, 20_i64, 3_i16, false, false),
        ] {
            sqlx::query("UPDATE game_character_progression_state SET level=$2 WHERE character_id=encode($1,'hex')::uuid")
                .bind(id(41).as_slice()).bind(level).execute(&h.pool).await?;
            sqlx::query("UPDATE game_spell_field_world_policies SET world_type=$2 WHERE world_id=encode($1,'hex')::uuid AND world_policy_revision='policy-1'")
                .bind(id(42).as_slice()).bind(world_type).execute(&h.pool).await?;
            let (status, bytes) = exchange(
                &owner,
                &mut admitted,
                command,
                COMMAND_TYPE_BLESSINGS_HOLDINGS,
                &[],
            ).await?;
            assert_eq!(status, CommandStatus::Accepted);
            let holdings = decode_holdings(&bytes).ok_or("eligibility holdings codec")?;
            let adventurer = holdings.iter().find(|row| row.key == ADVENTURERS_BLESSING_KEY)
                .and_then(|row| row.eligibility).ok_or("adventurer eligibility")?;
            assert_eq!((adventurer.eligible, adventurer.active), (expected_adventurer, expected_adventurer));
            let regular = holdings.iter().find(|row| row.key == "oteryn:blessing.the_spiritual_shielding")
                .and_then(|row| row.eligibility).ok_or("regular eligibility")?;
            assert_eq!((regular.eligible, regular.active), (expected_regular, false));
        }
        eprintln!("BLESSING_ELIGIBILITY_POSTGRES_EVIDENCE: normal, adventurer, enforced");
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}
