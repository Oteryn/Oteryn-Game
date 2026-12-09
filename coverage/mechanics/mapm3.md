# Mechanics test coverage mapm3

| id | happy | refusals | hard | parity | client | gap size |
|---|---|---|---|---|---|---|
| M11b | PARTIAL | NONE | PARTIAL | PARTIAL | NONE | M |
| ADD-0012 | PARTIAL | NONE | NONE | NONE | PARTIAL | L |
| ADD-0146 | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| I01 | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| I03 | PARTIAL | PARTIAL | NONE | PARTIAL | PARTIAL | M |

Base `16fe2d513bddc44394352cf46b08283604893f45`. Source inspection only. FULL covers the named aspect, PARTIAL covers an asserted slice, and NONE means no qualifying test was verified. Constructed payloads are called out where server recordings are missing. Gap sizes estimate distinct scenarios, with related refusal inputs grouped where one parameterized test can cover them.

### M11b Magic Rope: magiczna lina

| aspect | status | evidence (test and production path) | missing tests (scenario → expected outcome) |
|---|---|---|---|
| happy path end to end (client intent → server route → durable state/PG → reply) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/bundle_vertical_move.rs:13 → crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/vertical_move_fixtures.rs:1375 checks spoken cast, teleport destination and mana through crates/gameplay/dispatch/src/gameplay_transport/parameter_cast.rs:694. | Send spoken Magic Rope over connection → Cast with teleport delta and persisted paid cast on reload. |
| refusals (every refusal code/branch of the route) | NONE | — | No rope spot, extra parameter, low mana, cooldown, premium or level failure → matching rejection and no move or debit. Destination teleport denied → poff with the callback's paid-cast semantics. |
| hard cases (reconnect, duplicate intent, lost ack, once-only effects, generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/vertical_move_fixtures.rs:1471 calls cast_parameters again and asserts same result, mana and position through crates/gameplay/dispatch/src/gameplay_transport/parameter_cast.rs:694. | Lose reply and reconnect → one charge and original outcome. Supersede generation during relocation → stale cast cannot move or debit. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/vertical_move_fixtures.rs:1444 and :1462 pin candidate fallback and 20 mana through crates/gameplay/dispatch/src/gameplay_transport/parameter_cast.rs:698. | All candidates blocked and projectile-only blocker at south fallback → pinned Crystal feedback and candidate order. |
| client side (feature test, wire-recorded fixture) | NONE | — | Replay recorded Cast and poff packets → HUD updates mana, floor and private feedback. |

Gap size: M. Owner `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`.

### ADD-0012 Zakładanie, zdejmowanie i upuszczanie wyposażenia

| aspect | status | evidence (test and production path) | missing tests (scenario → expected outcome) |
|---|---|---|---|
| happy path end to end (client intent → server route → durable state/PG → reply) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/equipment_effects_owner_tests/committed_moves_tests.rs:79 calls move_equipment directly and rereads equipped movement/suppression. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/stack_quantity.rs:313 asserts ground custody on a stack drop via crates/gameplay/dispatch/src/gameplay_transport/connection/routing/item_move.rs. | Drag carried item to slot, unequip it, then drop equipped item onto ground → command 9 replies, inventory deltas and one PG placement per move. |
| refusals (every refusal code/branch of the route) | NONE | — | Wrong slot, level/vocation gate, incompatible hand, occupied slot, inaccessible handle, full backpack and unreachable tile → precise refusal with unchanged custody and effects. |
| hard cases (reconnect, duplicate intent, lost ack, once-only effects, generation fence) | NONE | — | Lose equip/drop ack during disconnect → original receipt with one transfer. Stale generation attempts unequip after relog → no write. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | NONE | — | Reference fixtures for two-handed gear, ammo stack and displaced item → Crystal/Tibia slot and destination behavior. |
| client side (feature test, wire-recorded fixture) | PARTIAL | crates/client-ui/src/features/0012-item-equip-drop/tests/panel.rs:40 drives drag state and asserts destinations and pending state. | Replay recorded equip, unequip and drop responses → pending clears, slots and map converge. |

Gap size: L. Owner `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`.

### ADD-0146 Sortowanie kontenerów

| aspect | status | evidence (test and production path) | missing tests (scenario → expected outcome) |
|---|---|---|---|
| happy path end to end (client intent → server route → durable state/PG → reply) | FULL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/container_sort.rs:107 runs serve_admitted, :160 asserts command 168 and delta, :184 checks PG ordinals and conservation through crates/gameplay/dispatch/src/gameplay_transport/connection/routing/container_sort.rs:50. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/container_sort.rs:144 and :299 assert closed view and unnegotiated capability refusals at the wire, :339 asserts owner fence refusal. | Malformed payload, missing actor/view, synthetic view, rate cap and owner storage failure → correct reply or unavailable path with order preserved. |
| hard cases (reconnect, duplicate intent, lost ack, once-only effects, generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/container_sort.rs:192 checks wire duplicate, owner replay without view and receipt count, :335 supersedes generation through the production owner. | Disconnect before sort reply and reconnect through route → one receipt and sorted order. Interrupt recursive commit → no partially sorted subtree. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/container_sort.rs:226 pins key/direction ordering and nonrecursive preservation via route 168. These expectations use the local fixture. | Reference equal-key ties and timed-versus-permanent entries → exact order for both directions. |
| client side (feature test, wire-recorded fixture) | PARTIAL | apps/client/src/features/0146-container-sort/tests/play.rs:81 drives pending/response through PlayLink. :117 exercises configured key, direction and recursion. | Replay recorded accepted/rejected replies with order delta → panel settles and rows reorder only on success. |

Gap size: M. Owner `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`.

### I01 Kontenery, pojemność, zagnieżdżanie i stosy

| aspect | status | evidence (test and production path) | missing tests (scenario → expected outcome) |
|---|---|---|---|
| happy path end to end (client intent → server route → durable state/PG → reply) | FULL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/stack_quantity.rs:290 sends wire moves and asserts PG split, nested merge and ground drop via crates/gameplay/dispatch/src/gameplay_transport/connection/routing/item_move.rs. :722 asserts refreshed capacity after drop. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/stack_quantity.rs:318 asserts zero, over-limit, over-source and legacy counts reject, full destination gives NoRoom, and PG retains quantity. | Move a container into itself or its descendant, use closed/stale view or exceed carried weight → refusal with original ancestry, quantity and capacity. |
| hard cases (reconnect, duplicate intent, lost ack, once-only effects, generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/stack_quantity/item_move_9.rs:6 runs interrupted/relog cases, crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/stack_quantity.rs:249 checks PG conservation and :350 replays through restarted item owner. | Drop reply after committed nested merge, reconnect and replay → identical result with unchanged total and one receipt. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/stack_quantity.rs:303 pins same-container split and count limits through command 9. No donor fixture for overflow ordering. | Merge 30 into compatible stack of 90 with space for overflow → reference stack cap, remainder and destination order. |
| client side (feature test, wire-recorded fixture) | PARTIAL | crates/session/src/features/0014-container-tree/tests/e2e_i01.rs:42 drives domain decode and asserts capacity and quantities. apps/client/src/features/0014-container-tree/tests/play.rs:62 drives native open suppression. | Replay recorded counted-move reply and nested view/capacity deltas → visible counts and free space settle once. |

Gap size: M. Owner `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`.

### I03 Oglądanie, teksty i księgi czarów

| aspect | status | evidence (test and production path) | missing tests (scenario → expected outcome) |
|---|---|---|---|
| happy path end to end (client intent → server route → durable state/PG → reply) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/arena_goblet_look.rs:4 runs fenced PG inscription look. crates/gameplay/dispatch/src/gameplay_transport/item_look_tests.rs:912 exercises reading-map text owner, while :650 covers spellbook formatter only. crates/gameplay/dispatch/src/gameplay_transport/item_look.rs:547 reads persisted text and :616 binds spellbook vocation. | Send LOOK for authored text and spellbook after relog → persisted inscription and current-vocation spell list in command reply. |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/item_look_tests.rs:963 asserts the reading-map path returns distance text (same-floor bound and another floor). | Wire look with forged, stale or hidden target, rate exhaustion and unavailable spell state → typed refusal and no text disclosure. |
| hard cases (reconnect, duplicate intent, lost ack, once-only effects, generation fence) | NONE | — | Switch vocation/session while LOOK is pending → old generation returns unavailable. Resend after lost reply and target removal → no disclosure from stale reference. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/item_look_tests.rs:940 pins sign text and range through read_map_sign, :650 pins formatter level groups only. | Route spellbooks for two vocations, including percent-mana spells → Crystal grouping, exact order and mana formatting. |
| client side (feature test, wire-recorded fixture) | PARTIAL | crates/client-runtime/src/features/0011-world-interaction/tests/e2e_i03.rs:80 feeds encoded look replies through world-interaction send and asserts decoded text/refusal. | Replay recorded inscription and spellbook replies through native inspection → exact multiline results and stale target dismissal. |

Gap size: M. Owner `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`.
