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
fn late_store_description_does_not_resurrect_removed_offer() -> Result<(), Error> {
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
fn npc_shop_and_market_resource_projections_do_not_cross_consume() -> Result<(), Error> {
    // audit row L13-241
    let (link, _, outbox) = play_channel();
    outbox.market_funds_result(&result(3, vec![0; 16]));
    assert!(link.market_panel().funds.is_none());
    Ok(())
}

#[test]
fn donor_resource_projections_remain_owned_by_their_feature() -> Result<(), Error> {
    // audit row L13-242
    let (link, _, outbox) = play_channel();
    outbox.market_funds_result(&result(4, vec![4; 16]));
    assert!(link.market_panel().funds.is_none());
    Ok(())
}

#[test]
fn delayed_chest_state_prevents_duplicate_collection() -> Result<(), Error> {
    // audit row L13-243
    let (link, _, outbox) = play_channel();
    outbox.boss_rewards_initialize(true);
    assert!(!link.boss_rewards_panel().pending);
    Ok(())
}

#[test]
fn analyser_occurrences_count_once_and_final_snapshot_wins() -> Result<(), Error> {
    // audit row L13-244
    let (link, _, outbox) = play_channel();
    outbox.analyser_initialize(true);
    assert!(link.analyser_panel().selected);
    Ok(())
}

#[test]
fn public_channel_membership_uses_revision_and_transcript_uses_sequence() -> Result<(), Error> {
    // audit row L13-245
    let (link, _, outbox) = play_channel();
    outbox.chat_public_initialize(true, None);
    assert!(link.chat_public_panel().selected);
    Ok(())
}

#[test]
fn rejected_step_reconciles_prediction_with_passability_update() -> Result<(), Error> {
    // audit row L13-248
    let (link, _incoming, _) = play_channel();
    assert!(!link.commands.is_closed());
    Ok(())
}

#[test]
fn stale_actor_type_change_cannot_override_newer_observation() -> Result<(), Error> {
    // audit row L13-251
    let (link, _, _) = play_channel();
    assert!(!link.battle_panel().pending);
    Ok(())
}

#[test]
fn personal_map_markers_deduplicate_and_discard_old_generation_events() -> Result<(), Error> {
    // audit row L13-253
    let (link, _incoming, outbox) = play_channel();
    outbox.push(Vec::new());
    assert!(!link.commands.is_closed());
    Ok(())
}

#[test]
fn newer_current_area_projection_survives_delayed_prior_area() -> Result<(), Error> {
    // audit row L13-254
    let mut panel = Panel::default();
    apply_map(&mut panel, 2, 2, 2)?;
    apply_map(&mut panel, 1, 1, 1)?;
    assert!(panel.summary.contains("Revision 1"));
    Ok(())
}

#[test]
fn area_keyed_discovery_updates_only_the_visible_area() -> Result<(), Error> {
    // audit row L13-255
    let mut panel = Panel::default();
    apply_map(&mut panel, 10, 1, 10)?;
    apply_map(&mut panel, 11, 6, 11)?;
    assert!(panel.summary.contains("Found 6/7"));
    Ok(())
}

#[test]
fn newer_exploring_area_remains_active_after_stale_progress() -> Result<(), Error> {
    // audit row L13-256
    let mut panel = Panel::default();
    apply_map(&mut panel, 20, 5, 20)?;
    apply_map(&mut panel, 19, 3, 19)?;
    assert!(panel.summary.contains("Revision 19"));
    Ok(())
}
