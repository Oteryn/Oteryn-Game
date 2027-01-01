use super::super::{
    charm_progression_fixtures,
    fixture::{Harness, debug},
};
use super::TestResult;
use super::support::{self, Client, runtime::charm_progression as wire};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_ui::charm_progression::Panel;
use wire::{CharmProgressionAction as Action, CharmProgressionOutcome as Outcome};

const RAT: &str = "oteryn:creature.rat";

#[test]
fn client_e2e_p01_bestiary_completion_and_locked_charm() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    support::scenario(support::Case::P01)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let reward = owner.reward_table().row(RAT).map_err(debug)?;
    let race = reward.race.as_ref().ok_or("Rat Bestiary catalogue")?;
    charm_progression_fixtures::seed(h, &[race]).await?;
    support::with_step_peer(owner, admitted, async |mut session| {
        let query = send(&mut session, Action::Query).await?;
        assert_eq!(query.outcome, Outcome::Query);
        assert!(query.charms.charm_points_available > 0);
        let totals = query.totals.as_ref().ok_or("missing charm totals")?;
        assert_eq!(totals.points_earned, query.charms.charm_points_available);
        assert!(totals.bestiary_max >= totals.points_earned);
        assert!(totals.echoes_max >= totals.echoes_earned);
        let mut panel = Panel {
            selected: true,
            reply: Some(query.clone()),
            ..Default::default()
        };
        let cards = panel.race_cards();
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].kill_count, race.final_kill_threshold());
        assert!(cards[0].is_complete());

        let charm = query
            .charms
            .charms
            .iter()
            .find(|charm| charm.unlocked_stage == 0)
            .ok_or("locked charm")?;
        let refusal = send(
            &mut session,
            Action::Assign {
                charm: charm.charm,
                race: cards[0].race,
            },
        )
        .await?;
        assert_eq!(
            refusal.outcome,
            Outcome::Assign(wire::charm::CharmAssignDisposition::CharmLocked)
        );
        assert_eq!(refusal.bestiary, query.bestiary);
        assert_eq!(refusal.charms, query.charms);
        panel.reply = Some(refusal);
        assert!(panel.race_cards()[0].is_complete());
        let stored: Vec<(String, i64)> =
            sqlx::query_as("SELECT race_key,kill_count FROM game_character_bestiary_progress")
                .fetch_all(&h.pool)
                .await?;
        assert_eq!(
            stored,
            [(RAT.to_owned(), i64::from(race.final_kill_threshold()))]
        );
        Ok(())
    })
    .await
}

async fn send(session: &mut Client, action: Action) -> TestResult<wire::CharmProgressionReply> {
    let command = support::runtime::raw_feature::FeatureCommand {
        capability: wire::CAPABILITY_BESTIARY_CHARM_PROGRESSION_V1,
        kind: wire::COMMAND_TYPE_CHARM_PROGRESSION,
        payload: wire::encode_charm_progression_with_totals(&action).map_err(debug)?,
    };
    let result = support::runtime::raw_feature::send(session, &command).await?;
    assert_eq!(result.status, support::runtime::CommandStatus::Accepted);
    wire::decode_charm_progression_reply(&result.payload).map_err(debug)
}
