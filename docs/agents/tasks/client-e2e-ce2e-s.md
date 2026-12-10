# Client E2E coverage for ce2e-s

Base commit `6b1ab3d8ea7fcce052221075f289ea1d6731a564`. Mechanic definitions originate in the [Crystal re-audit](../../architecture/reviews/OTERYN_GAME_CRYSTAL_REAUDIT_2026-10-28.md). The pinned source and fixtures govern routes that moved after the audit, including Team Finder, typing and native bed sleep.

Covered means an E2E case is present. Every dispatch case below is **unverified, needs CI**. The fixture connects the public Session and client runtime or panel adapter to the composed dispatch connection over a duplex stream. It starts with an existing committed admission, so these cases exercise admitted gameplay.

Party buffs live in the runtime. Their cases check the durable party membership that authorizes the cast. Speech and typing are transient. Their cases check the underlying session binding. The suite adds test code and a dispatch dev dependency.

| Mechanic | Status | Scope | Evidence |
| --- | --- | --- | --- |
| s01 | Covered | Party leadership view, leave, and nonmember kick refusal. | [s01.rs:10](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/s01.rs#L10) |
| s02 | Covered | Skull projection from the persisted red skull, plus invalid query refusal. | [s02.rs:13](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/s02.rs#L13) |
| s03 | Covered | Own guild summary and refusal to read a different guild roster. | [s03.rs:10](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/s03.rs#L10) |
| s04a | Covered | VIP group removal, updated list, and stale group refusal. | [s04a.rs:9](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/s04a.rs#L9) |
| s04b | Covered | Private channel creation, client list, and duplicate creation refusal. | [s04b.rs:11](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/s04b.rs#L11) |
| s04c | Covered | Help room admission, persisted mute enforcement, and Gamemaster refusal. | [s04c.rs:9](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/s04c.rs#L9) |
| s05 | Covered | Guest ACL publication and stale revision conflict. | [s05.rs:13](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/s05.rs#L13) |
| s06 | Covered | The visible outfit after applying colours and rejecting a stale edit. | [s06.rs:12](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/s06.rs#L12) |
| s07 | Covered | Bed skill dialog, invalid choice refusal, and reservation of the canonical bed pair. | [s07.rs:15](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/s07.rs#L15) |
| s08 | Covered | Expert fight mode projection and the durable black-skull restriction. | [s08.rs:14](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/s08.rs#L14) |
| s09 | Covered | NOLOGOUT warning, then terminal logout and a saved position. | [s09.rs:12](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/s09.rs#L12) |
| s10 | Covered | Captain Bluebear fare quote, insufficient funds, and a committed fare. | [s10.rs:14](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/s10.rs#L14) |
| s11 | Covered | Persisted ranking visible in Highscores and invalid query feedback. | [s11.rs:11](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/s11.rs#L11) |
| s12 | Covered | Queued report number and invalid report feedback. | [s12.rs:13](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/s12.rs#L13) |
| s13a | Covered | Protect Party refusal out of range and success after a member returns. | [s13a.rs:13](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/s13a.rs#L13) |
| s13c | Covered | Protect Party timers on in-range members and the recast refusal. | [s13c.rs:13](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/s13c.rs#L13) |
| s14a | Covered | Confirmed advertisement and a rejected edit. | [s14a.rs:10](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/s14a.rs#L10) |
| s14b | Covered | Browse, pending request, duplicate refusal, and cancellation. | [s14b.rs:14](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/s14b.rs#L14) |
| s14c | Covered | Applicant state, refusal for an unknown handle, and a persisted denial. | [s14c.rs:11](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/s14c.rs#L11) |
| s15a | Skipped | Fresh-login monster targeting suppression is a server-side timer. It has no player command, reply, or indicator for the protection window. | [Runtime timer](../../../crates/gameplay/entities/src/carrier/runtime_actor_reentry.rs#L13) and [monster targeting test](../../../crates/gameplay/dispatch/src/gameplay_transport/channel_owner_auto_attack_tests.rs#L665) |
| s16a | Covered | Oressa refuses confirmation without a choice and commits the selected vocation. | [s16a.rs:13](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/s16a.rs#L13) |
| s18 | Covered | Say appears in the client chat log and a gated yell stays out. | [s18.rs:10](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/s18.rs#L10) |
| s19 | Covered | Typing toggles reach the client and malformed input produces no indicator. | [s19.rs:14](../../../crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/s19.rs#L14) |

## CI test inventory

Run dispatch Clippy, the following exact tests with PostgreSQL and with `OTERYN_TEST_POSTGRES_ADMIN_URL` unset, and `bundle_gates_tests`. The owner moved those steps to CI and stopped local dispatch compilation.

| Mechanic | Shard | Exact libtest name |
| --- | --- | --- |
| s01 | 1/4 | `gameplay_transport::monk_save::postgres_tests::client_e2e::s01::party_view_clears_after_leaving_and_nonmember_kick_is_refused_postgres` |
| s02 | 1/4 | `gameplay_transport::monk_save::postgres_tests::client_e2e::s02::party_skull_projection_uses_durable_facts_and_rejects_bad_query_postgres` |
| s03 | 1/4 | `gameplay_transport::monk_save::postgres_tests::client_e2e::s03::member_sees_own_guild_but_cannot_browse_another_roster_postgres` |
| s04a | 1/4 | `gameplay_transport::monk_save::postgres_tests::client_e2e::s04a::removing_a_vip_group_updates_the_list_and_refuses_repeat_postgres` |
| s04b | 1/4 | `gameplay_transport::monk_save::postgres_tests::client_e2e::s04b::private_channel_list_updates_and_duplicate_create_is_refused_postgres` |
| s04c | 1/4 | `gameplay_transport::monk_save::postgres_tests::client_e2e::s04c::help_room_opens_and_gamemaster_room_is_refused_postgres` |
| s05 | 1/4 | `gameplay_transport::monk_save::postgres_tests::client_e2e::s05::saved_house_guests_are_readable_and_stale_edits_conflict_postgres` |
| s06 | 1/4 | `gameplay_transport::monk_save::postgres_tests::client_e2e::s06::outfit_change_projects_visible_colours_and_refuses_stale_edit_postgres` |
| s07 | 1/4 | `gameplay_transport::monk_save::postgres_tests::client_e2e::s07::bed_modal_rejects_invalid_skill_and_commits_sleep_postgres` |
| s08 | 1/4 | `gameplay_transport::monk_save::postgres_tests::client_e2e::s08::expert_mode_remains_peaceful_after_black_skull_refusal_postgres` |
| s09 | 1/4 | `gameplay_transport::monk_save::postgres_tests::client_e2e::s09::logout_displays_zone_refusal_then_saves_and_ends_session_postgres` |
| s10 | 1/4 | `gameplay_transport::monk_save::postgres_tests::client_e2e::s10::travel_dialogue_reports_fare_refusal_and_committed_arrival_postgres` |
| s11 | 1/4 | `gameplay_transport::monk_save::postgres_tests::client_e2e::s11::highscores_panel_shows_durable_rank_and_query_refusal_postgres` |
| s12 | 1/4 | `gameplay_transport::monk_save::postgres_tests::client_e2e::s12::report_panel_confirms_queue_number_and_displays_refusal_postgres` |
| s13a | 1/4 | `gameplay_transport::monk_save::postgres_tests::client_e2e::s13a::protect_party_range_gate_refuses_then_allows_the_cast_postgres` |
| s13c | 1/4 | `gameplay_transport::monk_save::postgres_tests::client_e2e::s13c::protect_party_duration_reaches_only_nearby_members_and_recast_is_refused_postgres` |
| s14a | 1/4 | `gameplay_transport::monk_save::postgres_tests::client_e2e::s14a::confirmed_team_advertisement_survives_refused_edit_postgres` |
| s14b | 4/4 | `gameplay_transport::monk_save::postgres_tests::team_finder_members::s14b::team_browse_requests_and_cancels_with_duplicate_refusal_postgres` |
| s14c | 4/4 | `gameplay_transport::monk_save::postgres_tests::team_finder_members::s14c::team_leader_denial_updates_applicant_and_refuses_unknown_handle_postgres` |
| s16a | 1/4 | `gameplay_transport::monk_save::postgres_tests::first_vocation_vitals::s16a::oressa_requires_a_choice_before_committing_the_first_vocation_postgres` |
| s18 | 1/4 | `gameplay_transport::monk_save::postgres_tests::client_e2e::s18::local_say_reaches_chat_log_and_low_level_yell_is_refused_postgres` |
| s19 | 1/4 | `gameplay_transport::monk_save::postgres_tests::client_e2e::s19::typing_indicator_roundtrips_and_invalid_intent_is_refused_postgres` |

No production fixes or red-to-green bug reproductions were recorded.
