| id | happy | refusals | hard | parity | client | gap size |
|---|---|---|---|---|---|---|
| I19 | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| P18 | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | L |
| P21 | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | L |
| W09 | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| W19a | FULL | PARTIAL | PARTIAL | PARTIAL | NONE | M |
| W19b | FULL | PARTIAL | PARTIAL | PARTIAL | NONE | M |
| W19c | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| W19d | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| W19e | FULL | PARTIAL | PARTIAL | PARTIAL | NONE | M |
| W22a | PARTIAL | PARTIAL | NONE | PARTIAL | PARTIAL | M |
| W22b | PARTIAL | PARTIAL | NONE | PARTIAL | PARTIAL | L |
| E01 | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | L |
| E02 | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| E03 | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| E04 | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | L |
| E05 | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | L |
| E06 | PARTIAL | PARTIAL | PARTIAL | PARTIAL | NONE | M |
| E07 | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | L |
| E08 | FULL | NONE | PARTIAL | PARTIAL | FULL | M |
| E09 | FULL | PARTIAL | PARTIAL | PARTIAL | FULL | M |
| E10 | FULL | PARTIAL | FULL | PARTIAL | PARTIAL | L |
| E11 | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| E12 | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | L |
| P01 | FULL | PARTIAL | PARTIAL | PARTIAL | FULL | L |
| P02 | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | L |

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

### W19b Sadzenie roślin

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete scenario → expected outcome) |
|---|---|---|---|
| happy path end to end (client intent → server route → durable state/PG → reply) | FULL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/item_seed_planting.rs:366–408 sends USE and checks seed, target and PG proof through crates/gameplay/dispatch/src/gameplay_transport/item_craft/planting.rs:7. | Garden entry and exit with live client → destination plus watersplash after commit. |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/item_seed_planting.rs:376–378 checks rolled-back Rejected via crates/gameplay/dispatch/src/gameplay_transport/item_craft/planting.rs:286. | Distant, stale, wrong substrate and blocked ground → TooFar, StaleState, NothingToUse or NotPossible per branch, with seed retained. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/item_seed_planting.rs:439–485 checks replay and unique achievement through crates/gameplay/dispatch/src/gameplay_transport/item_craft/planting.rs:286. | Lose ground commit ack and reconnect → original plant and one grant; stale generation → no world mutation. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/item_seed_planting.rs:381–408 pins preserved vs consumed seeds and committed output via crates/gameplay/dispatch/src/gameplay_transport/item_craft/planting.rs:7. | Source substrate/species and growth sequence vectors → exact map item and timing. |
| client side (feature test, wire-recorded fixture) | NONE | — | Recorded planting result plus map delta → native tile changes and selected seed count updates. |

Gap size: M — Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### W19c Fajerwerki i zabawki

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete scenario → expected outcome) |
|---|---|---|---|
| happy path end to end (client intent → server route → durable state/PG → reply) | FULL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/novelty_items/scenario.rs:547–642 checks committed USE, output and retained cues through crates/gameplay/dispatch/src/gameplay_transport/novelty_item_use.rs:100. | Client firework use → durable retirement and visible effect on nearby observer. |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/novelty_items/scenario.rs:531–540 checks NoTarget and TooFar plus retained item via crates/gameplay/dispatch/src/gameplay_transport/novelty_item_use.rs:363–388. | Illegal target, inactive toy and missing source → exact typed refusal and no cue. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/novelty_items/scenario.rs:762–817 verifies replay and single progress via crates/gameplay/dispatch/src/gameplay_transport/novelty_item_use.rs:196. | Drop ack after prize/effect commit and resume → original result with no second prize, damage or cue; superseded connection → no mutation. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/novelty_items/scenario.rs:557–571 and :737 checks exact cue and damage via crates/gameplay/dispatch/src/gameplay_transport/novelty_item_use.rs:217. | Source toy matrix and roll cutoffs → exact cues, order, damage and expiry. |
| client side (feature test, wire-recorded fixture) | PARTIAL | apps/client/src/features/0023-presentation/tests/play_additional.rs:84–136 decodes and projects distinct bursts through PlayView. | Recorded use and observer effect stream → correct burst once, then expiry. |

Gap size: M — Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### W19d Przedmioty odblokowujące wygląd

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete scenario → expected outcome) |
|---|---|---|---|
| happy path end to end (client intent → server route → durable state/PG → reply) | FULL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/item_cosmetics/positive.rs:383–432 and :147–191 send USE through crates/gameplay/dispatch/src/gameplay_transport/connection/routing/use_item.rs:15 and check PG grants, receipt and consumption. | Live client completes component set → catalogue updates on the grant commit. |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/item_cosmetics/positive.rs:435–447 asserts NotPossible without grant through crates/gameplay/dispatch/src/gameplay_transport/connection/routing/use_item.rs:15. | Already-owned random pool, unsupported appearance and stale item → branch-specific reply, no consumption. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/item_cosmetics/positive.rs:403–432 asserts duplicate command and one grant through crates/gameplay/dispatch/src/gameplay_transport/connection/routing/use_item.rs:15. | Lose ack on last component and reconnect → one grant, one component debit; stale generation → no grant. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/item_cosmetics/positive.rs:362 and :190 checks addon mask and component threshold via ordinary USE; crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/nx5_cosmetics.rs:23–52 qualifies fixed-rule catalogue only. | Source-derived random selection, thresholds and preservation table → exact mount/outfit/addons and costs. |
| client side (feature test, wire-recorded fixture) | PARTIAL | apps/client/src/features/0025-appearance/tests/unlocks.rs:10–83 uses snapshot fixture plus encoded synthetic delta through appearance feature and checks catalogue, notices and draft. | Recorded item grant and repeated catalogue → one visible unlock and consumed inventory. |

Gap size: M — Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### W19e Odrdzewiacz, loteria, jubileusz

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete scenario → expected outcome) |
|---|---|---|---|
| happy path end to end (client intent → server route → durable state/PG → reply) | FULL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/rust_lottery.rs:424–479 checks USE wire result and PG item/receipt rows through crates/gameplay/dispatch/src/gameplay_transport/connection/routing/use_item.rs:542; crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/reward_bag.rs:299–326 checks gift outputs through crates/gameplay/dispatch/src/gameplay_transport/reward_bag_use.rs:98. | Live jubilee and lottery UI → durable outputs and matching result. |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/reward_bag.rs:351–355 checks capacity refusal for the shared reward bag caller crates/gameplay/dispatch/src/gameplay_transport/reward_bag_use.rs:98. | Wrong rust target, missing remover and full prize output → exact USE refusal with source/tool intact. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/rust_lottery.rs:278–412 checks ack loss/resume and no second mint/tool debit through crates/gameplay/dispatch/src/gameplay_transport/connection/routing/use_item.rs:542. | Fence superseded generation and drop ack on jubilee reward → unchanged stale attempt, original current reward once. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/rust_lottery.rs:460–500 and :564–594 check deterministic outcome and achievements through crates/gameplay/dispatch/src/gameplay_transport/connection/routing/use_item.rs:542. | Crystal/Tibia threshold vectors → exact rust conversion, lottery prize or no prize and jubilee quantities. |
| client side (feature test, wire-recorded fixture) | NONE | — | Recorded winning, losing and rusted-item exchanges → correct result text and item deltas. |

Gap size: M — Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### W22a Losowanie łupu potworów

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete scenario → expected outcome) |
|---|---|---|---|
| happy path end to end (client intent → server route → durable state/PG → reply) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/w22a_loot.rs:35–59 invokes the kill fixture, which calls qualification at crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/kill_reward_e2e_fixtures.rs:1604 and verifies PG rows at crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/w22a_loot_fixtures.rs:406–450 through crates/gameplay/dispatch/src/gameplay_transport/kill_reward.rs:4089. | Player attack through corpse open → reply includes ordered durable nested loot with charges and fluid subtype. |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/w22a_loot_fixtures.rs:419–424 verifies outside case and no partial mint via crates/gameplay/dispatch/src/gameplay_transport/kill_reward.rs:4089. | Oversize or invalid loot subtree and unavailable settlement → exact retry/refusal and no partial corpse contents. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | NONE | — | Replay kill occurrence or lose settlement ack during reconnect → original corpse and mint IDs once; stale owner generation → no second settlement. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/w22a_loot_fixtures.rs:406–450 pins quantities, nesting and subtype through crates/gameplay/dispatch/src/gameplay_transport/kill_reward.rs:4089. | Source RNG thresholds, quantity bounds and recursive order → exact item tree from fixed draws. |
| client side (feature test, wire-recorded fixture) | PARTIAL | apps/client/src/features/0014-container-tree/tests/play.rs:6–57 drives ground-handle Open and pending projection via container feature. | Recorded corpse open with nested charged/fluid loot → matching rows, icons and quantities. |

Gap size: M — Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### W22b Modyfikatory łupu

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete scenario → expected outcome) |
|---|---|---|---|
| happy path end to end (client intent → server route → durable state/PG → reply) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/w22a_loot_fixtures.rs:362–395 checks durable Gut and Duplex output via crates/gameplay/dispatch/src/gameplay_transport/kill_reward.rs:4446–4516; crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/hunting_stamina_fixtures.rs:342–381 checks stamina and corpse rows. | Client kills with combined modifiers then opens corpse → same durable result and wire tree. |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/w22a_loot_fixtures.rs:399 and crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/hunting_stamina_fixtures.rs:363 check inactive bonus and suppressed loot through crates/gameplay/dispatch/src/gameplay_transport/kill_reward.rs:4492–4519. | Missing extra-mint reservation → retained retry and no partial extra roll; exempt boss loot → event modifier skipped. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | NONE | — | Drop settlement ack with extra roll active and retry after reconnect → one durable base and bonus set; obsolete generation → no extra mint. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/w22a_loot_fixtures.rs:362–395 checks Gut widening and Duplex rolls through crates/gameplay/dispatch/src/gameplay_transport/kill_reward.rs:4502–4516. | Source-derived draw matrix with Gut, boss slot, stamina threshold, Double Loot and Duplex → exact order, amounts and eligibility. |
| client side (feature test, wire-recorded fixture) | PARTIAL | apps/client/src/features/0151-daily-boost/tests/play.rs:138–158 verifies boost feature request and native snapshot; apps/client/src/features/0014-container-tree/tests/play.rs:36–52 verifies container open. | Recorded boosted kill and corpse contents → correct displayed state and quantities. |

Gap size: L — Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### E01 Sklep NPC i bank

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete scenario → expected outcome) |
|---|---|---|---|
| happy path end to end (client intent → server route → durable state/PG → reply) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/npc_shop_fixtures.rs:1269–1343 sends real shop wire and checks sale/PG; crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/scenarios/s2_economy.rs:365–381 exercises the bank durable owner beneath crates/gameplay/dispatch/src/gameplay_transport/npc_command.rs:902. | Client bank deposit, withdrawal and transfer dialogue → matching balances, carried change and reply. |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/npc_shop_fixtures.rs:972–1003 and :1489–1518 assert inventory unchanged for capacity, empty or unavailable sale via crates/gameplay/dispatch/src/gameplay_transport/connection/routing/npc_shop.rs:14. | Wrong quote revision, range, funds, closed service and invalid amount → exact refusal; test bank insufficient funds, bad recipient and full withdrawal destination → unchanged balances. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/npc_shop_fixtures.rs:1417–1486 verifies lost sale ack and duplicate wire outcome; crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/scenarios/s2_economy.rs:378 verifies deposit replay at owner. | Change generation during bank confirmation and lose withdrawal ack → stale attempt refused, committed withdrawal replayed once. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/npc_shop_fixtures.rs:1048–1063 pins packed fee, stack quantities and receipt via crates/gameplay/dispatch/src/gameplay_transport/connection/routing/npc_shop.rs:14. | Source shop pricing and bank change vectors → exact rounding and transaction order. |
| client side (feature test, wire-recorded fixture) | PARTIAL | apps/client/src/features/0081-npc-shop/tests/play.rs:79–151 exercises session commands and encoded replies through shop panel. | Recorded purchase and bank dialogue → inventory, visible statements and refusal text agree. |

Gap size: L — Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### E02 Wymiana monet u NPC

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete scenario → expected outcome) |
|---|---|---|---|
| happy path end to end (client intent → server route → durable state/PG → reply) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/coin_exchange.rs:300–337 calls composed NPC talk, hitting crates/gameplay/dispatch/src/gameplay_transport/npc_command.rs:1217 and crates/gameplay/dispatch/src/gameplay_transport/npc_command/coin_exchange.rs:220, then checks reply and PG coins. | Send framed greeting, denomination, amount and confirmation → wire reply and conserved PG coin value. |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/coin_exchange.rs:284–339 checks zero amount and atomic owner refusals via crates/gameplay/dispatch/src/gameplay_transport/npc_command/coin_exchange.rs:220. | Confirm out of range, after talking to another NPC, and with a superseded generation → refused with no conversion. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/coin_exchange.rs:343–353 and :401–427 check replay and recovery without a second exchange through crates/gameplay/dispatch/src/gameplay_transport/npc_command/coin_exchange.rs:241. | Lose reply over the socket then resume conversation → historical reply and one exchange. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/coin_exchange.rs:294–337 asserts denominations and atomic storage boundaries through crates/gameplay/dispatch/src/gameplay_transport/npc_command/coin_exchange.rs:220. | Source exact prompt order, parsing aliases and denomination boundaries → exact dialogue and quantities. |
| client side (feature test, wire-recorded fixture) | PARTIAL | apps/client/src/features/0003-npc-service/tests/play.rs:157–211 drives real dialogue projection and command enqueue. | Recorded exchange conversation and result → correct history, inventory and closed prompt on reconnect. |

Gap size: M — Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### E03 Monety i konwertery złota

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete scenario → expected outcome) |
|---|---|---|---|
| happy path end to end (client intent → server route → durable state/PG → reply) | FULL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/coin_exchange.rs:681–714 and :1389–1431 send coin and converter USE frames through crates/gameplay/dispatch/src/gameplay_transport/connection/routing/use_item.rs:15 and assert PG delta and toggle replies; :997–1049 checks converter owner charges and tick. | Client targeted gold converter and depleted charge → correct inventory delta and feedback. |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/coin_exchange.rs:705–714 and :1005–1021 checks NotPossible and invalid source via crates/gameplay/dispatch/src/gameplay_transport/coin_use.rs:306 and :496. | Full change destination, stale source, wrong target and exhausted charges → precise disposition or unchanged fallback. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/coin_exchange.rs:739–785 and :1237–1288 asserts stale fence, recovery and single charge via crates/gameplay/dispatch/src/gameplay_transport/coin_use.rs:75 and :306. | Lose ack during automatic converter tick and reconnect → no extra conversion or charge. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/coin_exchange.rs:997–1044 checks 500-charge depletion behavior and 100-to-1 automatic conversion via crates/gameplay/dispatch/src/gameplay_transport/coin_use.rs:202 and :306. | Source vectors for 99/100/101 stacks, denomination precedence and tick interval → exact output and remaining charges. |
| client side (feature test, wire-recorded fixture) | PARTIAL | apps/client/src/features/0015-item-use/tests/play.rs:237–267 checks inventory targeting and single enqueue through USE feature. | Recorded conversion success, depletion and refusal → native inventory and notices reflect authoritative result. |

Gap size: M — Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### E04 Handel między graczami

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete scenario → expected outcome) |
|---|---|---|---|
| happy path end to end (client intent → server route → durable state/PG → reply) | FULL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/player_trade_fixtures.rs:1221–1295 and :1626–1647 verify two wire sessions, completion and swapped PG custody through crates/gameplay/dispatch/src/gameplay_transport/connection/routing/player_trade.rs:8. | Both native clients exchange nested backpacks → counterpart views and durable custody agree. |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/player_trade_fixtures.rs:1393–1492 checks stale and range failures through crates/gameplay/dispatch/src/gameplay_transport/player_trade/command.rs:204 and crates/gameplay/dispatch/src/gameplay_transport/connection/routing/player_trade.rs:8. | Drive malformed, unsupported partner, busy, no backpack, untradeable offer, stale revision and final capacity branches → exact response and atomic custody. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/player_trade_fixtures.rs:1280–1295 and :1647 verifies duplicate completion and one audit via crates/gameplay/dispatch/src/gameplay_transport/player_trade/command.rs:664. | Drop both completion replies after swap and reconnect either side → same outcome once; replace one generation during second accept → no stale settlement. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/player_trade_fixtures.rs:967–1009 checks frozen nested views via crates/gameplay/dispatch/src/gameplay_transport/connection/routing/player_trade.rs:8. | Source accept/counteroffer and proximity/capacity vectors → exact invalidation order, ownership and payload. |
| client side (feature test, wire-recorded fixture) | PARTIAL | apps/client/src/features/0060-player-trade/tests/play.rs:97–154 and :242–278 check session commands, incoming offer and terminal updates. | Recorded two-client completion/cancel/refusal streams → panels close/reset and show correct inventory once. |

Gap size: L — Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### E05 Oferty i historia rynku

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete scenario → expected outcome) |
|---|---|---|---|
| happy path end to end (client intent → server route → durable state/PG → reply) | FULL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/e2e_mkt_lifecycle.rs:324–359 verifies placed and accepted receipts, stock, fee, reservation and settlement through crates/gameplay/dispatch/src/gameplay_transport/connection/routing/market.rs:8; :611–628 verifies history projection. | Native client posts and accepts across two accounts → offer, history, Inbox and bank reconcile. |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/market_fixtures.rs:695–742 and :897–936 check prohibited stock, bounds and capability refusal through crates/gameplay/dispatch/src/gameplay_transport/connection/routing/market.rs:8. | Table-drive remaining invalid action, premium, self-accept, stale quantity/price, insufficient funds and Inbox reservation refusals → exact wire code and no fee. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/e2e_mkt_lifecycle.rs:444–475 and :654–695 assert loss recovery, signed resume refusals and unchanged durable effects via crates/gameplay/dispatch/src/gameplay_transport/connection/routing/market.rs:8. | Race two partial fills across generation takeover → accepted sum equals stock and every charge has one receipt. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/scenarios/s2_economy.rs:182–217 verifies fee and accepted quantities via market exchange; crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/market_fixtures.rs:736–742 pins cap and lifetime. | Reference cases at fee min/max and matching tie → exact rounding and price/time priority. |
| client side (feature test, wire-recorded fixture) | PARTIAL | apps/client/src/features/0063-market/tests/play.rs:89–147 asserts commands, result rows and insufficient-funds feedback via market feature. | Recorded matching, cancellation and paged history → correct row identities and terminal UI. |

Gap size: L — Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### E06 Wygaszanie ofert i zwroty

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete scenario → expected outcome) |
|---|---|---|---|
| happy path end to end (client intent → server route → durable state/PG → reply) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/market.rs:318–345 checks `advance_market`, the durable caller used at apps/game-server/src/node/market_scheduler.rs:32, and asserts refund/expiry; crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/e2e_mkt_lifecycle.rs:611–632 checks real history wire. | Run node scheduler against due offers without player traffic → refund and state visible on next history query. |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/market.rs:255–280 and crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/market_fixtures.rs:576–629 check busy/partial expiry via read-side market settlement. | Lose world ownership mid-pass → old node cannot expire or refund; retry under successor succeeds. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/market.rs:334–345 and crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/e2e_mkt_lifecycle.rs:621–632 verify repeated scheduler operation and history without extra refund through `advance_market` and market route. | Cut expiry commit ack and race scheduled settlement with cancel/history → one refund, one terminal state and conserved escrow. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/market_fixtures.rs:782–801 checks 29 vs 30 days through market route. | Exact boundary ±1 microsecond and partially filled buy/sell → expiry time and residual refund match reference. |
| client side (feature test, wire-recorded fixture) | NONE | — | Expiry is server-owned. If exposed in history, replay recorded expired entry → expired status, remaining amount and returned stock shown. |

Gap size: M — Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### E07 Depot, skrzynka i magazyn

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete scenario → expected outcome) |
|---|---|---|---|
| happy path end to end (client intent → server route → durable state/PG → reply) | FULL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/depot_dispatch/stash_cases.rs:604–668 verifies framed open/stow/withdraw through crates/gameplay/dispatch/src/gameplay_transport/connection/routing/stash.rs:9; :343–401 checks durable balance. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/depot_dispatch/mail_cases.rs:850–932 verifies locker Inbox and nested parcel projection. | One live client uses a locker across towns → correct depot, shared stash and Inbox custody. |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/depot_dispatch/stash_cases.rs:160–174, :468 and :625–664 check AmountLimit, NoRoom, Unsupported, Insufficient and Stale through crates/gameplay/dispatch/src/gameplay_transport/connection/routing/stash.rs:9. | Exercise remaining unavailable locker, capability, unsupported item and wrong custody branches → exact outcome and preserved item. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/depot_dispatch/stash_cases.rs:303–314 and :343–401 check faulted stow and receipt identity/fence through crates/gameplay/dispatch/src/gameplay_transport/connection/routing/stash.rs:9. | Disconnect after partial withdrawal ack loss and re-enter another town → one debit and one mint; no cross-generation reuse. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/depot_dispatch/stash_cases.rs:496–542 checks shared stash and withdrawal across towns and :147–174 pins maximums through crates/gameplay/dispatch/src/gameplay_transport/connection/routing/stash.rs:9. | Source stack/weight boundaries and depot/Inbox routing precedence → exact counts and destinations. |
| client side (feature test, wire-recorded fixture) | PARTIAL | apps/client/src/features/0062-stash/tests/play.rs:329–371 checks session price flow and restored page via stash feature. | Recorded locker and Inbox snapshots plus stash stow/withdraw → same items, quantities and refusal text. |

Gap size: L — Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### E08 Wyszukiwanie i odbiór z depotu

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete scenario → expected outcome) |
|---|---|---|---|
| happy path end to end (client intent → server route → durable state/PG → reply) | FULL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/depot_search.rs:35–71 sends search and Retrieve All through crates/gameplay/dispatch/src/gameplay_transport/depot_search.rs:138 and asserts returned counts, PG custody and move receipts. | Mixed depot, stash and Inbox retrieval → aggregate and moved custody correspond. |
| refusals (every refusal code/branch of the route) | NONE | — | Malformed payload, stale fence, actor away from locker, missing ID, insufficient capacity and unavailable storage → exact result for each branch and no partial move. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/depot_search.rs:72–91 replays over a new connection through crates/gameplay/dispatch/src/gameplay_transport/depot_search.rs:138 and checks one move footprint. | Drop reply on a multi-item batch then resume → retained count and unchanged custody; superseded generation → no move. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/depot_search.rs:35–69 checks exact counts and stable instance transfer via crates/gameplay/dispatch/src/gameplay_transport/depot_search.rs:204. | Source-based depot/Inbox/stash ordering, tiers and Retrieve One vs All → exact locations and quantity. |
| client side (feature test, wire-recorded fixture) | FULL | apps/client/src/features/0153-depot-search/tests/e2e_n03.rs:277–343 asserts native paging and selected Retrieve One using capture input when configured and fixture fallback; apps/client/src/features/0153-depot-search/tests/play.rs:107–168 checks Retrieve All projection. | Recorded mixed-location capacity refusal → actionable panel and unchanged quantities. |

Gap size: M — Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### E09 Listy i przesyłki

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete scenario → expected outcome) |
|---|---|---|---|
| happy path end to end (client intent → server route → durable state/PG → reply) | FULL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/depot_dispatch/mail_cases.rs:1105–1180 checks framed Post, Posted and durable custody through crates/gameplay/dispatch/src/gameplay_transport/connection/routing/mail.rs:6; :313–332 asserts stamped parcel and nested label through crates/gameplay/dispatch/src/gameplay_transport/mail.rs:129. | Live sender and recipient → posted item opens in recipient Inbox with same contents. |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/depot_dispatch/mail_cases.rs:184–212 tests wrong/far mailbox, unknown recipient and intact source via crates/gameplay/dispatch/src/gameplay_transport/mail.rs:55 and :129. | Full Inbox, sender cooldown, unaddressed parcel and replay conflict → exact MailOutcome and unchanged custody. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/depot_dispatch/mail_cases.rs:639–719 asserts lost ack recovery, stale generation and original receipt via the mail move path crates/gameplay/dispatch/src/gameplay_transport/mail.rs:129. | Concurrent parcel replay while recipient retrieves → one delivery of same parcel UUID and one retrieval. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/depot_dispatch/mail_cases.rs:308–332 asserts stamped ID and preserved nested label via crates/gameplay/dispatch/src/gameplay_transport/mail.rs:129. | Source address parsing, stamping order and throttle boundary → exact outcomes and retained label. |
| client side (feature test, wire-recorded fixture) | FULL | apps/client/src/features/0115-mail/tests/play.rs:297–316 and :330–364 replay optional recorded write/post/unknown responses through the mail feature, with default synthesized payloads. | Recorded recipient view and Inbox-full outcome → matching item and actionable feedback. |

Gap size: M — Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### E10 Sklep, zakupy i historia

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete scenario → expected outcome) |
|---|---|---|---|
| happy path end to end (client intent → server route → durable state/PG → reply) | FULL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/store_purchase_history.rs:90–143 checks purchase wire outcomes and PG-backed history through crates/gameplay/dispatch/src/gameplay_transport/connection/routing/store.rs:23 with a fake Platform wallet. | Native client buys, claims, then reopens history → game entitlement and delivery match the settled order. |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/store_purchase_history.rs:94–105 and :145–172 check insufficient balance, stale quote, capability and malformed history cursor via crates/gameplay/dispatch/src/gameplay_transport/connection/routing/store.rs:23. | Exercise unavailable offer, disabled purchases, restricted account, invalid customization and claim refusal → exact result and zero duplicate debits or mints. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | FULL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/store_receipt_outcomes.rs:444–570 checks uncertain intent, recovery, duplicate result and one debit/mint; crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/store_retry_fence.rs:124–193 checks abandoned generation cannot write, through crates/gameplay/dispatch/src/gameplay_transport/connection/routing/store.rs:23. | Repeat lost ack across paginated history refresh → same order identity and one row. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/store_purchase_history.rs:116–134 verifies descending order, tie direction, price and currency via crates/gameplay/dispatch/src/gameplay_transport/connection/routing/store.rs:23. | Reference price quote and multi-page order ties → same quoted values and stable cursor with no skipped entries. |
| client side (feature test, wire-recorded fixture) | PARTIAL | apps/client/src/features/0154-store/tests/play.rs:221–285 drives native confirmation, reply apply and catalogue request. | Recorded quote, purchase, claim and history → visible state agrees after retry. |

Gap size: L — Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### E11 Monety transferowe i bazar postaci

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete scenario → expected outcome) |
|---|---|---|---|
| happy path end to end (client intent → server route → durable state/PG → reply) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/coin_market/gift.rs:11–13 and :93–134 exercise Game wire → crates/gameplay/dispatch/src/gameplay_transport/coin_transfer.rs:49 → Game PG operation recovery → transfer receipt with a fake Platform peer. Character Bazaar and the real wallet ledger belong to Platform (AGENTS.md:17). | Game boundary integration with actual Platform test peer → correlated transfer receipt and wallet entries. |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/coin_market/gift.rs:145–240 and :270–286 covers quote expiry/reuse, changed recipient, same account, idempotency conflict and insufficient transfer via crates/gameplay/dispatch/src/gameplay_transport/coin_transfer.rs:49. | Malformed input and transfer disabled/missing service → typed invalid/unavailable result and zero PG operations. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/coin_market/gift.rs:103–134 and :272–286 checks ack loss, worker restart, duplicate confirm and stale owner via crates/gameplay/dispatch/src/gameplay_transport/coin_transfer.rs:121. | Reconnect after confirm issued then poll from successor generation → original receipt and one wallet transfer. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/coin_market/gift.rs:79–95 and :124–134 pins legacy quote total and source-wallet debit behavior through crates/gameplay/dispatch/src/gameplay_transport/coin_transfer.rs:98–124. | Reference mixed-balance review and confirmation → exact eligible amount and debit order at the contract boundary. |
| client side (feature test, wire-recorded fixture) | PARTIAL | apps/client/src/features/0154-store/tests/play.rs:365–404 verifies review before confirmation and exact retry through the Store gift controls. | Recorded pending/settled gift responses → one receipt and correct visible balances. |

Gap size: M — Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### E12 Najemnicy i usługi domowe

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete scenario → expected outcome) |
|---|---|---|---|
| happy path end to end (client intent → server route → durable state/PG → reply) | FULL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/hireling_lifecycle/wire.rs:96–123 asserts lamp placement, colors, return reply and PG-backed Inbox via crates/gameplay/dispatch/src/gameplay_transport/connection/routing/hireling_management.rs:5 and ordinary USE. | Client hires and configures then buys a house service → purchased entitlement, same lamp identity and service receipt. |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/hireling_lifecycle/wire.rs:75–81 and crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/hireling_lifecycle_fixtures.rs:1150–1173, :1282 checks invalid placement, full Inbox and OutfitNotOwned through hireling and USE callers. | Table-drive ACL, missing identity, stale quote, invalid appearance and service-specific capacity/funds → exact refusal with no charge. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/hireling_lifecycle/wire.rs:171–208 and :254–293 verifies outfit lost ack/resume, single use and lost ingress through crates/gameplay/dispatch/src/gameplay_transport/connection/routing/hireling_management.rs:5. | Lose paid service reply while generation changes → original receipt with one charge, obsolete owner cannot mutate. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/hireling_lifecycle/wire.rs:104–123 pins binding, appearance and lamp transition via management route. | Source hireling role/cost/order vectors → exact offer, amount and resulting service/entitlement. |
| client side (feature test, wire-recorded fixture) | PARTIAL | apps/client/src/features/0250-hireling-management/tests/play.rs:73–154 and :208–225 checks real play queue and bound configuration quote. | Recorded recall, service purchase and refused outfit → correct selected hireling, feedback and pending state. |

Gap size: L — Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### P01 Bestiariusz i charmy

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete scenario → expected outcome) |
|---|---|---|---|
| happy path end to end (client intent → server route → durable state/PG → reply) | FULL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/charm_progression.rs:299–330 and :446–460 drive unlock/assign/remove through crates/gameplay/dispatch/src/gameplay_transport/connection/routing/charm_progression.rs:8 and assert PG receipts/fees; crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/srx2_scavenge.rs:488–526 verifies actual skinning output and replay. | One session earns threshold, unlocks and equips charm then triggers effect → client and PG snapshots agree. |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/charm_progression.rs:216–217 and :286–298 checks capability and missing assignment through charm route; crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/srx2_scavenge.rs:894–895 checks NoRoom via skinning owner. | Exercise stale stage, locked/incomplete race, slot limit, insufficient points/gold and malformed action → exact outcome with unchanged balances. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/charm_progression.rs:446–472 verifies one paid remove; crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/srx2_scavenge.rs:1144–1161 checks identical replay and custody via USE owner. | ResetAll commit ack lost then reconnect → same reply and one fee/refund; stale assignment generation cannot affect next hit. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/charm_progression.rs:308–312 and :446–460 pins unlock cost and remove fee through charm route; crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/all_charms_incoming_order.rs:488–520 checks incoming order and replay at combat owner. | Source thresholds, proc/mitigation order, all grade values and fee rounding → exact effects and point balances. |
| client side (feature test, wire-recorded fixture) | FULL | apps/client/src/features/0067-bestiary-charm-progression/tests/e2e_p01.rs:51–89 and :119–172 accept recorded payloads with synthesized defaults and assert query/refusal panel behavior. | Recorded paid reset and subsequent unlock → reconnect restores correct point balance and assignments. |

Gap size: L — Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### P02 Bosstiariusz, punkty i sloty

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete scenario → expected outcome) |
|---|---|---|---|
| happy path end to end (client intent → server route → durable state/PG → reply) | FULL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/bosstiary_slots.rs:154–210 uses framed slots via crates/gameplay/dispatch/src/gameplay_transport/connection/routing/boss_encounter.rs:29 and production kill settlement to assert PG kill credit and slot view; crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/bosstiary_slot_loot_kill.rs:302–344 checks loot through the real kill path. | Native client earns second slot and equips then kills → current points and loot projection agree. |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/bosstiary_slots.rs:154–168 and :305–318 checks locked slot and stale owner via crates/gameplay/dispatch/src/gameplay_transport/boss_encounter.rs:128. | Malformed request, invalid index, incomplete/boosted/duplicate boss, insufficient removal fee and unavailable read → exact refusal and no slot mutation. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/bosstiary_slots.rs:169–178, :292–318 checks duplicate death, fee rows and stale owner via kill and slot owners. | Drop paid removal ack during reconnect → original receipt and one fee; race equip vs death → captured bonus matches committed event. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/bosstiary_slots.rs:199–210 and :242–296 checks 270-point projection, boosted bonus, at-death snapshot and removal fees via crates/gameplay/dispatch/src/gameplay_transport/boss_encounter.rs:128. | Reference category threshold grid, interpolation/rounding and daily equipment exceptions → exact stage, points, fee and loot. |
| client side (feature test, wire-recorded fixture) | PARTIAL | apps/client/src/features/0117-boss-encounter/tests/slots.rs:118–219 sends native detailed query and equip/remove and asserts refusal, selected name and confirmed bonus. | Recorded kill, equipment bonus and removal refusal → correct native slots, points and unchanged selection. |

Gap size: L — Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`
