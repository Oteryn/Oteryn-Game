//! Runs the window tests of `oteryn_client_play::play` under the paths they have there.
mod session_loop {
    mod lane01_activity_tests {
        #[test]
        fn activity_barrier_preserves_diagnostic_with_narrower_destination_selection()
        -> Result<(), String> {
            crate::window_tests::install();
            crate::play::session_loop::lane01_activity_tests::activity_barrier_preserves_diagnostic_with_narrower_destination_selection().map_err(|error| error.to_string())
        }
    }
    mod lane01_end_tests {
        #[test]
        fn idle_server_diagnostic_reaches_login_with_the_validated_trace() -> Result<(), String> {
            crate::window_tests::install();
            crate::play::session_loop::lane01_end_tests::idle_server_diagnostic_reaches_login_with_the_validated_trace().map_err(|error| error.to_string())
        }

        #[test]
        fn pending_logout_preserves_a_command_path_diagnostic_without_trace() -> Result<(), String>
        {
            crate::window_tests::install();
            crate::play::session_loop::lane01_end_tests::pending_logout_preserves_a_command_path_diagnostic_without_trace().map_err(|error| error.to_string())
        }

        #[test]
        fn house_destination_protocol_error_reaches_login_with_destination_trace()
        -> Result<(), String> {
            crate::window_tests::install();
            crate::play::session_loop::lane01_end_tests::house_destination_protocol_error_reaches_login_with_destination_trace().map_err(|error| error.to_string())
        }

        #[test]
        fn rem01c_house_ack_survives_destination_snapshot_fault() -> Result<(), String> {
            crate::window_tests::install();
            crate::play::session_loop::lane01_end_tests::rem01c_house_ack_survives_destination_snapshot_fault().map_err(|error| error.to_string())
        }

        #[test]
        fn rem01c_destination_protocol_error_instead_of_chunk_reaches_login() -> Result<(), String>
        {
            crate::window_tests::install();
            crate::play::session_loop::lane01_end_tests::rem01c_destination_protocol_error_instead_of_chunk_reaches_login().map_err(|error| error.to_string())
        }

        #[test]
        fn live_force_disconnect_commits_unconfirmed_logout() -> Result<(), String> {
            crate::window_tests::install();
            crate::play::session_loop::lane01_end_tests::live_force_disconnect_commits_unconfirmed_logout().map_err(|error| error.to_string())
        }

        #[test]
        fn managed_preview_with_committed_body_is_fatal_without_move_advice() -> Result<(), String>
        {
            crate::window_tests::install();
            crate::play::session_loop::lane01_end_tests::managed_preview_with_committed_body_is_fatal_without_move_advice().map_err(|error| error.to_string())
        }

        #[test]
        fn managed_confirm_with_preview_body_is_fatal_with_move_advice() -> Result<(), String> {
            crate::window_tests::install();
            crate::play::session_loop::lane01_end_tests::managed_confirm_with_preview_body_is_fatal_with_move_advice().map_err(|error| error.to_string())
        }

        #[test]
        fn legacy_activity_snapshot_uses_destination_diagnostic() -> Result<(), String> {
            crate::window_tests::install();
            crate::play::session_loop::lane01_end_tests::legacy_activity_snapshot_uses_destination_diagnostic().map_err(|error| error.to_string())
        }

        #[test]
        fn activity_barrier_uses_destination_diagnostic() -> Result<(), String> {
            crate::window_tests::install();
            crate::play::session_loop::lane01_end_tests::activity_barrier_uses_destination_diagnostic().map_err(|error| error.to_string())
        }

        #[test]
        fn activity_acknowledgement_uses_destination_diagnostic() -> Result<(), String> {
            crate::window_tests::install();
            crate::play::session_loop::lane01_end_tests::activity_acknowledgement_uses_destination_diagnostic().map_err(|error| error.to_string())
        }

        #[test]
        fn issued_move_advice_survives_a_committed_activity_handoff_without_replay()
        -> Result<(), String> {
            crate::window_tests::install();
            crate::play::session_loop::lane01_end_tests::issued_move_advice_survives_a_committed_activity_handoff_without_replay().map_err(|error| error.to_string())
        }
    }
    mod lane01_imbue_race_tests {
        #[test]
        fn bound_shrine_apply_loss_retains_paid_advice() -> Result<(), String> {
            crate::window_tests::install();
            crate::play::session_loop::lane01_imbue_race_tests::bound_shrine_apply_loss_retains_paid_advice().map_err(|error| error.to_string())
        }

        #[test]
        fn held_paid_imbue_result_is_visible_after_logout_refusal() -> Result<(), String> {
            crate::window_tests::install();
            crate::play::session_loop::lane01_imbue_race_tests::held_paid_imbue_result_is_visible_after_logout_refusal().map_err(|error| error.to_string())
        }

        #[test]
        fn held_imbue_success_reaches_play_end_after_logout_transport_loss() -> Result<(), String> {
            crate::window_tests::install();
            crate::play::session_loop::lane01_imbue_race_tests::held_imbue_success_reaches_play_end_after_logout_transport_loss().map_err(|error| error.to_string())
        }

        #[test]
        fn issued_protection_excludes_type_85() -> Result<(), String> {
            crate::window_tests::install();
            crate::play::session_loop::lane01_imbue_race_tests::issued_protection_excludes_type_85()
                .map_err(|error| error.to_string())
        }

        #[test]
        fn issued_type_85_excludes_protection() -> Result<(), String> {
            crate::window_tests::install();
            crate::play::session_loop::lane01_imbue_race_tests::issued_type_85_excludes_protection()
                .map_err(|error| error.to_string())
        }

        #[test]
        fn details_loss_has_no_paid_shrine_notice() -> Result<(), String> {
            crate::window_tests::install();
            crate::play::session_loop::lane01_imbue_race_tests::details_loss_has_no_paid_shrine_notice().map_err(|error| error.to_string())
        }

        #[test]
        fn protection_loss_has_no_paid_shrine_notice() -> Result<(), String> {
            crate::window_tests::install();
            crate::play::session_loop::lane01_imbue_race_tests::protection_loss_has_no_paid_shrine_notice().map_err(|error| error.to_string())
        }

        #[test]
        fn tracker_loss_has_no_paid_shrine_notice() -> Result<(), String> {
            crate::window_tests::install();
            crate::play::session_loop::lane01_imbue_race_tests::tracker_loss_has_no_paid_shrine_notice().map_err(|error| error.to_string())
        }

        #[test]
        fn shrine_advice_survives_refused_logout_and_reopened_panel_without_quote()
        -> Result<(), String> {
            crate::window_tests::install();
            crate::play::session_loop::lane01_imbue_race_tests::shrine_advice_survives_refused_logout_and_reopened_panel_without_quote().map_err(|error| error.to_string())
        }

        #[test]
        fn closing_a_stale_shrine_binding_retires_apply_before_any_bytes() -> Result<(), String> {
            crate::window_tests::install();
            crate::play::session_loop::lane01_imbue_race_tests::closing_a_stale_shrine_binding_retires_apply_before_any_bytes().map_err(|error| error.to_string())
        }

        #[test]
        fn rem01c_held_imbue_survives_item_removal_and_logout_refusal() -> Result<(), String> {
            crate::window_tests::install();
            crate::play::session_loop::lane01_imbue_race_tests::rem01c_held_imbue_survives_item_removal_and_logout_refusal().map_err(|error| error.to_string())
        }

        #[test]
        fn rem01c_issued_imbue_survives_closing_and_reopening_shrine() -> Result<(), String> {
            crate::window_tests::install();
            crate::play::session_loop::lane01_imbue_race_tests::rem01c_issued_imbue_survives_closing_and_reopening_shrine().map_err(|error| error.to_string())
        }

        #[test]
        fn s6fu1_detached_imbue_ack_does_not_write_feedback_for_another_item() -> Result<(), String>
        {
            crate::window_tests::install();
            crate::play::session_loop::lane01_imbue_race_tests::s6fu1_detached_imbue_ack_does_not_write_feedback_for_another_item().map_err(|error| error.to_string())
        }
    }
    mod lane01_move_tests {
        #[test]
        fn counted_move_loses_the_exact_counted_write() -> Result<(), String> {
            crate::window_tests::install();
            crate::play::session_loop::lane01_move_tests::counted_move_loses_the_exact_counted_write().map_err(|error| error.to_string())
        }

        #[test]
        fn direct_container_move_loses_the_bound_parent_write() -> Result<(), String> {
            crate::window_tests::install();
            crate::play::session_loop::lane01_move_tests::direct_container_move_loses_the_bound_parent_write().map_err(|error| error.to_string())
        }

        #[test]
        fn browse_move_loses_the_browse_write() -> Result<(), String> {
            crate::window_tests::install();
            crate::play::session_loop::lane01_move_tests::browse_move_loses_the_browse_write()
                .map_err(|error| error.to_string())
        }

        #[test]
        fn filtered_bulk_loss_keeps_only_the_confirmed_prefix() -> Result<(), String> {
            crate::window_tests::install();
            crate::play::session_loop::lane01_move_tests::filtered_bulk_loss_keeps_only_the_confirmed_prefix().map_err(|error| error.to_string())
        }

        #[test]
        fn loaded_bulk_loss_keeps_only_the_confirmed_prefix() -> Result<(), String> {
            crate::window_tests::install();
            crate::play::session_loop::lane01_move_tests::loaded_bulk_loss_keeps_only_the_confirmed_prefix().map_err(|error| error.to_string())
        }

        #[test]
        fn bound_move_all_loss_keeps_only_the_confirmed_prefix() -> Result<(), String> {
            crate::window_tests::install();
            crate::play::session_loop::lane01_move_tests::bound_move_all_loss_keeps_only_the_confirmed_prefix().map_err(|error| error.to_string())
        }

        #[test]
        fn legacy_move_contents_loss_keeps_only_the_confirmed_prefix() -> Result<(), String> {
            crate::window_tests::install();
            crate::play::session_loop::lane01_move_tests::legacy_move_contents_loss_keeps_only_the_confirmed_prefix().map_err(|error| error.to_string())
        }

        #[test]
        fn zero_byte_bulk_failure_reports_the_confirmed_prefix_at_play_end() -> Result<(), String> {
            crate::window_tests::install();
            crate::play::session_loop::lane01_move_tests::zero_byte_bulk_failure_reports_the_confirmed_prefix_at_play_end().map_err(|error| error.to_string())
        }

        #[test]
        fn managed_confirm_loses_the_issued_confirmation() -> Result<(), String> {
            crate::window_tests::install();
            crate::play::session_loop::lane01_move_tests::managed_confirm_loses_the_issued_confirmation().map_err(|error| error.to_string())
        }

        #[test]
        fn unselected_item_move_releases_without_a_write_or_notice() -> Result<(), String> {
            crate::window_tests::install();
            crate::play::session_loop::lane01_move_tests::unselected_item_move_releases_without_a_write_or_notice().map_err(|error| error.to_string())
        }

        #[test]
        fn closed_move_queue_releases_without_a_write_or_notice() -> Result<(), String> {
            crate::window_tests::install();
            crate::play::session_loop::lane01_move_tests::closed_move_queue_releases_without_a_write_or_notice().map_err(|error| error.to_string())
        }

        #[test]
        fn wrong_move_reply_id_never_settles_as_definitive() -> Result<(), String> {
            crate::window_tests::install();
            crate::play::session_loop::lane01_move_tests::wrong_move_reply_id_never_settles_as_definitive().map_err(|error| error.to_string())
        }

        #[test]
        fn held_move_refusal_settles_after_logout_refusal() -> Result<(), String> {
            crate::window_tests::install();
            crate::play::session_loop::lane01_move_tests::held_move_refusal_settles_after_logout_refusal().map_err(|error| error.to_string())
        }

        #[test]
        fn held_definitive_move_survives_logout_transport_loss() -> Result<(), String> {
            crate::window_tests::install();
            crate::play::session_loop::lane01_move_tests::held_definitive_move_survives_logout_transport_loss().map_err(|error| error.to_string())
        }

        #[test]
        fn rem01c_held_move_survives_busy_then_eof_before_a_frame() -> Result<(), String> {
            crate::window_tests::install();
            crate::play::session_loop::lane01_move_tests::rem01c_held_move_survives_busy_then_eof_before_a_frame().map_err(|error| error.to_string())
        }

        #[test]
        fn rem01c_revoked_unwritten_bulk_child_keeps_the_confirmed_prefix() -> Result<(), String> {
            crate::window_tests::install();
            crate::play::session_loop::lane01_move_tests::rem01c_revoked_unwritten_bulk_child_keeps_the_confirmed_prefix().map_err(|error| error.to_string())
        }
    }
    mod lane01_outcome_tests {
        #[test]
        fn registered_house_negotiated_refusal_detail_reaches_panel() -> Result<(), String> {
            crate::window_tests::install();
            crate::play::session_loop::lane01_outcome_tests::registered_house_negotiated_refusal_detail_reaches_panel().map_err(|error| error.to_string())
        }

        #[test]
        fn registered_house_legacy_refusal_and_unselected_detail() -> Result<(), String> {
            crate::window_tests::install();
            crate::play::session_loop::lane01_outcome_tests::registered_house_legacy_refusal_and_unselected_detail().map_err(|error| error.to_string())
        }

        #[test]
        fn house_issued_bid_acl_and_guild_mutations_reach_login_advice() -> Result<(), String> {
            crate::window_tests::install();
            crate::play::session_loop::lane01_outcome_tests::house_issued_bid_acl_and_guild_mutations_reach_login_advice().map_err(|error| error.to_string())
        }

        #[test]
        fn issued_house_ownership_change_reaches_login_advice() -> Result<(), String> {
            crate::window_tests::install();
            crate::play::session_loop::lane01_outcome_tests::issued_house_ownership_change_reaches_login_advice().map_err(|error| error.to_string())
        }

        #[test]
        fn accepted_house_bid_refreshes_the_live_catalogue_from_the_shell() -> Result<(), String> {
            crate::window_tests::install();
            crate::play::session_loop::lane01_outcome_tests::accepted_house_bid_refreshes_the_live_catalogue_from_the_shell().map_err(|error| error.to_string())
        }

        #[test]
        fn imbue_accepted_reply_must_match_the_reserved_action() -> Result<(), String> {
            crate::window_tests::install();
            crate::play::session_loop::lane01_outcome_tests::imbue_accepted_reply_must_match_the_reserved_action().map_err(|error| error.to_string())
        }

        #[test]
        fn imbue_successful_apply_and_clear_invalidate_the_quote() -> Result<(), String> {
            crate::window_tests::install();
            crate::play::session_loop::lane01_outcome_tests::imbue_successful_apply_and_clear_invalidate_the_quote().map_err(|error| error.to_string())
        }

        #[test]
        fn imbue_issued_apply_and_clear_losses_reach_login_advice() -> Result<(), String> {
            crate::window_tests::install();
            crate::play::session_loop::lane01_outcome_tests::imbue_issued_apply_and_clear_losses_reach_login_advice().map_err(|error| error.to_string())
        }

        #[test]
        fn single_item_move_loss_reaches_login_advice() -> Result<(), String> {
            crate::window_tests::install();
            crate::play::session_loop::lane01_outcome_tests::single_item_move_loss_reaches_login_advice().map_err(|error| error.to_string())
        }

        #[test]
        fn container_bulk_loss_retains_confirmed_prefix_and_sends_no_third_move()
        -> Result<(), String> {
            crate::window_tests::install();
            crate::play::session_loop::lane01_outcome_tests::container_bulk_loss_retains_confirmed_prefix_and_sends_no_third_move().map_err(|error| error.to_string())
        }
    }
}
mod tests {
    mod feature_0039_timed_item {
        #[test]
        fn repair_from_aldo_conversation_uses_live_npc_identity() -> Result<(), String> {
            crate::window_tests::install();
            crate::play::tests::feature_0039_timed_item::repair_from_aldo_conversation_uses_live_npc_identity().map_err(|error| error.to_string())
        }

        #[test]
        fn timed_item_menu_retries_expired_boots_once_with_the_server_revision()
        -> Result<(), String> {
            crate::window_tests::install();
            crate::play::tests::feature_0039_timed_item::timed_item_menu_retries_expired_boots_once_with_the_server_revision().map_err(|error| error.to_string())
        }

        #[test]
        fn timed_item_menu_offers_the_newest_worn_pair_for_repair() -> Result<(), String> {
            crate::window_tests::install();
            crate::play::tests::feature_0039_timed_item::timed_item_menu_offers_the_newest_worn_pair_for_repair().map_err(|error| error.to_string())
        }
    }
    mod feature_0054_training {
        #[test]
        fn training_batch_completion_requires_the_offline_server_receipt_and_survives_session_end()
        -> Result<(), String> {
            crate::window_tests::install();
            crate::play::tests::feature_0054_training::training_batch_completion_requires_the_offline_server_receipt_and_survives_session_end().map_err(|error| error.to_string())
        }

        mod offline_choice {
            #[test]
            fn gap_0604_offline_training_skill_choice() -> Result<(), String> {
                crate::window_tests::install();
                crate::play::tests::feature_0054_training::offline_choice::gap_0604_offline_training_skill_choice().map_err(|error| error.to_string())
            }

            #[test]
            fn gap_0604_training_without_choice_keeps_old_statue_bytes() -> Result<(), String> {
                crate::window_tests::install();
                crate::play::tests::feature_0054_training::offline_choice::gap_0604_training_without_choice_keeps_old_statue_bytes().map_err(|error| error.to_string())
            }
        }
    }
    mod feature_0195_weapon_proficiency {
        mod live_state {
            mod houses_world {
                #[test]
                fn proficiency_houses_query_keeps_not_found_notice() -> Result<(), String> {
                    crate::window_tests::install();
                    crate::play::tests::feature_0195_weapon_proficiency::live_state::houses_world::proficiency_houses_query_keeps_not_found_notice().map_err(|error| error.to_string())
                }

                #[test]
                fn proficiency_houses_map_keeps_not_found_notice() -> Result<(), String> {
                    crate::window_tests::install();
                    crate::play::tests::feature_0195_weapon_proficiency::live_state::houses_world::proficiency_houses_map_keeps_not_found_notice().map_err(|error| error.to_string())
                }

                #[test]
                fn proficiency_houses_query_keeps_retry_exhaustion_notice() -> Result<(), String> {
                    crate::window_tests::install();
                    crate::play::tests::feature_0195_weapon_proficiency::live_state::houses_world::proficiency_houses_query_keeps_retry_exhaustion_notice().map_err(|error| error.to_string())
                }

                #[test]
                fn proficiency_houses_map_keeps_retry_exhaustion_notice() -> Result<(), String> {
                    crate::window_tests::install();
                    crate::play::tests::feature_0195_weapon_proficiency::live_state::houses_world::proficiency_houses_map_keeps_retry_exhaustion_notice().map_err(|error| error.to_string())
                }

                #[test]
                fn proficiency_houses_edit_before_startup_keeps_original_lookup_key()
                -> Result<(), String> {
                    crate::window_tests::install();
                    crate::play::tests::feature_0195_weapon_proficiency::live_state::houses_world::proficiency_houses_edit_before_startup_keeps_original_lookup_key().map_err(|error| error.to_string())
                }
            }
            mod matched_outcome {
                #[test]
                fn proficiency_matched_outcome_survives_resets_until_panel_opens()
                -> Result<(), String> {
                    crate::window_tests::install();
                    crate::play::tests::feature_0195_weapon_proficiency::live_state::matched_outcome::proficiency_matched_outcome_survives_resets_until_panel_opens().map_err(|error| error.to_string())
                }

                #[test]
                fn proficiency_matched_outcome_survives_houses_query_with_trailing_space()
                -> Result<(), String> {
                    crate::window_tests::install();
                    crate::play::tests::feature_0195_weapon_proficiency::live_state::matched_outcome::proficiency_matched_outcome_survives_houses_query_with_trailing_space().map_err(|error| error.to_string())
                }

                #[test]
                fn proficiency_projected_matched_outcomes_survive_resets() -> Result<(), String> {
                    crate::window_tests::install();
                    crate::play::tests::feature_0195_weapon_proficiency::live_state::matched_outcome::proficiency_projected_matched_outcomes_survive_resets().map_err(|error| error.to_string())
                }

                #[test]
                fn proficiency_dismiss_advances_each_ordered_pair_of_recovered_outcomes()
                -> Result<(), String> {
                    crate::window_tests::install();
                    crate::play::tests::feature_0195_weapon_proficiency::live_state::matched_outcome::proficiency_dismiss_advances_each_ordered_pair_of_recovered_outcomes().map_err(|error| error.to_string())
                }

                #[test]
                fn proficiency_close_keeps_the_next_recovered_outcome() -> Result<(), String> {
                    crate::window_tests::install();
                    crate::play::tests::feature_0195_weapon_proficiency::live_state::matched_outcome::proficiency_close_keeps_the_next_recovered_outcome().map_err(|error| error.to_string())
                }

                #[test]
                fn proficiency_recovery_instruction_r60_german() -> Result<(), String> {
                    crate::window_tests::install();
                    crate::play::tests::feature_0195_weapon_proficiency::live_state::matched_outcome::proficiency_recovery_instruction_r60_german().map_err(|error| error.to_string())
                }

                #[test]
                fn proficiency_recovered_select_preserves_newer_catalogue() -> Result<(), String> {
                    crate::window_tests::install();
                    crate::play::tests::feature_0195_weapon_proficiency::live_state::matched_outcome::proficiency_recovered_select_preserves_newer_catalogue().map_err(|error| error.to_string())
                }
            }
            mod notice_handoff {
                #[test]
                fn proficiency_distinct_notices_are_bounded_across_readmissions()
                -> Result<(), String> {
                    crate::window_tests::install();
                    crate::play::tests::feature_0195_weapon_proficiency::live_state::notice_handoff::proficiency_distinct_notices_are_bounded_across_readmissions().map_err(|error| error.to_string())
                }

                #[test]
                fn proficiency_recovered_select_notices_deduplicate_across_readmissions()
                -> Result<(), String> {
                    crate::window_tests::install();
                    crate::play::tests::feature_0195_weapon_proficiency::live_state::notice_handoff::proficiency_recovered_select_notices_deduplicate_across_readmissions().map_err(|error| error.to_string())
                }

                #[test]
                fn proficiency_revision_changed_notices_deduplicate_across_readmissions()
                -> Result<(), String> {
                    crate::window_tests::install();
                    crate::play::tests::feature_0195_weapon_proficiency::live_state::notice_handoff::proficiency_revision_changed_notices_deduplicate_across_readmissions().map_err(|error| error.to_string())
                }

                #[test]
                fn proficiency_not_found_notices_deduplicate_across_readmissions()
                -> Result<(), String> {
                    crate::window_tests::install();
                    crate::play::tests::feature_0195_weapon_proficiency::live_state::notice_handoff::proficiency_not_found_notices_deduplicate_across_readmissions().map_err(|error| error.to_string())
                }

                #[test]
                fn proficiency_exhaustion_notices_deduplicate_across_readmissions()
                -> Result<(), String> {
                    crate::window_tests::install();
                    crate::play::tests::feature_0195_weapon_proficiency::live_state::notice_handoff::proficiency_exhaustion_notices_deduplicate_across_readmissions().map_err(|error| error.to_string())
                }

                #[test]
                fn proficiency_recovery_notice_survives_automatic_room_return() -> Result<(), String>
                {
                    crate::window_tests::install();
                    crate::play::tests::feature_0195_weapon_proficiency::live_state::notice_handoff::proficiency_recovery_notice_survives_automatic_room_return().map_err(|error| error.to_string())
                }

                #[test]
                fn proficiency_projected_notices_survive_readmission() -> Result<(), String> {
                    crate::window_tests::install();
                    crate::play::tests::feature_0195_weapon_proficiency::live_state::notice_handoff::proficiency_projected_notices_survive_readmission().map_err(|error| error.to_string())
                }

                #[test]
                fn proficiency_recovered_revision_change_renders_in_german() -> Result<(), String> {
                    crate::window_tests::install();
                    crate::play::tests::feature_0195_weapon_proficiency::live_state::notice_handoff::proficiency_recovered_revision_change_renders_in_german().map_err(|error| error.to_string())
                }
            }
            mod options_forget {
                #[test]
                fn proficiency_projected_notice_retires_after_options_refused_logout()
                -> Result<(), String> {
                    crate::window_tests::install();
                    crate::play::tests::feature_0195_weapon_proficiency::live_state::options_forget::proficiency_projected_notice_retires_after_options_refused_logout().map_err(|error| error.to_string())
                }

                #[test]
                fn proficiency_projected_notice_retires_after_options_marker_failure()
                -> Result<(), String> {
                    crate::window_tests::install();
                    crate::play::tests::feature_0195_weapon_proficiency::live_state::options_forget::proficiency_projected_notice_retires_after_options_marker_failure().map_err(|error| error.to_string())
                }

                #[test]
                fn proficiency_forget_removes_recovery_logout() -> Result<(), String> {
                    crate::window_tests::install();
                    crate::play::tests::feature_0195_weapon_proficiency::live_state::options_forget::proficiency_forget_removes_recovery_logout().map_err(|error| error.to_string())
                }

                #[test]
                fn proficiency_forget_fences_mutation_frame_write() -> Result<(), String> {
                    crate::window_tests::install();
                    crate::play::tests::feature_0195_weapon_proficiency::live_state::options_forget::proficiency_forget_fences_mutation_frame_write().map_err(|error| error.to_string())
                }
            }
        }
    }
    mod feature_local_reference_preferences {
        mod presentation_options {
            #[test]
            fn three_rows_toggle_preserves_individual_row_choices() -> Result<(), String> {
                crate::window_tests::install();
                crate::play::tests::feature_local_reference_preferences::presentation_options::three_rows_toggle_preserves_individual_row_choices().map_err(|error| error.to_string())
            }
        }
    }
    mod marker_scope {
        mod presentation_gate {
            mod cyclopedia_lifecycle {
                #[test]
                fn actor_read_lifecycle_matches_model_at_handoff() {
                    crate::window_tests::install();
                    crate::play::tests::marker_scope::presentation_gate::cyclopedia_lifecycle::actor_read_lifecycle_matches_model_at_handoff();
                }

                #[test]
                fn cyclo4_hud_and_joined_vocation_replay_after_domain_99_replacement()
                -> Result<(), String> {
                    crate::window_tests::install();
                    crate::play::tests::marker_scope::presentation_gate::cyclopedia_lifecycle::cyclo4_hud_and_joined_vocation_replay_after_domain_99_replacement().map_err(|error| error.to_string())
                }

                #[test]
                fn store_inbox_claim_lifecycle_matches_model_at_handoff() -> Result<(), String> {
                    crate::window_tests::install();
                    crate::play::tests::marker_scope::presentation_gate::cyclopedia_lifecycle::store_inbox_claim_lifecycle_matches_model_at_handoff().map_err(|error| error.to_string())
                }
            }
            mod paging_sweep {
                #[test]
                fn sweep_analyser_cooldowns_honor_the_rendered_cursor() -> Result<(), String> {
                    crate::window_tests::install();
                    crate::play::tests::marker_scope::presentation_gate::paging_sweep::sweep_analyser_cooldowns_honor_the_rendered_cursor().map_err(|error| error.to_string())
                }

                #[test]
                fn sweep_cooldown_tracker_uses_the_rendered_page() -> Result<(), String> {
                    crate::window_tests::install();
                    crate::play::tests::marker_scope::presentation_gate::paging_sweep::sweep_cooldown_tracker_uses_the_rendered_page().map_err(|error| error.to_string())
                }

                #[test]
                fn sweep_bosstiary_hazard_does_not_swallow_catalogue_paging() -> Result<(), String>
                {
                    crate::window_tests::install();
                    crate::play::tests::marker_scope::presentation_gate::paging_sweep::sweep_bosstiary_hazard_does_not_swallow_catalogue_paging().map_err(|error| error.to_string())
                }

                #[test]
                fn sweep_stash_paging_ignores_unrelated_feedback() -> Result<(), String> {
                    crate::window_tests::install();
                    crate::play::tests::marker_scope::presentation_gate::paging_sweep::sweep_stash_paging_ignores_unrelated_feedback().map_err(|error| error.to_string())
                }

                #[test]
                fn sweep_store_browse_paging_ignores_unrelated_feedback() -> Result<(), String> {
                    crate::window_tests::install();
                    crate::play::tests::marker_scope::presentation_gate::paging_sweep::sweep_store_browse_paging_ignores_unrelated_feedback().map_err(|error| error.to_string())
                }

                #[test]
                fn cyclo4_store_refused_next_leaves_previous_pointing_to_page_one()
                -> Result<(), String> {
                    crate::window_tests::install();
                    crate::play::tests::marker_scope::presentation_gate::paging_sweep::cyclo4_store_refused_next_leaves_previous_pointing_to_page_one().map_err(|error| error.to_string())
                }

                #[test]
                fn sweep_house_catalogue_paging_preserves_drafts() -> Result<(), String> {
                    crate::window_tests::install();
                    crate::play::tests::marker_scope::presentation_gate::paging_sweep::sweep_house_catalogue_paging_preserves_drafts().map_err(|error| error.to_string())
                }

                #[test]
                fn sweep_house_ownership_controls_do_not_skip_unprojected_pages()
                -> Result<(), String> {
                    crate::window_tests::install();
                    crate::play::tests::marker_scope::presentation_gate::paging_sweep::sweep_house_ownership_controls_do_not_skip_unprojected_pages().map_err(|error| error.to_string())
                }

                #[test]
                fn sweep_atlas_geometry_paging_ignores_unrelated_reply_fields() -> Result<(), String>
                {
                    crate::window_tests::install();
                    crate::play::tests::marker_scope::presentation_gate::paging_sweep::sweep_atlas_geometry_paging_ignores_unrelated_reply_fields().map_err(|error| error.to_string())
                }

                #[test]
                fn sweep_cyclopedia_map_region_paging_ignores_unrelated_reply_fields()
                -> Result<(), String> {
                    crate::window_tests::install();
                    crate::play::tests::marker_scope::presentation_gate::paging_sweep::sweep_cyclopedia_map_region_paging_ignores_unrelated_reply_fields().map_err(|error| error.to_string())
                }

                #[test]
                fn sweep_outfit_gallery_next_keeps_the_displayed_offset() -> Result<(), String> {
                    crate::window_tests::install();
                    crate::play::tests::marker_scope::presentation_gate::paging_sweep::sweep_outfit_gallery_next_keeps_the_displayed_offset().map_err(|error| error.to_string())
                }

                #[test]
                fn cyclo4_outfit_replays_the_in_flight_gallery_offset_once_after_init()
                -> Result<(), String> {
                    crate::window_tests::install();
                    crate::play::tests::marker_scope::presentation_gate::paging_sweep::cyclo4_outfit_replays_the_in_flight_gallery_offset_once_after_init().map_err(|error| error.to_string())
                }

                #[test]
                fn sweep_journal_quest_pages_advance_one_visible_page() -> Result<(), String> {
                    crate::window_tests::install();
                    crate::play::tests::marker_scope::presentation_gate::paging_sweep::sweep_journal_quest_pages_advance_one_visible_page().map_err(|error| error.to_string())
                }

                #[test]
                fn pr3822_quest_next_cannot_jump_after_a_list_shrinks_and_grows()
                -> Result<(), String> {
                    crate::window_tests::install();
                    crate::play::tests::marker_scope::presentation_gate::paging_sweep::pr3822_quest_next_cannot_jump_after_a_list_shrinks_and_grows().map_err(|error| error.to_string())
                }

                mod outfit_source {
                    #[test]
                    fn cyclo5_outfit_replays_the_in_flight_gallery_selection_once_after_init()
                    -> Result<(), String> {
                        crate::window_tests::install();
                        crate::play::tests::marker_scope::presentation_gate::paging_sweep::outfit_source::cyclo5_outfit_replays_the_in_flight_gallery_selection_once_after_init().map_err(|error| error.to_string())
                    }

                    #[test]
                    fn cyclo4_outfit_source_change_supersedes_a_queued_gallery_page()
                    -> Result<(), String> {
                        crate::window_tests::install();
                        crate::play::tests::marker_scope::presentation_gate::paging_sweep::outfit_source::cyclo4_outfit_source_change_supersedes_a_queued_gallery_page().map_err(|error| error.to_string())
                    }
                }
                mod spellbook {
                    #[test]
                    fn sweep_journal_paging_preserves_newer_spellbook_filters() -> Result<(), String>
                    {
                        crate::window_tests::install();
                        crate::play::tests::marker_scope::presentation_gate::paging_sweep::spellbook::sweep_journal_paging_preserves_newer_spellbook_filters().map_err(|error| error.to_string())
                    }

                    #[test]
                    fn sweep_fallback_spell_catalogue_replacement_waits_for_projection()
                    -> Result<(), String> {
                        crate::window_tests::install();
                        crate::play::tests::marker_scope::presentation_gate::paging_sweep::spellbook::sweep_fallback_spell_catalogue_replacement_waits_for_projection().map_err(|error| error.to_string())
                    }
                }
            }
        }
    }
}
