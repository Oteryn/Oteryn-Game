//! W19: ordinary framed USE in actual House custody, including a real guest ACL.
use super::TestResult;
use super::house_balloon_fixtures::{Case, run_case};
use super::house_balloon_fixtures::{Case, MoveCheck, run_case};

#[test]
fn w19_house_balloon_guest_uses_real_map_handle_and_replays() -> TestResult {
    run_case(Case::Placed)
}

#[test]
fn w19_house_balloon_carried_inside_uses_existing_inventory_capability() -> TestResult {
    run_case(Case::Carried)
}

#[test]
fn w19_house_balloon_nested_uses_actual_container_command_and_replays() -> TestResult {
    run_case(Case::Nested)
}

#[test]
fn w19_house_balloon_outside_house_and_changed_character_custody_refuse() -> TestResult {
    run_case(Case::Foreign)
}

#[test]
fn w18_house_static_windows_preserve_current_house_fence() -> TestResult {
    run_case(Case::StaticWindow)
}

#[test]
fn w18_house_container_opens_nested_moves_replay_and_fences_actual_owner() -> TestResult {
    run_case(Case::Container)
}

#[test]
fn house_tile_acl_denial_preserves_legacy_move_bytes_and_requires_negotiation() -> TestResult {
    use oteryn_protocol_oteryn::refusal_detail::{
        CAPABILITY_HOUSE_ITEM_MOVE_REFUSAL_V1, CAPABILITY_REFUSAL_DETAIL_V1,
    };

    run_case(Case::ContainerAccess(
        &[4, 6, 11, 12, 14, 15, 18, 49, 86],
        &[0x08, 0x09],
    ))?;
    run_case(Case::ContainerAccess(
        &[
            4,
            6,
            11,
            12,
            14,
            15,
            18,
            49,
            CAPABILITY_REFUSAL_DETAIL_V1,
            86,
        ],
        &[0x08, 0x09, 0x78, 0x01],
    ))?;
    run_case(Case::ContainerAccess(
        &[
            4,
            6,
            11,
            12,
            14,
            15,
            18,
            49,
            CAPABILITY_REFUSAL_DETAIL_V1,
            86,
            CAPABILITY_HOUSE_ITEM_MOVE_REFUSAL_V1,
        ],
        &[0x08, 0x09, 0x78, 0x09],
    ))
}

#[test]
fn house_container_slotted_move_over_connection_postgres() -> TestResult {
    run_case(Case::ContainerMove(None, MoveCheck::Standard))
}

#[test]
fn house_container_move_awaits_acknowledgement_past_issuance_deadline_postgres() -> TestResult {
    use crate::gameplay_transport::loop_move::HouseMoveCommitFault;
    run_case(Case::ContainerMove(
        Some(HouseMoveCommitFault::DelayedResponse),
        MoveCheck::Standard,
    ))
}

#[test]
fn house_container_committed_move_recovers_from_lost_response_postgres() -> TestResult {
    use crate::gameplay_transport::loop_move::HouseMoveCommitFault;
    run_case(Case::ContainerMove(Some(
        HouseMoveCommitFault::LostResponse,
    ), MoveCheck::Standard))
}

#[test]
fn house_container_rolled_back_move_releases_original_reservation_postgres() -> TestResult {
    use crate::gameplay_transport::loop_move::HouseMoveCommitFault;
    run_case(Case::ContainerMove(Some(HouseMoveCommitFault::Rollback), MoveCheck::Standard))
}

#[test]
fn house_container_committed_move_recovers_after_acl_revocation_postgres() -> TestResult {
    use crate::gameplay_transport::loop_move::HouseMoveCommitFault;
    run_case(Case::ContainerMove(
        Some(HouseMoveCommitFault::LostResponse),
        MoveCheck::Revoked,
    ))
}

#[test]
fn house_container_move_rejects_stale_observed_parent_postgres() -> TestResult {
    run_case(Case::ContainerMove(None, MoveCheck::StaleSource))
}

#[test]
fn house_container_receipt_read_failure_waits_for_recovery_postgres() -> TestResult {
    run_case(Case::ContainerMove(None, MoveCheck::ReceiptReadFailed))
}

#[test]
fn house_container_keeps_pending_move_when_equipment_receipt_read_fails_postgres() -> TestResult {
    run_case(Case::ContainerMove(None, MoveCheck::EquipmentReceiptReadFailed))
}

#[test]
fn house_container_sequences_rejection_after_commit_rollback_postgres() -> TestResult {
    run_case(Case::ContainerMove(None, MoveCheck::CommitRejected))
}

#[test]
fn house_guard_parked_move_resumes_after_wake_probe_failure_postgres() -> TestResult {
    run_case(Case::ContainerMove(None, MoveCheck::GuardParkedReceiptReadFailed))
}

#[test]
fn house_container_probe_busy_eof_resumes_postgres() -> TestResult {
    run_case(Case::ContainerMove(None, MoveCheck::ProbeBusyEof))
}

#[test]
fn w18_house_native_chair_rotates_through_existing_item_owner() -> TestResult {
    run_case(Case::Decoration(2358, 2359))
}

#[test]
fn w18_house_native_cupboard_rotation_keeps_instance_and_capacity() -> TestResult {
    run_case(Case::Decoration(34278, 34276))
}

#[test]
fn w18_house_unavailable_native_target_returns_original_furniture_26099() -> TestResult {
    run_case(Case::NativeNoop(26099))
}

#[test]
fn w18_house_unavailable_native_target_returns_original_cupboard() -> TestResult {
    run_case(Case::NativeNoop(34276))
}

#[test]
fn w18_house_unavailable_native_target_returns_original_zao_cabinet() -> TestResult {
    run_case(Case::NativeNoop(37782))
}

#[test]
fn w18_house_conflicting_carpet_refuses_without_receipt_or_source_mutation() -> TestResult {
    run_case(Case::CarpetTile {
        other: 23431,
        removed: false,
    })
}

#[test]
fn w18_house_auto_carpet_top_retires_only_clicked_carpet_and_replays() -> TestResult {
    run_case(Case::CarpetTile {
        other: 5302,
        removed: true,
    })
}

#[test]
fn w18_house_carpet_uses_source_pair_and_replays_without_second_fold() -> TestResult {
    run_case(Case::Decoration(22736, 22737))
}

#[test]
fn w18_house_empty_bathtub_drains_under_native_occupancy_owner() -> TestResult {
    run_case(Case::Decoration(26077, 26076))
}

#[test]
fn w18_house_music_advances_existing_achievement_without_mutating_instrument() -> TestResult {
    run_case(Case::Decoration(2959, 2959))
}

#[test]
fn w18_house_both_harp_forms_emit_global_green_notes() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    for form in [2963, 2964] {
        run_case(Case::Decoration(form, form))?;
    }
    Ok(())
}

#[test]
fn w18_house_fish_tank_retains_exact_plunging_fish_effect() -> TestResult {
    run_case(Case::Decoration(23691, 23691))
}

#[test]
fn w18_house_birdcage_audits_source_outcome_without_minting() -> TestResult {
    run_case(Case::Decoration(2976, 2975))
}

#[test]
fn w18_house_birdcage_sings_on_old_false_positive_draw() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    run_case(Case::Decoration(2976, 2976))
}

#[test]
fn w18_house_mirror_cooldown_is_durable_and_replay_is_read_only() -> TestResult {
    run_case(Case::Decoration(2603, 2603))
}

#[test]
fn w18_house_magic_tree_transforms_once_under_current_house_custody() -> TestResult {
    run_case(Case::Decoration(26189, 26193))
}

#[test]
fn w18_house_timed_rotation_resets_timer_and_catches_up_all_phases() -> TestResult {
    run_case(Case::TimedRotation)
}

#[test]
fn w18_house_timed_near_expiry_rotation_advances_counterpart_phase() -> TestResult {
    run_case(Case::TimedNearExpiry)
}

#[test]
fn w18_house_timed_wrap_clears_timer_and_unwrap_restarts_full_duration() -> TestResult {
    run_case(Case::TimedWrap)
}

#[test]
fn w18_house_static_aqueduct_rotates_and_decays() -> TestResult {
    run_case(Case::StaticAqueduct)
}

#[test]
fn w18_house_bed_kit_replaces_both_tiles_and_replays() -> TestResult {
    run_case(Case::BedKit(831))
}

#[test]
fn w18_house_remaining_bed_kits_persist_both_source_parts() -> TestResult {
    for kit in [832, 833, 834, 17972] {
        run_case(Case::BedKit(kit))?;
    }
    Ok(())
}

#[test]
fn w18_house_container_capacity_v2_retains_legacy_bound_and_preserves_graph() -> TestResult {
    run_case(Case::ContainerCapacity)
}

#[test]
fn house_lantern_lost_ack_preserves_wire_and_pending_receipt() -> TestResult {
    run_case(Case::Lantern {
        equipped: false,
        lost_ack: true,
        placed: false,
        definition: true,
        source: 23734,
    })
}

#[test]
fn house_lantern_uses_all_three_sources() -> TestResult {
    let modes = [(false, false), (false, true), (true, false)];
    for source in [23734, 23738] {
        for (placed, definition) in modes {
            run_case(Case::Lantern {
                equipped: false,
                lost_ack: false,
                placed,
                definition,
                source,
            })?;
        }
    }
    Ok(())
}

#[test]
fn house_equipped_lantern_preserves_extra_slot() -> TestResult {
    for (source, definition) in [(23734, true), (23738, false)] {
        run_case(Case::Lantern {
            equipped: true,
            lost_ack: false,
            placed: false,
            definition,
            source,
        })?;
    }
    Ok(())
}
