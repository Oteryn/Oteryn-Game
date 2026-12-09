# Owned gameplay function coverage after changes

Coverage was remeasured with the same demangled LCOV and source declaration
matching described in [the baseline](covp2-before.md). Raw coverage includes
dead functions. Reachable coverage removes the documented dead function from
the denominator. Every reachable named source function in the owned crates
was covered.

| Crate | Before | After | Reachable after | Tests added |
| --- | ---: | ---: | ---: | ---: |
| housing | 38/42 (90.48%) | 42/42 (100.00%) | 42/42 (100.00%) | 2 |
| economy | 56/69 (81.16%) | 68/69 (98.55%) | 68/68 (100.00%) | 9 |
| social-rules | 52/63 (82.54%) | 63/63 (100.00%) | 63/63 (100.00%) | 6 |

## Dead code

- `crates/gameplay/economy/src/coin_exchange.rs:32 CoinExchange::keyword`.
  Workspace searches for `keyword` and `CoinExchange` found no caller of this
  method. The NPC dispatch exchange handler matches its own keyword literals
  in `crates/gameplay/dispatch/src/gameplay_transport/npc_command/coin_exchange.rs:156`.

## Unreachable functions

None. This report measures function entry coverage.

## Bugs found

None in the exercised scenarios.

## Test scope

Tests use the highest applicable public entry point available in the owned
crates. For example, the packed purchase planner reaches `packed_backpacks`,
bank receipt decoding reaches `BankResult::code`, and Premium UUID validation
reaches `lower_hex`. Where a higher caller lives in durability, dispatch, or
social, the tests verify the owned API's typed result or persisted encoding
contract directly. The PostgreSQL route was exported for all runs. These
owned-crate tests verify pure rules and require no database harness.

## Verification

- All three owned package coverage suites passed, with 169 tests total.
- `cargo fmt --all --check` passed.
- `cargo clippy --locked -p oteryn-gameplay-<crate> --all-targets -- -D warnings`
  passed separately for all three packages.

## Red proofs

Each mutation was compiled and run against the named test in isolation using
`cargo test --locked -p oteryn-gameplay-<crate> --test <target> <test> -- --exact`.
Each produced a test failure. The original body was restored immediately,
and each test target passed on the restored source. There were 27 independent
mutations across 17 tests.

| Test | Temporary changes that made the test fail |
| --- | --- |
| `house_item_intents_emit_the_persisted_shape_and_source_codes` | `crates/gameplay/housing/src/house_interior.rs:180` (returned shape 0)<br>`crates/gameplay/housing/src/house_interior.rs:187` (returned source code 0) |
| `house_identity_retains_the_world_and_exact_content_key` | `crates/gameplay/housing/src/house_scope_handoff.rs:39` (wrong world)<br>`crates/gameplay/housing/src/house_scope_handoff.rs:44` (returned an empty key) |
| `bank_receipt_codes_decode_to_their_registered_results` | `crates/gameplay/economy/src/bank.rs:36` (returned receipt code 0 for every result)<br>`crates/gameplay/economy/src/bank.rs:50` (refused every receipt code) |
| `junior_sender_refusal_takes_precedence_over_junior_recipient` | `crates/gameplay/economy/src/bank.rs:102` (allowed junior parties) |
| `exchange_refusal_names_the_denomination_the_player_owes` | `crates/gameplay/economy/src/coin_exchange.rs:40` (omitted the denomination) |
| `market_key_checks_allow_catalogue_keys_and_reject_test_names_and_bad_bytes` | `crates/gameplay/economy/src/market.rs:6` (admitted test markers)<br>`crates/gameplay/economy/src/market.rs:17` (admitted malformed key bytes) |
| `valentinas_annual_limit_applies_only_to_the_two_seasonal_offers` | `crates/gameplay/economy/src/npc_trade.rs:22` (removed the seasonal limit) |
| `bulk_shop_totals_keep_operation_caps_and_refuse_overflow` | `crates/gameplay/economy/src/npc_trade.rs:182` (refused all bulk totals) |
| `bulk_shop_units_can_span_stacks_only_for_stackable_items` | `crates/gameplay/economy/src/npc_trade.rs:201` (refused all multi-stack quantities) |
| `packed_purchase_needs_a_second_bag_when_one_more_stack_is_added` | `crates/gameplay/economy/src/npc_trade.rs:31` (counted every packed order as one bag) |
| `purchase_quote_is_bound_to_the_exact_request_actor_and_terms` | `crates/gameplay/economy/src/store/purchase.rs:30` (returned zero request bytes)<br>`crates/gameplay/economy/src/store/purchase.rs:48` (discarded the quoted price) |
| `chat_queue_drops_room_lines_before_local_and_private_lines` | `crates/gameplay/social-rules/src/egress.rs:16` (made all queue priorities identical) |
| `guild_deadline_jobs_keep_distinct_reason_codes_and_strict_expiry` | `crates/gameplay/social-rules/src/guild.rs:125` (assigned formation code to both jobs)<br>`crates/gameplay/social-rules/src/guild.rs:133` (prevented overdue jobs from running) |
| `premium_account_ids_are_canonical_lowercase_rfc_uuid_v7_text` | `crates/gameplay/social-rules/src/premium_snapshot.rs:27` (admitted uppercase and nonhex characters)<br>`crates/gameplay/social-rules/src/premium_snapshot.rs:35` (refused valid UUIDv7 text)<br>`crates/gameplay/social-rules/src/premium_snapshot.rs:46` (returned empty UUID text) |
| `invalid_relay_world_reports_a_channel_naming_refusal` | `crates/gameplay/social-rules/src/relay.rs:42` (replaced the channel-specific diagnostic) |
| `shared_experience_keeps_the_latest_event_for_the_current_character_lease` | `crates/gameplay/social-rules/src/shared_experience.rs:24` (let an older event overwrite the latest)<br>`crates/gameplay/social-rules/src/shared_experience.rs:48` (removed the identity and observation checks) |
| `room_chat_and_private_messages_use_distinct_level_and_premium_rules` | `crates/gameplay/social-rules/src/spam.rs:66` (blocked all room speakers)<br>`crates/gameplay/social-rules/src/spam.rs:71` (admitted private messages below level three) |
