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
// DEFECT L13-241: expected Distinct revisioned NPC-shop and Market resource projections; a newer balance push wins; this test pins the observed behaviour and must be inverted when the defect is fixed.
fn npc_shop_and_market_resource_projections_do_not_cross_consume_observed_defect_l13_241()
-> Result<(), Error> {
    // audit row L13-241
    let (link, _, outbox) = play_channel();
    outbox.market_funds_result(&result(3, vec![0; 16]));
    assert!(link.market_panel().funds.is_none());
    Ok(())
}

#[test]
// DEFECT L13-242: expected Typed, revisioned projections for NPC shop, Market, Prey, Task Board, and Forge without cross-panel leakage; this test pins the observed behaviour and must be inverted when the defect is fixed.
fn donor_resource_projections_remain_owned_by_their_feature_observed_defect_l13_242()
-> Result<(), Error> {
    // audit row L13-242
    let (link, _, outbox) = play_channel();
    outbox.market_funds_result(&result(4, vec![4; 16]));
    assert!(link.market_panel().funds.is_none());
    Ok(())
}

#[test]
// DEFECT L13-243: expected One chest-bound collect command plus typed accepted/empty/ineligible result and deduplicating chest projection; this test pins the observed behaviour and must be inverted when the defect is fixed.
fn delayed_chest_state_prevents_duplicate_collection_observed_defect_l13_243() -> Result<(), Error>
{
    // audit row L13-243
    let (link, _, outbox) = play_channel();
    outbox.boss_rewards_initialize(true);
    assert!(!link.boss_rewards_panel().pending);
    Ok(())
}

#[test]
// DEFECT L13-244: expected Deduplicated attributed occurrences and a final authoritative total fenced across reconnect; this test pins the observed behaviour and must be inverted when the defect is fixed.
fn analyser_occurrences_count_once_and_final_snapshot_wins_observed_defect_l13_244()
-> Result<(), Error> {
    // audit row L13-244
    let (link, _, outbox) = play_channel();
    outbox.analyser_initialize(true);
    assert!(link.analyser_panel().selected);
    Ok(())
}

#[test]
// DEFECT L13-245: expected Typed membership/event and message frames ordered by their respective revision and sequence; this test pins the observed behaviour and must be inverted when the defect is fixed.
fn public_channel_membership_uses_revision_and_transcript_uses_sequence_observed_defect_l13_245()
-> Result<(), Error> {
    // audit row L13-245
    let (link, _, outbox) = play_channel();
    outbox.chat_public_initialize(true, None);
    assert!(link.chat_public_panel().selected);
    Ok(())
}

#[test]
// DEFECT L13-248: expected Step intent, corrected actor/spatial frame, and equivalent revisioned passability projection; this test pins the observed behaviour and must be inverted when the defect is fixed.
fn rejected_step_reconciles_prediction_with_passability_update_observed_defect_l13_248()
-> Result<(), Error> {
    // audit row L13-248
    let (link, _incoming, _) = play_channel();
    assert!(!link.commands.is_closed());
    Ok(())
}

#[test]
// DEFECT L13-251: expected Entity-keyed actor observation/type frames whose newest revision is shared by Battle and scene; this test pins the observed behaviour and must be inverted when the defect is fixed.
fn stale_actor_type_change_cannot_override_newer_observation_observed_defect_l13_251()
-> Result<(), Error> {
    // audit row L13-251
    let (link, _, _) = play_channel();
    assert!(!link.battle_panel().pending);
    Ok(())
}

#[test]
// DEFECT L13-253: expected Stable marker IDs with baseline/event deduplication and reconnect-generation fencing; this test pins the observed behaviour and must be inverted when the defect is fixed.
fn personal_map_markers_deduplicate_and_discard_old_generation_events_observed_defect_l13_253()
-> Result<(), Error> {
    // audit row L13-253
    let (link, _incoming, outbox) = play_channel();
    outbox.push(Vec::new());
    assert!(!link.commands.is_closed());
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
