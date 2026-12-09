| id | happy | refusals | hard | parity | client | gap size |
|---|---|---|---|---|---|---|
| S19 | PARTIAL | PARTIAL | PARTIAL | NONE | PARTIAL | M |
| S05 | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | L |
| S07 | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| W18 | PARTIAL | PARTIAL | PARTIAL | NONE | PARTIAL | L |
| ADD-0026 | FULL | PARTIAL | NONE | NONE | PARTIAL | M |
| P19 | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| S09 | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| S10 | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | L |
| S16d | EXCLUDED (owner) | — | — | — | — | — |
| W01a | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | L |
| W01b | PARTIAL | PARTIAL | PARTIAL | PARTIAL | NONE | M |
| W04 | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | L |
| W05a | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| W05b | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | L |
| W05c | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| W05d | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | L |
| W12 | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| W13 | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| W16 | PARTIAL | PARTIAL | NONE | PARTIAL | PARTIAL | L |
| W20a | PARTIAL | NONE | PARTIAL | PARTIAL | PARTIAL | M |
| W23 | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| W24 | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| W02 | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | L |
| W03 | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| W06 | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | L |

Coverage at base 16fe2d513bddc44394352cf46b08283604893f45. FULL covers the applicable aspect, PARTIAL covers a slice, and NONE means no qualifying evidence found. For autonomous mechanics, the clock, scheduler, or world event replaces client intent. Transient mechanics use live authority state where applicable. Scripted client peers count for their asserted feature behavior. Gap sizes estimate distinct test cases after grouping parameterized scenarios.

### S19 Wskaźnik pisania gracza

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/player_typing_wire_tests.rs:299 drives served intent and observes on/off through crates/gameplay/dispatch/src/gameplay_transport/connection/routing/player_typing.rs:11 with a test authority. | Two real composed players in range -> accept and deliver typing only to eligible observer. |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/player_typing_wire_tests.rs:262,278,323 assert negotiation, rate limit and malformed input rejection at the served route. | Fenced or control-lost author -> rejected and no observer update. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/player_typing_wire_tests.rs:310 asserts duplicate response and one authority call. | Disconnect while typing and resume -> old generation cannot publish and observer indicator clears even when stop was lost. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | NONE | — | Reference start/stop visibility and expiry trace -> same transition order and timing where specified. |
| client side (feature test, wire-recorded fixture) | PARTIAL | apps/client/src/features/0233-player-typing/tests/play.rs:92,107 drive session panel and composer via apps/client/src/features/0233-player-typing/protocol.rs:7. | Recorded start/stop and reconnect -> indicator clears and stale update stays absent. |

Gap size: M · Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### S05 Domy, czynsz, aukcje i gildhalla

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/house_wire.rs:282,296,362,395 drive crates/gameplay/dispatch/src/gameplay_transport/connection/routing/house.rs:39 through ACL/notice replies and SQL. apps/game-server/tests/support/authority_cases/house_rent.rs:197 calls the rent owner and reads eviction. | Bid and settle auction via player/worker entry points -> winner gets title and debits settle exactly once. Guild leadership transfer -> revised guildhall ownership projection. |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/house_wire.rs:298,492,548 asserts ACL conflict, capability rejection and detailed invalid/cancel refusals through the house route. | Table of non-owner, stale ownership, expired auction, insufficient funds, and ineligible guild successor -> precise branch reply and unchanged title/escrow. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/house_wire.rs:272,287,581 asserts lost ACL ack and durable duplicate replay through the house route. | Lose bid or guild transfer acknowledgement, reconnect and repeat -> original receipt and one debit/transfer. Rotate generation during settlement -> stale controller cannot mutate. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | apps/game-server/tests/support/authority_cases/house_rent.rs:173,197 exercises 29/31-day owner inactivity through advance_house_rent. | Reference 30-day boundary, rent grace/eviction order and auction ties -> matching title and coin outcomes. |
| client side (feature test, wire-recorded fixture) | PARTIAL | apps/client/src/features/0099-guildhall/tests/play.rs:195,233,245 drives guildhall session panel through apps/client/src/features/0099-guildhall/protocol.rs:12. | Recorded rent/auction and access-list replies -> correct revisions, status and refusal feedback. |

Gap size: L · Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### S07 Łóżka: rezerwacja, sen i pobudka

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | FULL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/bed_sleep_dispatch_fixtures.rs:93,105,123,134,142 drives the composed sleep session, fresh login and receipt via crates/gameplay/dispatch/src/gameplay_transport/connection/routing/bed.rs:19 and checks reserved pair, rest and wake in PG. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/bed_sleep_dispatch_fixtures.rs:60,65 asserts rejection at the real bed owner. crates/gameplay/dispatch/src/gameplay_transport/bed_sleep_dispatch_tests.rs:74 drives ingress gates with a stub owner. | Occupied reciprocal pair, stale ACL and expired premium through served modal -> corresponding refusal with active session and unchanged reservation. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/bed_sleep_dispatch_fixtures.rs:82,86 exercises rollback. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/bed_regen.rs:75,88,91 proves one wake settlement at admission. | Lost sleep commit ack with successor takeover -> one sleeper and receipt, predecessor cannot mutate. Concurrent wake/sleep -> at most one active reservation. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/bed_regen.rs:26,82 tests 899/900-second soul boundary and current premium at admission. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/bed_sleep_dispatch_fixtures.rs:137 asserts restored values. | Pinned source sleep/food/vitals cap matrix -> identical regeneration and consumption order. |
| client side (feature test, wire-recorded fixture) | PARTIAL | crates/client-ui/src/features/0011-world-interaction/state.rs:220,230 asserts real menu construction with a bed object. | Recorded bed modal and wake receipt -> shows skill choice, terminal transition and restored values once. |

Gap size: M · Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### W18 Podia i dekoracje domów

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/house_podium_dispatch.rs:880,886,1112 asserts served SET/query and stored projection via crates/gameplay/dispatch/src/gameplay_transport/connection/routing/house_podium.rs:32. | Load remaining decoration families and rotate each direction -> persisted appearance and correct footprint/container contents after relog. |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/house_podium_dispatch.rs:1254,1258 asserts wire NotOwned through the SET route. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/house_podium_dispatch.rs:609 asserts protocol rejection in walk handling. | Matrix for invalid appearance, stale revision, forbidden house access, bad variant and unsupported rotation -> exact refusal with unaffected item. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/house_podium_dispatch.rs:971,981,1017 asserts lost SET commit ack with one stored revision and resumed result. | Rotate occupied fixture across controller takeover -> one revision and contents preserved. Lost rotation ack -> original result without rotating again. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | NONE | — | Reference pairs for 34277, 37883 and 23397 plus decoration catalog -> exact variant IDs, turn order and allowed transforms. |
| client side (feature test, wire-recorded fixture) | PARTIAL | apps/client/src/features/0150-house-podium/tests/play.rs:219,240,258 asserts projection and no-path feedback through apps/client/src/features/0150-house-podium/protocol.rs:6. | Recorded rotate and podium update -> map art, direction and stored display agree after refresh. |

Gap size: L · Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### ADD-0026 Pogoda regionalna

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | FULL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/weather_wire.rs:128,143 uses the composed serve path crates/gameplay/dispatch/src/gameplay_transport/connection/serve/snapshot.rs:678 and decodes the domain 22 snapshot for the admitted actor’s area. Weather is a projection of the shipped source. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/weather_wire.rs:151,152 asserts no snapshot without capability 26 through the same serve path. | Move from bound to unbound region -> one Unavailable update with no stale active weather. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | NONE | — | Reconnect/transfer over slot boundary -> one full current snapshot and no old delta. Duplicate refresh -> no extra revision. Superseded connection -> no new projection. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | NONE | — | Fixed source vector for region/slot, intensity and underground visibility -> specified output. Establish reference applicability for regional weather. |
| client side (feature test, wire-recorded fixture) | PARTIAL | apps/client/src/features/0026-world-weather/tests/play.rs:23,45,59 drives weather scene apps/client/src/features/0026-world-weather/view.rs:3 and asserts floor/clear/light behavior. | Recorded snapshot and delta -> decoded overlay replaces and clears across region transitions. |

Gap size: M · Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### P19 Potwory influenced i fiendish

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/party_xp_fixtures.rs:1363,1661 drains real attacks and rewards. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/forge_creature_fixtures.rs:106,156 reads PG dust and corpse MINT through crates/gameplay/dispatch/src/gameplay_transport/kill_reward.rs:2584. | Send attack and open/loot corpse over the connection -> one physical sliver stack and matching dust/XP projection. |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/forge_creature_fixtures.rs:100,106 asserts eligibility permutations. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/party_xp_fixtures.rs:1403,1420 covers stale lease at settlement. | Forge reward from an already replaced creature generation -> unchanged dust/XP and no mint; assert served rejection where the command has a reply. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/party_xp_fixtures.rs:1654,1659 replays the pending kill. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/forge_creature_fixtures.rs:223,236 checks retry across duplex expiry. | Disconnect before settle reply and take over -> matching projection and one kill receipt, one sliver mint. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/forge_creature_fixtures.rs:93,112,157 checks XP order, dust cap and fiendish sliver bounds at the durable settlement caller. | Pinned current reference tiers, assignment cadence and influenced/fiendish XP and dust endpoints -> matching outcomes across roll boundaries. |
| client side (feature test, wire-recorded fixture) | PARTIAL | apps/client/src/features/0006-world-spatial-entities/tests/play.rs:94,104 drives scene marks through presentation state. | Recorded mark, kill, corpse and balance frames -> marks clear and loot and balance match settlement. |

Gap size: M · Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### S09 Wylogowanie, PZ i bezczynność

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/idle_kick.rs:277,315,392,399 runs crates/gameplay/dispatch/src/gameplay_transport/connection/serve/idle.rs:37 and asserts warning, terminal row and saved position. | Client logout in safe PZ via real wire -> accepted reply and one durable final-position write. |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/idle_kick.rs:339,348 covers NOLOGOUT and late relocation at release fence. | Fight lock outside PZ, busy release and unavailable exemption facts -> expected retry/refusal behavior with active session and one warning. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/idle_kick.rs:384 checks that stale transport cannot release or save. | Reconnect after warning -> retained deadline and no duplicate warning. Lose accepted logout reply -> terminal state and one save across retry. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/idle_kick.rs:315,370 exercises production warning once and NOLOGOUT lifecycle. | Pinned 15-minute warning and removal boundary, with gameplay input, passive traffic and PZ/fight transitions -> exact timers and order. |
| client side (feature test, wire-recorded fixture) | PARTIAL | apps/client/src/features/0021-logout/tests/play.rs:6,14 checks only refusal message formatting via logout_refusal_text. | Recorded fight refusal then accepted logout -> stays in play until accepted and shows correct feedback. |

Gap size: M · Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### S10 NPC: mowa, podróże i Rashid

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/npc_paid_travel_fixtures.rs:64,1250,1253,1263 reaches composed NPC owner used by crates/gameplay/dispatch/src/gameplay_transport/connection/routing/npc.rs:37 and checks conversation, gold and saved arrival. | Native served conversation through arrival -> dialogue, inventory and movement frames match PG. Complete Rashid access/service through scheduled NPC placement -> one durable unlock. |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/npc_paid_travel_fixtures.rs:1173,1217,1218 checks invalid answer and transaction refusal without fare. | Expired quote, malformed actor, out-of-range actor, wrong confirmation, insufficient funds and ineligible quest or premium -> branch response, no debit or relocation. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/npc_paid_travel_fixtures.rs:1248,1270,1278 checks retained arrival and one receipt after replay. | Reconnect during quote and after lost arrival reply -> no stale branch accepted, fare deducted once, new generation sees arrival. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/npc_paid_travel_fixtures.rs:1253,1261 asserts quoted source-route fare and destination at the real owner. | Reference matrix for voice assignment, route/price, scripted quest order and daily Rashid service -> reachable matching profile at each location and day. |
| client side (feature test, wire-recorded fixture) | PARTIAL | apps/client/src/features/0003-npc-service/tests/play.rs:179,201,209 asserts conversation text, outgoing NPC intent and late-open suppression through dialogue ingress. | Recorded voice, travel and Rashid service frames -> correct text/tab, arrival and available actions after reconnect. |

Gap size: L · Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### S16d Dawnport: pokoje, drzwi i ekwipunek

EXCLUDED (owner)

### W01a AI potworów

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/monster_attacks.rs:260,277,282 drives crates/gameplay/dispatch/src/gameplay_transport/monster_ai_cycle.rs:130 and checks actual selection and health loss between swings. | Full served acquisition/chase/flee/cast scenario -> visible motion and effects match authoritative hit results, durable damage where applicable. |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/monster_attacks.rs:176,177,187 tests full armor absorption through the real AI drain. | Target despawn, protected tile, blocked line of sight, missing profile and expired room -> suppress only affected action with no damage or cooldown leakage. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/monster_attacks.rs:181,183 repeats the same instant and observes no duplicate block publication. | Replace target generation mid-think and reconnect during a queued attack -> no hit on stale handle and one publication for accepted action. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/monster-ai/src/ai_think/think_tests/native_parity.rs:224,226,233 exercises think’s Crystal flee/cast order. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/monster_attacks.rs:324,331,333 checks loaded field rules in the real owner case. | Source traces with multiple candidates, retarget intervals, summon/defense/spell ordering and blocked chase -> expected actions per tick under real owner. |
| client side (feature test, wire-recorded fixture) | PARTIAL | apps/client/src/features/0006-world-spatial-entities/tests/play.rs:47,55 drives spatial update application, a generic projection slice. | Record aggro/chase/flee/vanish frames -> rendered actor and target changes follow the authoritative AI sequence. |

Gap size: L · Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### W01b Spawn i odradzanie potworów

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/cyclopedia.rs:797,801 drives the real carrier’s scheduling method used by crates/gameplay/dispatch/src/gameplay_transport/world_respawns.rs:74 and asserts the boosted due time after death. | Kill via normal combat with a connected observer -> old generation disappears, next generation appears at deadline with correct placement and appearance. |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/entities/src/carrier/spawn.rs:408,433 exercises occupied/blocked schedule decisions only. | Live spawn job with an interested player or occupied cell -> no actor until correct successor/retry and no duplicate placement. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/world_respawns/world_respawns_tests.rs:199,211,216 drives the real respawn job across same-node replacement and observes a live successor. | Reconnect between warning and admit -> current generation only. Repeat a due wake on the same owner -> exactly one successor and no duplicate spawn publication. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/entities/src/carrier/spawn.rs:374,379,389 checks Crystal timing and blockable behavior in RespawnSchedule. | Run source timing matrix at real job entry, including warning publication, three occupied retries and configured intervals -> expected deadline and event order. |
| client side (feature test, wire-recorded fixture) | NONE | — | Recorded death, spawn warning and successor update -> old target cleared and one successor selectable. |

Gap size: M · Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### W04 Najazdy i fale

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/raid_live.rs:397,425,430,515 drives persisted raid advance and real wave owner used by crates/gameplay/dispatch/src/gameplay_transport/raid_live.rs:736 and checks placed actors/rows. | Start a due firing using the normal worker and query via crates/gameplay/dispatch/src/gameplay_transport/connection/routing/raid_schedule.rs:11 -> client sees same firing and ordered announcements/waves through completion. |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/raid_live.rs:375,496 uses persisted advance and asserts effects withheld before their due time. | Malformed query, missing capability, stale generation, inactive run, bad bundle pin and blocked wave cells -> appropriate rejection/defer and no skipped or duplicate effects. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/raid_live.rs:432,515 replays one committed wave with one set of placements. | Process stop after wave placement before acknowledgement, then new node/generation -> rehydrated wave with one set of actors and stale-node write refused. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/raid_live.rs:219,222,394 checks real raid definition timing and announcement advance. apps/game-server/src/lifted_tests/auto/world_src_flower_postgres.rs:55,60 checks selected Flower wave timing/counts. | Pinned multi-wave traces across Flower, Stampede, boss and persistent raids -> exact message order, actor counts and cleanup/retention rules. |
| client side (feature test, wire-recorded fixture) | PARTIAL | apps/client/src/features/0149-raid-schedule/tests/play.rs:201,215,230 runs real client session with a synthetic wire peer. :337 asserts refusal feedback in scripted feature flow. | Recorded live announcement and staged waves -> panel and world view track the same firing. |

Gap size: L · Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### W05a Zapis serwera i odliczanie

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/server_save_countdown.rs:27,40,45 exercises PG planned reset read used by crates/gameplay/dispatch/src/gameplay_transport/server_save_countdown.rs:90. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/world_event_fixtures.rs:233,253 covers served post-reset state and receipt. | Drive real countdown through 5 to 1 then epoch reset -> each notice arrives once, state writes drain and next admission sees new epoch. |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/server_save_countdown.rs:27,69 asserts absent/retiring epoch suppresses plans. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/world_event_fixtures.rs:235 covers malformed reset query. | Busy or unavailable reset plan and missing notice capability -> defer/suppress notices and retain correct reset timing. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/world_event_fixtures.rs:282,296,361 checks reset-query replay and fence. apps/client/src/features/0031-tutorial-notices/tests/play.rs:84,85 checks retained client warning. | Lose notice at reset boundary and resume -> current countdown/epoch only. Repeat old reset job after takeover -> one epoch advance. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/server_save_countdown.rs:45,49,56 asserts Berlin time, DST conversion and Crystal minute-warning helper against a loaded plan. | Controlled production reset across DST plus five warning ticks -> pinned schedule and publication order. |
| client side (feature test, wire-recorded fixture) | PARTIAL | apps/client/src/features/0031-tutorial-notices/tests/play.rs:25,38,85 shows countdown and retained warning through the feature. | Recorded countdown plus epoch transition -> shows current remaining minutes and clears completed countdown. |

Gap size: M · Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### W05b Codzienne zmiany świata

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/world_event_fixtures.rs:103,117,238,243 drives reset store and served query. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/daily_world_gates_fixtures.rs:440,460 invokes movement owner behind crates/gameplay/dispatch/src/gameplay_transport/daily_world_gates.rs:127. | Advance scheduler to each daily variant and step via wire -> correct route/return and epoch publication, saved state where appropriate. |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/daily_world_gates_fixtures.rs:440,460 asserts correct destination or no teleport for fixed cases from crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/daily_world_gates.rs:89. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/world_event_fixtures.rs:235 asserts invalid query. | Table for off-day and missing requirement across each affected gate plus stale selection -> stays put or uses permitted exit with exact movement reply. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/world_event_fixtures.rs:282,296,361 checks reset query reload, duplicates and generation fence. | Repeat/reset race while actor crosses changing gate -> coherent epoch, no two arrivals. Lose arrival reply and reconnect -> authoritative destination for winning intent. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/daily_world_gates.rs:17 and crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/daily_world_gates_fixtures.rs:460 assert source ID/destination cases via movement. | Pinned calendar draw and all gate/exit ID and level/premium variants -> expected decision and destination from real daily scheduler and movement. |
| client side (feature test, wire-recorded fixture) | PARTIAL | apps/client/src/features/0006-world-spatial-entities/tests/play.rs:47,55 exercises generic relocation projection. | Recorded active and closed daily gate transitions -> correct position and availability through refresh. |

Gap size: L · Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### W05c NPC według dnia i godziny

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | apps/game-server/src/node/serve/bundle_npcs.rs:1726,1731,1734 drives TimedNpcSpawns::tick through tick_with_effects at :253, also called by apps/game-server/src/node/serve/supervision.rs:524. | Serve to an observer through weekday and intraday transitions -> correct NPC/location and usable service when scheduled. |
| refusals (every refusal code/branch of the route) | PARTIAL | apps/game-server/src/node/serve/bundle_npcs.rs:1768,1784 checks occupied cell and missing placement eligibility through the scheduler. | Wrong clock window or unloaded anchor -> no service exposure or unintended fallback spawn. Old NPC handle -> stale-target reply. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | apps/game-server/src/node/serve/bundle_npcs.rs:1747,1756,1782 checks old actor retirement, same-day idempotence and retry after blockage. | Reconnect during rollover with in-flight old NPC conversation -> one current NPC, old interaction invalidated and no stale UI. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | apps/game-server/src/node/serve/bundle_npcs.rs:1734 compares all seven placements to the scheduler’s destination function. :1137,1154 exercises dated source shop fixtures through reconcile. | Independent donor time/coordinate vectors for Rashid and daily/hourly contacts, including timezone boundary -> exact active anchor and no overlapping instances. |
| client side (feature test, wire-recorded fixture) | PARTIAL | apps/client/src/features/0006-world-spatial-entities/tests/play.rs:5,8 tests generic same-floor visibility to the scene. | Recorded NPC rotation while dialogue is open -> old actor removed and replacement can be interacted with at new anchor. |

Gap size: M · Owning test directory: `apps/game-server/src/lifted_tests/auto/`

### W05d Kalendarz wydarzeń sezonowych

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/world_event_fixtures.rs:233,246,253 covers seasonal reset query via crates/gameplay/dispatch/src/gameplay_transport/connection/routing/world_event.rs:14. :708,717 covers Santa conversation/MINT through the NPC owner. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/cake_phases.rs:93,128,136 covers owner USE and persisted cake bite. | Complete Cake through bridge opening, completion/failure and reward via wire -> item 48227, correct phase, PG progress and reward. Run Hare start through visible wave and cleanup. |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/cake_phases.rs:125,142 checks cooldown and refusal in the owner. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/world_event_fixtures.rs:729,742 checks repeat Santa gift refusal. | Out-of-window gift or cake interaction, wrong stage/ingredient, unqualified player and invalid seasonal query -> expected reply and no extra progress or rewards. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/cake_phases.rs:121,123,128 checks replay under lock with single bite. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/world_event_fixtures.rs:725,742 checks gift replay/permanent claim. | Lose seasonal reward reply during epoch change and reconnect -> original receipt on replay and no duplicate reward/error-driven phase advancement. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/cake_phases.rs:125,169,176 asserts Cake cooldown and stage boundary via real owner. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/world_event_fixtures.rs:246 checks Halloween projection. | Reference start/end instants, Cake bridge item and phase thresholds, seasonal reward order and Hare calendar/wave -> exact boundary and event outcomes. |
| client side (feature test, wire-recorded fixture) | PARTIAL | apps/client/src/features/0053-world-event/tests/play.rs:114,118 drives query to panel through feature session. | Recorded Halloween, Christmas, Cake and Hare transitions -> label and active state update correctly across reset. |

Gap size: L · Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### W12 Odkrywanie mapy i datki

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | FULL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/cyclopedia.rs:662,669,676 exercises crates/gameplay/dispatch/src/gameplay_transport/connection/routing/cyclopedia.rs:8 and asserts donation reply, bank debit and burn; crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/cyclopedia/speed.rs:133,163,179 drives routed movement and durable discovery reset. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/cyclopedia.rs:707,709,808,813 asserts insufficient funds and boosted-area denial without pool change. | Failed premium/area and invalid amount/overflow plus out-of-date area state -> exact code with unchanged bank, inventory and pool. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/cyclopedia.rs:694,703 proves restarted duplicate and retained donation receipt. :834 proves replayed denial after epoch change. | Lose donation ack with successor reconnect -> one fee burn and original result, predecessor denied. Race pool selection and donate -> funds accounted once in winning epoch. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/cyclopedia.rs:669,801 checks purse-before-bank and real persisted doubling of respawn rate. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/cyclopedia/speed.rs:134,165 asserts current speed curve output. | Independent current Tibia/source discovery bonus vectors at both boundaries and key levels -> intended values/formula through movement pace, plus draw order if specified. |
| client side (feature test, wire-recorded fixture) | PARTIAL | apps/client/src/features/0057-cyclopedia-map/tests/play.rs:164,212,320 drives map panel success and refusal through the session. | Recorded exploration, donation and speed/reset frames -> area, pool and bonus agree with server state. |

Gap size: M · Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### W13 Dzienne premie potwora i bossa

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | FULL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/daily_boost.rs:419,435 serves query through crates/gameplay/dispatch/src/gameplay_transport/connection/routing/daily_boost.rs:6 and :526,539 confirms persisted choice reload. :200,217 exercises prelogin world info. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/daily_boost.rs:399,553,575 covers capability, malformed payload and unavailable epoch. :40 checks replaced connection rejection. | Absent candidate pool and unavailable PG/retry during reset over served query -> unavailable reply and no stale world data. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/daily_boost.rs:516,539 checks cold reload, :565,566 exercises parked query and replaced-connection fence. | Drop result across reset and reconnect -> new query observes new epoch, stale query cannot send prior boost as current. Same kill replay -> one boosted XP/loot settlement. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/daily_boost.rs:650,655,659 exercises durable 30-day pool exclusion. :481,486 checks equipment membership only. | Matched boosted/unboosted kills -> exact XP, loot/duplicate roll order, respawn delay and equipment-only boss bonus through real consumers. |
| client side (feature test, wire-recorded fixture) | PARTIAL | apps/client/src/features/0151-daily-boost/tests/play.rs:148,151,158 drives panel query and renders selected epoch. | Recorded login-info and in-game refresh across reset -> both use current creature, boss and epoch. |

Gap size: M · Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### W16 Populacja Summer 2026

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/summer_population.rs:157,172,177 drives real AI cycle crates/gameplay/dispatch/src/gameplay_transport/monster_ai_cycle.rs:130. :613,628,635 drives NPC owner used by crates/gameplay/dispatch/src/gameplay_transport/connection/routing/npc.rs:37 and checks catalogue dialogue. | Each Summer encounter from first entry to boss death, loot and exit -> persisted reward and progression plus correct live reply. Each Summer quest chain -> objectives complete in order and service unlock survives relog. |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/summer_population.rs:655,669,674 tests stale NPC handle and unchanged progression revision. | Missing prerequisite, wrong boss roster, out-of-order quest action and invalid target -> precise refusal and unchanged progression/loot. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | NONE | — | Reconnect during encounter or objective, drop reward ack and repeat death/claim -> one reward/progress write and retired generation denied. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/summer_population.rs:72,158,178 checks timed mana-drain source attack in real AI and :441 checks loot planner against pinned table only. | Independent donor data for all Radiant encounters, AI order, loot, NPC anchors and quests -> observed source values through normal routes. |
| client side (feature test, wire-recorded fixture) | PARTIAL | apps/client/src/features/0006-world-spatial-entities/tests/play.rs:53,55 tests generic world projection. | Recorded Radiant roster/encounter and quest progress -> correct actor names, objectives and loot shown. |

Gap size: L · Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### W20a Światło dnia i nocy

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/connection/serve/poll_tests.rs:209,221,231 uses real refresh crates/gameplay/dispatch/src/gameplay_transport/connection/serve/refresh.rs:832 with injected clock and decodes recurring clock deltas. | Composed admission with real source across dusk/dawn -> initial domain 18 snapshot and ordered deltas with expected color/brightness. |
| refusals (every refusal code/branch of the route) | NONE | — | Missing capability -> no domain 18. Unavailable source -> expected serve termination and no invalid lighting frame. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/connection/serve/poll_tests.rs:210,215 asserts contiguous revisions during interleaved commands. crates/gameplay/world/src/world_clock.rs:427,429 checks duplicate instant in pacer only. | Lost dusk delta and resume at dawn -> full current snapshot at carried revision with no old delta. Stale transport -> no new light updates. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/world/src/world_clock.rs:348,375,380 asserts clock and Crystal light vectors at source functions used by crates/gameplay/dispatch/src/gameplay_transport/connection/serve/snapshot.rs:651. | Send pinned color/light/time boundary vectors through real snapshot and refresh -> exact emitted bytes at transition and midnight wrap. |
| client side (feature test, wire-recorded fixture) | PARTIAL | apps/client/src/features/0019-world-light/tests/play.rs:301,303 drives client view tick and checks time text and ambient color. | Recorded join, transition and resume frames -> clock and ambient render new value once. |

Gap size: M · Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### W23 Obywatelstwo i świątynia

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/character_home_town.rs:148,153,168,202,305 invokes paced movement crates/gameplay/dispatch/src/gameplay_transport/paced_movement.rs:420 and verifies citizenship PG receipt and saved temple respawn. | Wire step at qualified citizenship tile, then death/login -> private confirmation, persisted town and matching temple position snapshot. |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/citizen_qualification.rs:188,205,210 verifies real movement/feedback/receipt outcomes over track and progress cases. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/character_home_town.rs:239,244 checks foreign channel and stale authority. | Missing temple mapping, unavailable quest/profile and denied premium/qualification at routed step -> unchanged citizenship with prescribed feedback or safe fallback. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/character_home_town.rs:159,168 verifies same-town idempotence, :244 fences stale lease, :296,305 reloads temple. | Drop acknowledgement after citizenship step and resume or replay -> one receipt, correct temple and no old-generation update. Race premium expiry with death -> one eligible destination. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/character_home_town.rs:202,230 asserts temple and arrival effect order via real owner. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/citizen_qualification.rs:188,210 checks source-gated quest track fixture. | Pinned town/temple map and denial/qualification matrix -> exact destinations and feedback for all supported citizenship tiles. |
| client side (feature test, wire-recorded fixture) | PARTIAL | apps/client/src/features/0013-paced-movement/tests/play.rs:30,35,43 checks generic step reply projection. | Recorded citizenship confirmation and temple return -> private text and destination agree with persisted town. |

Gap size: M · Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### W24 Dźwięki otoczenia stref

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/ambient_b24.rs:89,111 uses composed serve and checks negotiated snapshot. :126,175 exercises ambient owner through crates/gameplay/dispatch/src/gameplay_transport/connection/authority/composed.rs:188. | Wire walk across zones and time boundary -> emitted ambient delta starts correct loop and clears on exit through crates/gameplay/dispatch/src/gameplay_transport/connection/serve/refresh.rs:917. |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/ambient_b24.rs:126,175 asserts silence cue where no pinned city sound should play. | Ambient capability off, missing sound facts and unknown zone -> silence/suppression with no stray cue or revision. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/ambient_b24.rs:130 asserts repeated observation yields no duplicate. apps/client/tests/ambient_b24.rs:66,67 asserts ambient survives presentation burst. | Reconnect after lost clear delta and old-generation cue delivery -> snapshot starts current zone sound once, no old loop persists. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/ambient_b24.rs:144,149 asserts Thais day cue 25 through the real producer with a seeded zone. | Pinned sound-zone day/night IDs, enter/exit rules and transitions -> exact cues from live world changes. |
| client side (feature test, wire-recorded fixture) | PARTIAL | apps/client/tests/ambient_b24.rs:21,25 drives the client view cue queue and checks ambient ID, including clear cue in loop. | Recorded ambient deltas into the audio adapter -> loop switches once and releases previous sound at exit. |

Gap size: M · Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### W02 Wejścia i instancje bossów

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | FULL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/boss_activity.rs:1004,1013,1081,1100 drives accepted lever and scope barrier through crates/gameplay/dispatch/src/gameplay_transport/connection/routing/boss_encounter.rs:17, with durable terminal source and live instance actor. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/boss_activity.rs:842,845,848 checks level refusal with no handoff/cooldown. :890,893 checks authority rejection. | Party count and position, cooldown/active instance, exhausted capacity, mismatched content/room pin, disabled encounter and unsupported or malformed command -> exact refusal with no allocation or cooldown write. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/boss_activity.rs:1048,1111,1121 asserts stale source retired and replayed retained handoff. :1034 checks lease advances. | Drop barrier/reply mid-handoff and reconnect from both sides, including mixed party health -> one destination lease per participant and one cooldown. Simultaneous timeout/kill with reconnect -> one terminal outcome and return. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/boss_activity.rs:1082,1087 asserts actual placement against configured entry. | Pin lever geometry, each supported boss entry minimum/maximum, levels, cooldown, spawn/order and exit deadline to donor values -> exact handoff and return. |
| client side (feature test, wire-recorded fixture) | PARTIAL | apps/client/src/features/0117-boss-encounter/tests/play.rs:102,121,128 drives client panel/session for boss data. | Recorded group handoff/barrier, refused entry and return -> client switches once and shows precise refusal. |

Gap size: L · Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### W03 Skrzynia nagród bossów

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | FULL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/boss_activity/rewards.rs:285,289 exercises real reward drain after instance boss death. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/boss_rewards_fixtures.rs:642,662,686,711 drives crates/gameplay/dispatch/src/gameplay_transport/connection/routing/boss_rewards.rs:13 and checks browse, take and collect-all replies with PG custody. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/boss_rewards_fixtures.rs:702,737,759,907 checks no room, out of reach, stale and expired at served or composed collection entry points. | Malformed browse/take, invalid ordinal, missing death and foreign character via served command -> exact refusal and intact entitlement. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/boss_rewards_fixtures.rs:672,675,735,745 checks duplicate and durable replay with stable collection count and stale guard at :753. | Lose collection acknowledgement mid-transfer and reconnect -> original outcome, one custody change and no duplicate mint or old-writer transfer. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/boss_activity/rewards.rs:637,658 compares real corpse audit provenance with pinned source definitions. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/boss_rewards_fixtures.rs:711 asserts durable collection order/capacity fixture. | Pinned contribution shares, item draw order, eligibility and expiry boundary -> same recipient items and retained rows through native settlement and take. |
| client side (feature test, wire-recorded fixture) | PARTIAL | apps/client/src/features/0224-boss-rewards/tests/play.rs:218,222,532 uses feature form and synthetic wire session to assert partial-collect result and remaining row. | Recorded settlement-to-browse/take session through reconnect -> collected items absent and partial remainder stable. |

Gap size: M · Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### W06 Echo Warden

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/echo_warden.rs:158,179,826,844 drives real kill producer, step callback crates/gameplay/dispatch/src/gameplay_transport/paced_movement.rs:1420 and live formation. :579,594 checks PG charm/item settlement. | Client kill, walk into spawned portal, defeat formation and open/retrieve reward via wire -> portal despawns, party gets correct durable credit and one corpse reward is visible. |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/echo_warden.rs:629,639,656 checks bystander exclusion and conflicting occurrence/stale connection at durable owner. | Expired portal, invalid participant and blocked placement -> no activation/rewards and correct step/portal result. Ineligible kill -> no portal or charm receipt. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/echo_warden.rs:600,611,616 replays lethal capture into real reward owner and asserts one catalyst. :656 checks connection-generation fence. | Reconnect between portal entry and formation or lose reward reply -> one formation and stable durable credit/corpse; stale participant cannot advance it. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/echo_warden.rs:172,179 uses configured probability in actual kill producer. :546,592,598 asserts health, charm and catalyst counts at owner. | Independent reference for spawn chance/delay, formation and expiry, eligible contributors and each scroll/catalyst interval -> pinned outcomes rather than values read from same implementation. |
| client side (feature test, wire-recorded fixture) | PARTIAL | apps/client/src/features/0006-world-spatial-entities/tests/play.rs:262,268,340 exercises decoding synthetic portal/container payloads, click-to-walk and displayed loot. | Recorded portal spawn, entry/expiry and reward from one server lifecycle -> resource disappears and container presents earned loot exactly once. |

Gap size: L · Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`
