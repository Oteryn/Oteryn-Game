# Addendum client end-to-end cases

Base `6b1ab3d8ea7fcce052221075f289ea1d6731a564`. Mechanic names follow the
completeness inventory and the November 25 mechanics status. The
`f_add*` tests on the pinned base are listed where present.

Dispatch compilation and PostgreSQL execution are reserved for CI under the
owner's Cloud rule. “Covered” below describes the assertions in source.
Every dispatch case is unverified, needs CI, both with PostgreSQL and with
`OTERYN_TEST_POSTGRES_ADMIN_URL` unset.

| Mechanic | Status | Test and assertions |
| --- | --- | --- |
| ADD-0012 Equipment and dropping | Covered | `client_e2e_add0012_equip_unequip_drop_and_wrong_slot` checks the leather helmet in the carried inventory and head slot, its PostgreSQL custody at each transition, and wrong-slot feedback. Staging reference `f_add0012_wire_replay.rs`. |
| ADD-0066 Detailed refusal reasons | Covered | `client_e2e_add0066_out_of_reach_feedback_and_legal_retry` checks the typed refusal, the exact player-facing message, unchanged carried stack on refusal, and the durable stack after the legal retry. Staging reference `refusal_detail.rs`. |
| ADD-0146 Container sorting | Covered | `client_e2e_add0146_sort_changes_visible_order_and_refuses_closed_view` checks the applied container view order, durable placement order and receipt, and closed-view refusal. Staging references `f_add0146_recorded_client.rs` and `container_sort.rs`. |
| ADD-0026 Regional weather | Covered | `client_e2e_add0026_regional_weather_and_unavailable_clock` checks the served weather at a fixed regional slot and the unavailable observation when the clock is missing. The durable admission scope and lease remain authoritative across both observations. Staging references `f_add0026_weather_dispatch.rs` and `f_add0026_weather_play.rs`. |
| ADD-0083 Current world and channel | Covered | `client_e2e_add0083_shows_durable_channel_and_refuses_missing_channel_snapshot` compares the native HUD label with the durable scope and rejects an incomplete channel join. Staging references `f_add0083_served_channel.rs` and `f_add0083_channel_hud.rs`. |
| ADD-0286 Visible creature and player names | Covered | `client_e2e_add0286_visible_player_and_rat_names_are_capability_gated` compares the client-visible player name with the durable character row and checks the source-spawned Rat. The legacy selection receives the same entities with names withheld. Staging reference `entity_names.rs`. |
| ADD-0023 Combat presentation | Covered | `client_e2e_add0023_committed_cast_plays_sound_and_refused_cast_has_no_cue` checks the native cast sound and mana change alongside the committed PvP harm row. A cooldown refusal leaves the row and presentation unchanged. Staging references `f_add0023_cast_presentation.rs`, `f_add0023_presentation_interest.rs` and `f_add0023_presentation_wire.rs`. |
| ADD-0031 Tutorial hints | Covered | `client_e2e_add0031_hole_refusal_and_forcefield_hint_follow_durable_progress` drives the blocked hole step, checks the status text, then stages a Forcefield arrival through the existing fixture and verifies the visible vocation hint and durable progress transition. Staging references `tutorial_session_tests.rs` and `tutorial_vocation.rs`. |
| ADD-0240 Party chat | Covered | `client_e2e_add0240_party_line_is_visible_and_departed_member_is_refused` checks a Party line in the session chat log after the PostgreSQL relay and compares membership before and after Leave. The departed sender receives a refusal and the relay emits no second line. Staging reference `party_chat.rs`. |
| ADD-0287 Known and available spells | Covered | `client_e2e_add0287_catalog_updates_from_durable_grant_and_shows_level_refusal` checks the visible level gate and refused cast, then observes the committed grant in the live catalogue replacement and the spell panel. Staging references `f_add0287_catalog_replay.rs` and `spell_catalog.rs`. |

In CI, select the cases under `gameplay_transport::monk_save::postgres_tests::client_e2e`
by their exact module and test names. Run them with the PostgreSQL route and
with the route unset. The refactored cast fixture also serves the three
existing tests under `gameplay_transport::monk_save::postgres_tests::f_add0023_cast_presentation`.
Run those cases and `gameplay_transport::bundle_gates_tests` on the applicable shards.
No production changes are in this branch. No dispatch red-to-green run is claimed.
