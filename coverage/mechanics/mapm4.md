| id | happy | refusals | hard | parity | client | gap size |
|---|---|---|---|---|---|---|
| I19 | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| P18 | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | L |
| P21 | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | L |
| W09 | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| W19a | FULL | PARTIAL | PARTIAL | PARTIAL | NONE | M |

### I19 Zaklinanie klejnotów i broni

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete scenario → expected outcome) |
|---|---|---|---|
| happy path end to end (client intent → server route → durable state/PG → reply) | FULL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/gem_enchanting.rs:247 and :350 send framed USE via `serve_admitted` at :473 through crates/gameplay/dispatch/src/gameplay_transport/item_craft.rs:86 and assert crafted quantity, charges, mana and soul in PG. | Azure/green/red recipe boundary variants → exact output and resource deltas. |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/gem_enchanting.rs:280, :309 and :328 assert wrong target and resource/eligibility refusals through crates/gameplay/dispatch/src/gameplay_transport/item_craft.rs:86 with unchanged vitals. | Stale target, out-of-range target and full output inventory → typed refusal and no ingredients or vitals spent. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/gem_enchanting.rs:264 and :362 replay committed crafting through crates/gameplay/dispatch/src/gameplay_transport/item_craft.rs:86 and verify a single output/debit. | Drop commit ack then resume → original outcome and one craft; resume with superseded generation → no craft. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/gem_enchanting.rs:261 and :354 pin recipe counts, timed charges and paid spell values through crates/gameplay/dispatch/src/gameplay_transport/item_craft.rs:86. | Source-derived recipe matrix → exact item IDs, charges, mana, soul and consumption order. |
| client side (feature test, wire-recorded fixture) | PARTIAL | apps/client/src/features/0015-item-use/tests/play.rs:250 exercises inventory target mode through the USE feature. | Recorded gem USE_WITH and inventory delta → item transformed and result visible; refused craft → original items remain. |

Gap size: M — Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### P18 Kuźnia egzaltacji

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete scenario → expected outcome) |
|---|---|---|---|
| happy path end to end (client intent → server route → durable state/PG → reply) | FULL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/item_forge.rs:262 and :321 drive crates/gameplay/dispatch/src/gameplay_transport/connection/routing/item_forge.rs:8 and verify forge replies and PG balances. | Fresh client fusion and transfer → render outcome and history from the same durable operation. |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/item_forge.rs:95–165 checks InsufficientDust, Busy, NotAtForge, InvalidItemHandle and ItemsNotMatching through crates/gameplay/dispatch/src/gameplay_transport/connection/routing/item_forge.rs:8. | Malformed request → InvalidRequest; table-drive remaining material, tier, capacity, fee, cooldown and eligibility refusals → exact code and unchanged assets. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/item_forge.rs:269–327 verifies lost ack, pending reconciliation, duplicate and occurrence replay through crates/gameplay/dispatch/src/gameplay_transport/connection/routing/item_forge.rs:8. | Resume over connection after fusion fee commit → same result and one debit; superseded generation → no reservation or item mutation. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/item_forge.rs:245 and :325 verify dust conversion quantities through crates/gameplay/dispatch/src/gameplay_transport/connection/routing/item_forge.rs:8. | Source vectors for fusion and transfer tiers, boosted/protected rolls and fee order → exact outcome and resource deltas. |
| client side (feature test, wire-recorded fixture) | PARTIAL | apps/client/src/features/0152-item-forge/tests/play.rs:14 and :45 drive native result/history projection and pending controls. | Recorded fusion success/failure, transfer and cooldown refusal → correct native balances, history and controls. |

Gap size: L — Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### P21 Imbuementy, etcher i zwoje

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete scenario → expected outcome) |
|---|---|---|---|
| happy path end to end (client intent → server route → durable state/PG → reply) | FULL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/imbuement.rs:14 invokes crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/imbuement_fixtures.rs:674–780, which asserts slot, materials, gold and audit rows through crates/gameplay/dispatch/src/gameplay_transport/connection/routing/imbuement.rs:9. | Cover a full scroll craft followed by application in one client/PG journey → matching scroll, slot and cost. |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/imbuement_fixtures.rs:640–674 and :796–819 assert fail-closed replies and unchanged durable snapshot through crates/gameplay/dispatch/src/gameplay_transport/connection/routing/imbuement.rs:9. | Table-drive malformed request, invalid slot, expired handle, wrong station, missing materials/gold and activation restrictions → exact result and zero burns. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/imbuement_fixtures.rs:550–618 and :878–913 assert real resume, recovered reply and one debit/consumption via crates/gameplay/dispatch/src/gameplay_transport/connection/routing/imbuement.rs:9 and crates/gameplay/dispatch/src/gameplay_transport/connection/routing/use_item.rs:15. | Race stale generation with clear, inscribe and scroll application → only current owner can change slot or charge. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/imbuement_fixtures.rs:674–687 asserts Strike duration, materials and fee through crates/gameplay/dispatch/src/gameplay_transport/connection/routing/imbuement.rs:9. | Source vectors for all scroll tiers and apply/clear order → exact cost, duration and combat effect. |
| client side (feature test, wire-recorded fixture) | PARTIAL | apps/client/src/features/0068-imbue/tests/play.rs:182 and :245 assert panel commands, refusal and all 48 scroll offers through the session queue. | Recorded shrine, etcher and scroll replies → correct slot and pending-state transitions. |

Gap size: L — Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### W09 Mikstury Drome i kostka

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete scenario → expected outcome) |
|---|---|---|---|
| happy path end to end (client intent → server route → durable state/PG → reply) | FULL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/drome_cube.rs:289–329 verifies wire result, PG proof, consumed cube and one output; crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/drome_cube/concoction_action_bar_cooldown.rs:60 verifies active effect through crates/gameplay/dispatch/src/gameplay_transport/connection/routing/use_item.rs:144 and crates/gameplay/dispatch/src/gameplay_transport/drome_cube_use.rs:133. | Live client cube-to-potion sequence → result, inventory and active duration agree. |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/drome_cube.rs:267–278 and :365 cover rejected stale owner and Full via crates/gameplay/dispatch/src/gameplay_transport/drome_cube_use.rs:133. | Cooldown, stale source and unknown source → Exhausted, StaleState and NothingToUse respectively with unchanged inventory. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/drome_cube.rs:289–398 checks ack loss, replay, reload and one reward through crates/gameplay/dispatch/src/gameplay_transport/drome_cube_use.rs:133; crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/drome_cube/concoction_action_bar_cooldown.rs:133–150 checks duration on fresh entry. | Disconnect after potion effect commits before reply → resume returns committed and applies effect/cooldown once. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/drome_cube.rs:309–329 checks chosen item and receipt index through crates/gameplay/dispatch/src/gameplay_transport/drome_cube_use.rs:133. | Source reward distribution boundary draws and potion cooldown order → correct item/effect each time. |
| client side (feature test, wire-recorded fixture) | PARTIAL | apps/client/src/features/local-status-flows/tests/play.rs:122–150 via :278 verifies request, snapshot, refusal/replay and logout for the potion panel. | Recorded cube result followed by potion duration push → inventory and countdown update together. |

Gap size: M — Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### W19a Losowe torby i prezenty

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete scenario → expected outcome) |
|---|---|---|---|
| happy path end to end (client intent → server route → durable state/PG → reply) | FULL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/reward_bag.rs:299–325 asserts framed USE disposition, retirement, backpack output and receipt via crates/gameplay/dispatch/src/gameplay_transport/reward_bag_use.rs:98. | Player-opened nested gift → correct recipient container receives all outputs. |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/reward_bag.rs:292–297 and :351–355 assert stale owner and capacity failure via crates/gameplay/dispatch/src/gameplay_transport/reward_bag_use.rs:98. | Unresolvable target and carried non-reward item → NothingToUse; malformed/changed intent → reject without craft. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/reward_bag.rs:362–381 verifies restart recovery of success and refusal without extra mint via crates/gameplay/dispatch/src/gameplay_transport/reward_bag_use.rs:98. | Drop terminal reply then reconnect → original output set and one craft; concurrent duplicate → one bag consumption. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/reward_bag.rs:314–326 asserts selected reward set through crates/gameplay/dispatch/src/gameplay_transport/reward_bag_use.rs:98; crates/gameplay/dispatch/src/gameplay_transport/reward_bag_use.rs:589–605 checks weighted selection at helper scope. | Independently sourced boundary draws for weighted and multi-output gifts → exact item count/order in backpack and receipt. |
| client side (feature test, wire-recorded fixture) | NONE | — | Recorded bag use with output/container events → result shown and new items visible; Full response → bag still selectable. |

Gap size: M — Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`
