# Owned gameplay function coverage before changes

Base commit `1884bdb4911d30b20dd57b00f0ceea404d67f0b7`.

Ran `cargo llvm-cov --locked -p oteryn-gameplay-<crate> --lcov` once per package
with the retained PostgreSQL route exported. Matched demangled LCOV symbols
to named, hand-written Rust function bodies by source file, declaration line
and function name. A hit on any generic instantiation covers its source
function. Excluded generated functions, closures, bodyless trait declarations
and test code.

| Crate | Covered / total | Coverage |
| --- | ---: | ---: |
| housing | 38/42 | 90.48% |
| economy | 56/69 | 81.16% |
| social-rules | 52/63 | 82.54% |

## housing

- `crates/gameplay/housing/src/house_interior.rs:180 shape`
- `crates/gameplay/housing/src/house_interior.rs:187 source_kind`
- `crates/gameplay/housing/src/house_scope_handoff.rs:39 world_id`
- `crates/gameplay/housing/src/house_scope_handoff.rs:44 house_key`

## economy

- `crates/gameplay/economy/src/bank.rs:36 code`
- `crates/gameplay/economy/src/bank.rs:50 from_code`
- `crates/gameplay/economy/src/bank.rs:102 transfer_party_refusal`
- `crates/gameplay/economy/src/coin_exchange.rs:32 keyword`
- `crates/gameplay/economy/src/coin_exchange.rs:40 insufficient_coins`
- `crates/gameplay/economy/src/market.rs:6 has_nonproduction_marker`
- `crates/gameplay/economy/src/market.rs:17 valid_key_bytes`
- `crates/gameplay/economy/src/npc_trade.rs:22 annual_single_purchase`
- `crates/gameplay/economy/src/npc_trade.rs:31 packed_backpacks`
- `crates/gameplay/economy/src/npc_trade.rs:182 trade_total_for`
- `crates/gameplay/economy/src/npc_trade.rs:201 item_units_for`
- `crates/gameplay/economy/src/store/purchase.rs:30 as_bytes`
- `crates/gameplay/economy/src/store/purchase.rs:48 from_quote`

## social-rules

- `crates/gameplay/social-rules/src/egress.rs:16 drop_rank`
- `crates/gameplay/social-rules/src/guild.rs:125 code`
- `crates/gameplay/social-rules/src/guild.rs:133 due`
- `crates/gameplay/social-rules/src/premium_snapshot.rs:27 lower_hex`
- `crates/gameplay/social-rules/src/premium_snapshot.rs:35 uuid_v7`
- `crates/gameplay/social-rules/src/premium_snapshot.rs:46 canonical_uuid`
- `crates/gameplay/social-rules/src/relay.rs:42 fmt`
- `crates/gameplay/social-rules/src/shared_experience.rs:24 record_shared_experience_activity`
- `crates/gameplay/social-rules/src/shared_experience.rs:48 committed_shared_experience_activity`
- `crates/gameplay/social-rules/src/spam.rs:66 allows_room`
- `crates/gameplay/social-rules/src/spam.rs:71 allows_private`
