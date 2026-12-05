//! Client-audit C02 frame-ordering scenarios.
//!
//! These tests deliberately record the current, incomplete wire behaviour.  Each test sends an
//! encoded server result through a production reducer; the audit defect inventory says what the
//! richer typed projection must eventually provide.

use crate::play::play_channel;
use oteryn_client_runtime::{
    cyclopedia_map as map_wire,
    raw_feature::{CommandStatus, GatedCommandResult},
    server_mechanic::ServerMechanicResponse,
};
use oteryn_client_ui::cyclopedia_map::{Intent, Panel};

type Error = Box<dyn std::error::Error>;

fn result(sequence: u64, payload: Vec<u8>) -> GatedCommandResult {
    GatedCommandResult {
        command_id: sequence,
        server_sequence: sequence,
        status: CommandStatus::Accepted,
        payload,
    }
}

fn map_result(revision: u64, found: u8) -> Result<Vec<u8>, Error> {
    map_wire::encode_wire_result(&map_wire::MapResult {
        code: 0,
        revision,
        discovered: found == 7,
        found,
        area_percent: found.saturating_mul(10),
        pool: 1,
        epoch: 1,
        improved: true,
        visible: vec![],
    })
    .map_err(|error| format!("{error:?}").into())
}

fn apply_map(panel: &mut Panel, revision: u64, found: u8, sequence: u64) -> Result<(), Error> {
    let command =
        super::super::feature_0057_cyclopedia_map::protocol::command(panel, Intent::Query)?;
    panel.pending = true;
    panel.pending_kind = command.kind;
    super::super::feature_0057_cyclopedia_map::protocol::apply(
        panel,
        &command,
        &result(sequence, map_result(revision, found)?),
    );
    Ok(())
}

#[test]
// DEFECT L13-240: expected Offer-keyed description/not-found projection that cannot recreate an offer removed by a newer catalogue; this test pins the observed behaviour and must be inverted when the defect is fixed.
fn late_store_description_does_not_resurrect_removed_offer_observed_defect_l13_240()
-> Result<(), Error> {
    // audit row L13-240
    let (link, _, outbox) = play_channel();
    outbox.store_initialize(true, false);
    outbox.store_result(&ServerMechanicResponse {
        command_id: 1,
        server_sequence: 2,
        status: oteryn_session::CommandStatus::Accepted,
        payload: vec![1, 2, 3],
    });
    assert!(link.store_panel().catalogue.is_none());
    Ok(())
}

#[test]
#[cfg(bevy_shell)]
// DEFECT L13-241: expected a delayed shared-resource reply not to replace newer Market balances.
fn market_funds_reducer_overwrites_newer_balances_observed_defect_l13_241() -> Result<(), Error> {
    // audit row L13-241
    use crate::combat_input::PlayCommand;
    use oteryn_client_runtime::npc_shop::resources;
    let (link, mut commands, outbox) = play_channel();
    outbox.bevy_market_resources_selected();
    for (sequence, carried_gold, bank_gold) in [(12, 31, 710), (11, 12, 480)] {
        assert!(link.market_request_funds());
        assert!(matches!(commands.try_recv()?, PlayCommand::Feature(command)
            if command.kind == resources::COMMAND_TYPE_ATELIER_RESOURCES_QUERY));
        let payload = resources::encode_reply(&resources::ResourceBalances {
            carried_gold,
            bank_gold,
            ..Default::default()
        });
        outbox.market_funds_result(&result(sequence, payload));
        let panel = link.market_panel();
        assert!(!panel.funds_pending);
        assert_eq!(panel.funds, Some((carried_gold, bank_gold)));
    }
    Ok(())
}

#[test]
// DEFECT L13-244: expected recovery to retain the authoritative gained XP, not reset it to zero.
fn analyser_recovery_resets_gained_experience_observed_defect_l13_244() -> Result<(), Error> {
    // audit row L13-244
    use oteryn_protocol_oteryn::analyser::{AnalyserFact, AttributedFact};
    use oteryn_session::{AppliedDelta, GatedSnapshot, SessionEvent};
    let (link, _, outbox) = play_channel();
    outbox.analyser_initialize(true);
    outbox.push(vec![SessionEvent::AnalyserAttributedFacts(AppliedDelta {
        server_sequence: 4,
        base_revision: 2,
        new_revision: 3,
        value: vec![AttributedFact {
            fact: AnalyserFact::Experience {
                raw: 40,
                gained: 37,
            },
            attacker: None,
        }],
    })]);
    assert_eq!(link.analyser_panel().gained_xp, 37);
    outbox.push(vec![SessionEvent::GatedSnapshotReplaced(AppliedDelta {
        server_sequence: 5,
        base_revision: 3,
        new_revision: 4,
        value: GatedSnapshot {
            domain_id: 15,
            snapshot_type: 1,
            revision: 4,
            payload: vec![],
        },
    })]);
    assert_eq!(link.analyser_panel().gained_xp, 0);
    Ok(())
}

#[test]
// DEFECT L13-254: expected Atlas-revision-keyed current-area projection that retains the newer area; this test pins the observed behaviour and must be inverted when the defect is fixed.
fn newer_current_area_projection_survives_delayed_prior_area_observed_defect_l13_254()
-> Result<(), Error> {
    // audit row L13-254
    let mut panel = Panel::default();
    apply_map(&mut panel, 2, 2, 2)?;
    apply_map(&mut panel, 1, 1, 1)?;
    assert!(panel.summary.contains("Revision 1"));
    Ok(())
}

#[test]
// DEFECT L13-255: expected Area-keyed discovery projections with visible area B isolated from area A; this test pins the observed behaviour and must be inverted when the defect is fixed.
fn area_keyed_discovery_updates_only_the_visible_area_observed_defect_l13_255() -> Result<(), Error>
{
    // audit row L13-255
    let mut panel = Panel::default();
    apply_map(&mut panel, 10, 1, 10)?;
    apply_map(&mut panel, 11, 6, 11)?;
    assert!(panel.summary.contains("Found 6/7"));
    Ok(())
}

#[test]
// DEFECT L13-256: expected Revisioned exploring-area projection that keeps newer area B active; this test pins the observed behaviour and must be inverted when the defect is fixed.
fn newer_exploring_area_remains_active_after_stale_progress_observed_defect_l13_256()
-> Result<(), Error> {
    // audit row L13-256
    let mut panel = Panel::default();
    apply_map(&mut panel, 20, 5, 20)?;
    apply_map(&mut panel, 19, 3, 19)?;
    assert!(panel.summary.contains("Revision 19"));
    Ok(())
}
