| id | happy | refusals | hard | parity | client | gap size |
|---|---|---|---|---|---|---|
| W07 | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| W10 | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| W11 | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| W17 | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | L |
| W21 | PARTIAL | PARTIAL | PARTIAL | NONE | PARTIAL | M |

Coverage reflects static inspection at the pinned base. FULL covers the applicable aspect, PARTIAL identifies a verified slice, and NONE means no qualifying assertion was found. Scripted peer replies exercise the client but do not establish recorded production-wire coverage. For projection-only or local features, the happy-path gap is evaluated at the feature’s actual state boundary.

### W07 Soulpit i Soul Core

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/soulpit_shared_entry/native.rs:234` drives `crates/gameplay/dispatch/src/gameplay_transport/soulpit.rs:67` → `crates/gameplay/dispatch/src/gameplay_transport/soulpit/entry.rs:19`, asserts committed USE, one core debit and instance rows at :254, then checks return at :568. | Actual client USE through admission and PG -> decoded scope barrier, core decrement, mastery and return. |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/soulpit_shared_entry/native.rs:239` asserts undersized room rejects without debit through `crates/gameplay/dispatch/src/gameplay_transport/soulpit/entry.rs:19`. | Wrong obelisk/core, wrong tile, occupied slot, stale handle and solo gate -> route refusal and zero spend. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/soulpit.rs:245` and :261 assert stale crafting USE preserves custody through `crates/gameplay/dispatch/src/gameplay_transport/soulpit.rs:67`; native timeout at `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/soulpit_shared_entry/native.rs:459` leaves zero rewards. | Lose entry ACK and reconnect -> one core debit and same instance; retry terminal kill across generation -> one mastery. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | `apps/client/src/features/0015-item-use/tests/play_additional.rs:56` exercises the Crystal core-on-obelisk and exit interaction order via `apps/client/src/features/0015-item-use/input.rs:10`. | Pinned reference wave counts, delays and mastery/reward values -> production encounter matches each boundary. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0015-item-use/tests/activity_scope.rs:84` and :110 use a duplex peer to assert targeting and rendering through `apps/client/src/play/activity_scope.rs:206`. | Record actual entry, refusal and exit frames -> correct scene and inventory after replay. |

Gap size: M · crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/

### W10 Hazard i Primal Ordeal

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/srvgap2_primal_chain.rs:198` sends the production boss lever routed through `crates/gameplay/dispatch/src/gameplay_transport/endgame_entry.rs:55`, asserts scope and PG hazard/quest settlement at :609 and terminal return at :688. | Real client lever then hazard-selection intent -> durable selection and decoded return/reply. |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/boss_activity.rs:843` asserts level refusal and absent barrier on the world lever path through `crates/gameplay/dispatch/src/gameplay_transport/endgame_entry.rs:55`. | Malformed and unknown boss, unqualified room, stale scope and invalid Hazard selection -> distinct refusal and no handoff/selection write. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/srvgap2_primal_chain.rs:688` asserts one automatic return and receipt after production death settlement through `crates/gameplay/dispatch/src/gameplay_transport/hazard.rs:140`. | Drop lever ACK, reconnect during combat, retry stale-generation selection -> same run and one unlock. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/srvgap2_primal_chain.rs:496` and :633 assert source warmup and 60-second exit policy via the native Primal owner. | Exercise crystal-beast cadence at min/max counts and Hazard damage/level formulas against pinned reference values. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0117-boss-encounter/tests/play.rs:118` exercises the shared boss feature and panel reducer `apps/client/src/features/0117-boss-encounter/protocol.rs:13`. | Record native Primal lever, Hazard selection and return -> current scope and levels display correctly. |

Gap size: M · crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/

### W11 Soul War i Rotten Blood

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/w11_world_journeys.rs:265` drives real lever exchange through `crates/gameplay/dispatch/src/gameplay_transport/endgame_entry.rs:55`, asserts handoff and return at :350 and one Rotten Blood outfit/receipt at :388; Soul War reward owner invoked at :378. | Client through live PG for both chains -> final reward and return decoded in the client. |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/w11_published_soul_war_lever.rs:195` asserts incomplete final chain refusal and zero handoffs through `crates/gameplay/dispatch/src/gameplay_transport/endgame_entry.rs:55`. | Malformed key, absent access, level threshold, stale generation and unavailable room for each family -> precise reason with state unchanged. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/w11_published_soul_war_lever.rs:157` stalls the actual Spite publication ACK, reads the durable result and retries at :187. | Disconnect in each final instance and replay reward after reconnect -> one chest/outfit, stale actor unable to settle. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/w11_world_journeys.rs:241` asserts final-before-chain denial then uses real levers in chain order; `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/soul_war_parity.rs:58` verifies activated profile data and counts only three exact Crystal matches. | Settle real boss fights with pinned HP, XP, taint timers and phase damage expectations, including explicit current-Tibia differences. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0117-boss-encounter/tests/activity_additional.rs:362` and :378 drive both successful scripted client chains through `apps/client/src/features/0117-boss-encounter/protocol.rs:13` and assert boss summaries at :455. | Record live wire chains -> redraw each phase and show a single final reward on reconnect. |

Gap size: M · crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/

### W17 Areny i Tibiadrome

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/reaudit_arena_lifecycle_fixtures.rs:460` asserts Drome entry and :1222 checks persisted wave progress through the arena owner, exercised at :1260. | Use actual client on published Svargrond and Drome routes -> paid entry, fight, result and durable claim decoded for both. |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/reaudit_arena_lifecycle_fixtures.rs:423` asserts unqualified Drome entry and :457 checks no fee burn through real arena dispatch. | Exercise insufficient gold, rank locked, occupied arena, premium gate, cooldown, full inventory, invalid reward and stale actor -> each refusal with no fee or reward change. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/reaudit_arena_lifecycle_fixtures.rs:1260` drives `arena_match_command` after Channel restart and asserts identical replay, one award and one mint at :1279–1302. | Disconnect in an active wave, drop paid Svargrond ACK and replay under a new generation -> one fee, correct run ownership, no double reward. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/w17_drome_native_wave.rs:13` uses a test creature table and actual composed wave tick (`crates/gameplay/dispatch/src/gameplay_transport/tibiadrome.rs:704`); `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/reaudit_arena_lifecycle_fixtures.rs:579` checks spawned wave. | Published native pool -> five qualified profiles with source health scaling, rotation rewards and threshold order. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0170-arena/tests/play.rs:134` asserts request bytes through the session loop; :189 verifies inventory-full feedback via `apps/client/src/features/0170-arena/protocol.rs:7`. | Record real admission, wave transitions and reward receipt -> correct panel phase and claim status. |

Gap size: L · crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/

### W21 Wybór trudności bossów

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/boss_difficulty.rs:124` and :154 assert matching windows and :170 checks stored selection through `crates/gameplay/dispatch/src/gameplay_transport/boss_difficulty.rs:45`; start at :207 refuses without a profile. | Qualified live profile plus actual client Start -> instance handoff at selected difficulty and decoded receipt. |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/boss_difficulty.rs:109`, :190, :211, :265, :288 and :317 assert unavailable, conflict, no profile, missing, changed and closed via route/owner at `crates/gameplay/dispatch/src/gameplay_transport/boss_difficulty.rs:45`. | Malformed request, stale fence and accepted profile with no room -> exact invalid/admission refusal and no instance. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/boss_difficulty.rs:132` asserts duplicate transport reply and one context; :185 checks same ID with different payload at the durable owner. | Lose Start ACK then reconnect -> one instance and stable receipt; old generation cannot start or cancel. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | NONE | — | Approved reference difficulty profiles -> combat scaling, caps and reward order match published reference, or pin Oteryn contract if no reference mechanic exists. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0225-boss-difficulty/tests/play.rs:102` submits admitted native commands through the form in `apps/client/src/features/0225-boss-difficulty/view.rs:10`. | Replay production window, preview and start exchange -> correct selected level and pending state after ACK loss. |

Gap size: M · crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/
