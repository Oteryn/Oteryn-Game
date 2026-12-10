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
