# Client test coverage

Work in progress. Source-file coverage and demangled symbols are pending.

- Base SHA `bde1d5c5f6d22531482dc2eaa6ad156f3fe912a4` (`staging`)
- Test PostgreSQL **on**
- Wall time **13m 55s**
- Line coverage **85.19%** (94,140/110,507)
- Function coverage **83.85%** (10,328/12,317)

The Linux run used the default package features. Scope consists of LCOV source records for the ten workspace members below. The report excludes `tests/`, `tests.rs`, `*_tests.rs`, `test_support` (including `test-support`), `lifted_tests`, `postgres_tests`, and `authority_cases`. Line and function percentages sum LLVM's per-file LCOV totals (`LH/LF` and `FNH/FNF`).

Cargo finished the remaining test targets after failures. One child process wrote a profile without owner read permission, which caused the initial LLVM merge to crash. The recovered LCOV export used `cargo llvm-cov report --failure-mode all` and included 148 of 149 raw profiles. LLVM rejected one truncated 512-byte child-process profile.

## Coverage by package

| Workspace path | Package | Line coverage | Function coverage | Covered / total functions |
| --- | --- | ---: | ---: | ---: |
| `apps/client` | `oteryn-client` | 84.72% | 81.65% | 6,237 / 7,639 |
| `crates/client-runtime` | `oteryn-client-runtime` | 77.20% | 78.09% | 278 / 356 |
| `crates/client-ui` | `oteryn-client-ui` | 85.99% | 88.30% | 3,229 / 3,657 |
| `crates/client-ui-bevy` | `oteryn-client-ui-bevy` | 93.68% | 100.00% | 24 / 24 |
| `crates/client-domain` | `oteryn-client-domain` | 90.70% | 83.33% | 5 / 6 |
| `crates/client-simulation` | `oteryn-client-simulation` | 98.51% | 98.31% | 58 / 59 |
| `crates/client-assets` | `oteryn-client-assets` | 88.02% | 81.19% | 177 / 218 |
| `crates/input-actions` | `oteryn-input-actions` | 88.48% | 86.81% | 125 / 144 |
| `crates/input-platform` | `oteryn-input-platform` | 94.09% | 88.37% | 38 / 43 |
| `crates/renderer` | `oteryn-renderer` | 91.25% | 91.81% | 157 / 171 |

## Failed tests

**41 failed**, 3,158 passed, and 0 ignored.

- `browser::empty_directory_stays_offline_without_oauth` · `thread 'browser::empty_directory_stays_offline_without_oauth' (23398) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `browser::eligible_character_issues_ticket_for_confirmed_pair` · `thread 'browser::eligible_character_issues_ticket_for_confirmed_pair' (23397) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `browser::directory_owner_labels_never_supply_the_playable_roster` · `thread 'browser::directory_owner_labels_never_supply_the_playable_roster' (23396) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `browser::character_refresh_revalidates_pair_before_ticket` · `thread 'browser::character_refresh_revalidates_pair_before_ticket' (23395) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `browser::empty_owner_roster_can_create_without_ticket` · `thread 'browser::empty_owner_roster_can_create_without_ticket' (23399) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `browser::failed_callback_never_reaches_ticket` · `thread 'browser::failed_callback_never_reaches_ticket' (23400) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `browser::failed_exchange_never_reads_roster_or_tickets` · `thread 'browser::failed_exchange_never_reads_roster_or_tickets' (23401) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `browser::fresh_entry_starts_with_anonymous_directory` · `thread 'browser::fresh_entry_starts_with_anonymous_directory' (23402) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `browser::invalid_character_action_cannot_issue_ticket` · `thread 'browser::invalid_character_action_cannot_issue_ticket' (23403) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `browser::invalid_pair_cannot_start_auth` · `thread 'browser::invalid_pair_cannot_start_auth' (23404) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `browser::oauth_success_reads_separate_owner_roster` · `thread 'browser::oauth_success_reads_separate_owner_roster' (23405) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `browser::owner_roster_failure_never_issues_ticket` · `thread 'browser::owner_roster_failure_never_issues_ticket' (23406) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `browser::post_auth_channel_removed_blocks_ticket` · `thread 'browser::post_auth_channel_removed_blocks_ticket' (23408) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `browser::owner_roster_is_followed_by_bearer_directory` · `thread 'browser::owner_roster_is_followed_by_bearer_directory' (23407) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `browser::post_auth_roster_mismatch_blocks_ticket` · `thread 'browser::post_auth_roster_mismatch_blocks_ticket' (23411) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `browser::post_auth_pair_filters_playable_roster` · `thread 'browser::post_auth_pair_filters_playable_roster' (23410) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `browser::public_200_presents_worlds_and_channels` · `thread 'browser::public_200_presents_worlds_and_channels' (23412) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `browser::post_auth_directory_failure_blocks_both_ticket_routes` · `thread 'browser::post_auth_directory_failure_blocks_both_ticket_routes' (23409) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `browser::public_decode_failure_blocks_all_auth` · `thread 'browser::public_decode_failure_blocks_all_auth' (23415) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `browser::public_empty_blocks_device_and_browser` · `thread 'browser::public_empty_blocks_device_and_browser' (23416) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `browser::reentry_retry_fetches_directory_again` · `thread 'browser::reentry_retry_fetches_directory_again' (23421) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `browser::return_from_services_rechecks_before_game_oauth` · `thread 'browser::return_from_services_rechecks_before_game_oauth' (23422) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `browser::terminal_ticket_refusal_does_not_fallback` · `thread 'browser::terminal_ticket_refusal_does_not_fallback' (23423) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `browser::three_channels_select_then_emits_oauth_start` · `thread 'browser::three_channels_select_then_emits_oauth_start' (23424) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `browser::ticket_handoff_preserves_selected_channel` · `thread 'browser::ticket_handoff_preserves_selected_channel' (23428) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `browser::unavailable_directory_stays_offline_without_oauth` · `thread 'browser::unavailable_directory_stays_offline_without_oauth' (23432) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `browser::valid_callback_exchanges_code_after_selection` · `thread 'browser::valid_callback_exchanges_code_after_selection' (23433) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `browser::validated_pair_precedes_browser_handoff` · `thread 'browser::validated_pair_precedes_browser_handoff' (23434) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `device::cancel_and_late_replies_cannot_advance_entry` · `thread 'device::cancel_and_late_replies_cannot_advance_entry' (23435) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `device::device_roster_failure_rechecks_before_oauth` · `thread 'device::device_roster_failure_rechecks_before_oauth' (23436) panicked at apps/client/tests/client_directory_oauth/main.rs:672:5:`
- `device::device_terminal_refusal_does_not_open_browser` · `thread 'device::device_terminal_refusal_does_not_open_browser' (23437) panicked at apps/client/tests/client_directory_oauth/main.rs:672:5:`
- `device::device_ticket_failure_rechecks_before_oauth` · `thread 'device::device_ticket_failure_rechecks_before_oauth' (23442) panicked at apps/client/tests/client_directory_oauth/main.rs:672:5:`
- `device::enrollment_recovery_rechecks_before_second_oauth` · `thread 'device::enrollment_recovery_rechecks_before_second_oauth' (23443) panicked at apps/client/tests/client_directory_oauth/main.rs:672:5:`
- `device::gateway_device_rejection_rechecks_before_replacement_ticket` · `thread 'device::gateway_device_rejection_rechecks_before_replacement_ticket' (23447) panicked at apps/client/tests/client_directory_oauth/main.rs:672:5:`
- `device::gateway_grant_must_match_confirmed_pair` · `thread 'device::gateway_grant_must_match_confirmed_pair' (23450) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `device::return_from_manage_account_waits_for_character_choice` · `thread 'device::return_from_manage_account_waits_for_character_choice' (23461) panicked at apps/client/tests/client_directory_oauth/main.rs:672:5:`
- `device::remembered_success_revalidates_without_browser` · `thread 'device::remembered_success_revalidates_without_browser' (23459) panicked at apps/client/tests/client_directory_oauth/main.rs:672:5:`
- `device::validated_pair_precedes_device_roster` · `thread 'device::validated_pair_precedes_device_roster' (23465) panicked at apps/client/tests/client_directory_oauth/main.rs:672:5:`
- `device::neither_ticket_route_can_bypass_any_entry_gate` · `thread 'device::neither_ticket_route_can_bypass_any_entry_gate' (23452) panicked at apps/client/tests/client_directory_oauth/main.rs:60:5:`
- `crash_delivery_reports_durable_success_and_retention` · `Error: "no command"`
- `survey_delivery_reports_durable_success_and_retention` · `Error: "no command"`
