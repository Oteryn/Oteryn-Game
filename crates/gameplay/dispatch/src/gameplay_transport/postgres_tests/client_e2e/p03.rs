use super::super::{
    death_ml_loss_composed_fixtures::current_fence,
    fixture::{Harness, debug, id},
};
use super::TestResult;
use super::support::{self, runtime as client};
use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildOccurrence, convert_vocation,
};
use crate::gameplay_transport::{
    AdmissionRetryBudget, ComposedFreshAdmission, connection::AdmittedSession,
};
use client::prey::{self, prey as wire};
use oteryn_client_ui::prey::{self as ui, Intent, PreyPanel};

#[test]
fn client_e2e_p03_prey_select() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    support::scenario(support::Case::P03)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    // The first Prey write checks the Character build against its durable receipt.
    let fence = current_fence(owner, admitted.game_session_id).await?;
    let formula = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .and_then(|native| native.training_formula())
        .ok_or("Prey fixture training formula")?;
    let before = owner
        .root
        .read_character_build_state(owner.character, fence.character_id)
        .await
        .map_err(debug)?;
    let after = convert_vocation(formula, &before, "monk").map_err(debug)?;
    owner
        .root
        .commit_character_build(
            owner.character,
            owner.holder,
            fence,
            BuildChangeRequest {
                occurrence: BuildOccurrence::from_bytes(id(30)).map_err(debug)?,
                cause: BuildCause::VocationChoice,
                before,
                after,
                pruned_stance: None,
            },
            formula,
        )
        .await
        .map_err(debug)?;
    // The pre-admitted fixture goes straight to serving, past fresh admission's slot initialization.
    let budget = AdmissionRetryBudget::for_command(&h.root);
    owner
        .admit_prey_with_budget(admitted, Some(&budget))
        .await
        .map_err(debug)?;
    support::with_step_peer(owner, admitted, async |mut session| {
        let mut panel = PreyPanel { selected: true, ..Default::default() };
        let query = ui::request(&mut panel, Intent::Refresh).ok_or("Prey query")?;
        let response = prey::send(&mut session, &query).await?;
        assert!(ui::apply_result(&mut panel, &response));
        let slot = panel.slot(1).ok_or("free slot")?;
        assert_eq!(slot.state, 1);
        assert_eq!(slot.creatures.len(), 9);
        let first = slot.creatures.first().ok_or("first candidate")?.clone();
        assert!(panel.choose_candidate(1, 1));
        let request = ui::request(&mut panel, Intent::Select { slot: 1 }).ok_or("select candidate")?;
        let accepted = prey::send(&mut session, &request).await?;
        assert_eq!(accepted.status, client::CommandStatus::Accepted);
        assert!(ui::apply_result(&mut panel, &accepted));
        let slot = panel.slot(1).ok_or("active slot")?;
        assert_eq!((slot.state, slot.selected.as_str(), slot.hunting_seconds), (2, first.as_str(), 7200));

        let locked = wire::Request::ListReroll { slot: 3 };
        panel.pending = Some(locked.clone());
        let refused = prey::send(&mut session, &locked).await?;
        assert_eq!(refused.status, client::CommandStatus::Rejected);
        ui::apply_result(&mut panel, &refused);
        assert!(panel.feedback.is_some());
        assert_eq!(panel.slot(1).ok_or("retained active slot")?.selected, first);
        let stored: (String, i32) = sqlx::query_as("SELECT creature_key,hunting_s_left FROM game_character_prey_slots WHERE slot=1 AND state='ACTIVE'")
            .fetch_one(&h.pool).await?;
        assert_eq!(stored, (first, 7200));
        Ok(())
    }).await
}
