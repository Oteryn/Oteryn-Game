| id | happy | refusals | hard | parity | client | gap size |
|---|---|---|---|---|---|---|
| S19 | PARTIAL | PARTIAL | PARTIAL | NONE | PARTIAL | M |
| S05 | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | L |
| S07 | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| W18 | PARTIAL | PARTIAL | PARTIAL | NONE | PARTIAL | L |
| ADD-0026 | FULL | PARTIAL | NONE | NONE | PARTIAL | M |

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
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/house_podium_dispatch.rs:1090,1111 proves accepted protocol paths. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/house_podium_dispatch.rs:609 proves protocol rejection in walk handling. | Matrix for invalid appearance, stale revision, forbidden house access, bad variant/unowned display and unsupported rotation -> exact refusal with unaffected item. |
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
