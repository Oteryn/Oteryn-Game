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
