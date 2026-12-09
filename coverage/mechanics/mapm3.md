# Mechanics test coverage mapm3

| id | happy | refusals | hard | parity | client | gap size |
|---|---|---|---|---|---|---|
| M11b | PARTIAL | NONE | PARTIAL | PARTIAL | NONE | M |
| ADD-0012 | PARTIAL | NONE | NONE | NONE | PARTIAL | L |
| ADD-0146 | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| I01 | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| I03 | PARTIAL | PARTIAL | NONE | PARTIAL | PARTIAL | M |
| I04 | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| I05 | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| I06 | PARTIAL | PARTIAL | PARTIAL | PARTIAL | NONE | M |
| I07 | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| I08 | FULL | PARTIAL | PARTIAL | PARTIAL | NONE | M |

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

### I04 Pisanie i jednorazowe zapisy

| aspect | status | evidence (test and production path) | missing tests (scenario → expected outcome) |
|---|---|---|---|
| happy path end to end (client intent → server route → durable state/PG → reply) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/srx1_writing.rs:43 invokes the composed mail owner and reads transformed paper, text and audit. crates/gameplay/dispatch/src/gameplay_transport/mail_text.rs:137 commits the rewrite. | Submit write command 124 over connection with a live handle → TextWritten and read-back of new text/definition. |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/srx1_writing.rs:47 and :62 assert NotWritable and TooLong through crates/gameplay/dispatch/src/gameplay_transport/mail_text.rs:158. | Exhaust write window, submit malformed or stale handle, write while trading or control-lost → Exhausted or Rejected and unchanged text revision. |
| hard cases (reconnect, duplicate intent, lost ack, once-only effects, generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/srx1_writing.rs:44 repeats command and checks one audit through crates/gameplay/dispatch/src/gameplay_transport/mail_text.rs:24. | Lost reply after commit and reconnect with retired handle → TextWritten from receipt, one transform. Generation changes while SQL blocked → old request cannot overwrite. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/srx1_writing.rs:49 and :104 pin paper transitions 2818→2834 and 8747→8748, :81 pins reusable book behavior through mail owner. | Reference exact byte limits with multibyte boundary and donor item profile matrix → accepted at limit and proper read-only transform. |
| client side (feature test, wire-recorded fixture) | PARTIAL | apps/client/src/features/0115-mail/tests/e2e_i04.rs:96 invokes production command and reducer with optional captured payloads from :26. Default input uses literal bytes. | Run capture/replay through native editor with real command envelope → pending clears and saved text survives refresh. |

Gap size: M. Owner `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`.

### I05 Czasowe przedmioty, ładunki i transformacje

| aspect | status | evidence (test and production path) | missing tests (scenario → expected outcome) |
|---|---|---|---|
| happy path end to end (client intent → server route → durable state/PG → reply) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/timed_item/duration.rs:47 moves equipment over wire then calls real tick and asserts PG pause/resume/expiry. crates/gameplay/durability/src/durability/gap_sv2_decay_tests.rs:243 checks ordinary chain schedules and terminal custody via durable drain at :348. | Cast ordinary decaying item through connection → grant reply, all timed forms and final visible state after reload. |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/timed_item/duration.rs:259 checks stale/rejected repair revisions and no extra write through timed command exchange. | Unavailable target, wrong custody, dead actor, lost lane and insufficient repair funds → correct refusal, no timer or purse mutation. |
| hard cases (reconnect, duplicate intent, lost ack, once-only effects, generation fence) | PARTIAL | crates/gameplay/durability/src/durability/gap_sv2_decay_tests.rs:300 checks Depot pauses and catch-up with exactly two receipts, :404 covers scope takeover through temporal drain. | Lose active-duration transition while reconnecting → one expiry write and no timer reset or stale-session mutation. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/durability/src/durability/gap_sv2_decay_tests.rs:420 pins energy field plan at 100000 ms, :438 pins two spice stages in the planner. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/timed_item/duration.rs:131 checks actual expiry storage. | Drive exact reference stage deadlines before/at expiry via production clock → correct form and custody at each boundary. |
| client side (feature test, wire-recorded fixture) | PARTIAL | apps/client/src/features/0039-timed-item/tests/play.rs:117 reaches PlayLink panel, command and result handling, including disconnect/reset. | Replay recorded automatic expiry/shape change and repair replies → inventory state and timer panel converge after reconnect. |

Gap size: M. Owner `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`.

### I06 Rozkład zwłok i pozostałego łupu

| aspect | status | evidence (test and production path) | missing tests (scenario → expected outcome) |
|---|---|---|---|
| happy path end to end (client intent → server route → durable state/PG → reply) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/corpse_decay.rs:7 drives kill and real timed owner. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/corpse_decay_fixtures.rs:219 verifies PG retirement of nested loot, ordinary ground preserved and corpse removed from runtime via crates/gameplay/dispatch/src/gameplay_transport/corpse_decay.rs:84. | Connected observer with corpse open when deadline arrives → final map and container deltas plus empty durable corpse custody. |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/corpse_decay_fixtures.rs:152 asserts young corpse is retained by actual item clock. | Scope ownership changes mid-batch, read/retire unavailable or deadline revalidated as future → leave corpse and contents intact for next valid sweep. |
| hard cases (reconnect, duplicate intent, lost ack, once-only effects, generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/corpse_decay.rs:12 drives missed runtime publication, with crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/corpse_decay_fixtures.rs:196 and :258 checking projection reconciliation and no double retirement. | Concurrent loot at expiry and scope handoff → exactly one legal destination per item and no duplicate retirement. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/corpse_decay_fixtures.rs:173 observes a real timed change to 3996 before retirement, :409 asserts first transform schedule for the fixture. | Drive reference species with different decay chains → stage keys and exact lifetimes at deadline boundaries. |
| client side (feature test, wire-recorded fixture) | NONE | — | Replay recorded corpse retirement while container is visible → rows and map corpse vanish, unrelated ground stays. |

Gap size: M. Owner `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`.

### I07 Quick loot, filtry, kategorie i kołczan

| aspect | status | evidence (test and production path) | missing tests (scenario → expected outcome) |
|---|---|---|---|
| happy path end to end (client intent → server route → durable state/PG → reply) | FULL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/quick_loot.rs:750 sends assignments and loot through wire_requests, asserts reply and PG nested quantities through crates/gameplay/dispatch/src/gameplay_transport/quick_loot.rs:94. :893 exercises destination management and quiver equip. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/quick_loot.rs:623 tests far and no-rights outcomes, :720 checks pouch weight rejection, :878 checks full filter bound through same owner. | Malformed managed assignment, stale destination identity and lost authorized recipient during planning → precise rejection or configured fallback and conserved custody. |
| hard cases (reconnect, duplicate intent, lost ack, once-only effects, generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/quick_loot.rs:903 closes connection before ack, verifies one durable receipt, resume and once-only transfer at :955 and :994. :828 exercises owner fence. | Interrupt a managed filter write before commit and reconnect → either original result or unchanged prior configuration, never partial changes. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/quick_loot.rs:499 asserts selected-stack and rights behavior with PG sibling conservation. :720 checks pouch weight in route. | Reference category priority including quiver, gold, filter and fallback conflict → exactly expected destinations and skipped order. |
| client side (feature test, wire-recorded fixture) | PARTIAL | apps/client/src/features/0098-quick-loot/tests/play.rs:105 sends real destination controls, :246 drives loot notice reducer once per result. | Recorded partial loot and replay after reconnect → same per-item outcomes, one notice and current destination settings. |

Gap size: M. Owner `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`.

### I08 Losowe nagrody Primal Bag

| aspect | status | evidence (test and production path) | missing tests (scenario → expected outcome) |
|---|---|---|---|
| happy path end to end (client intent → server route → durable state/PG → reply) | FULL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/reward_bag.rs:24 forces Primal quiver result. :299 drives encoded USE and asserts source retired, output persisted and receipt recipe via crates/gameplay/dispatch/src/gameplay_transport/reward_bag_use.rs:98. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/reward_bag.rs:283 and :351 assert stale fence rejection and capacity refusal with bag preserved through the reward owner. | Use stale or wrong instance, attempt during trade/death and exceed weight independent of slots → matching refusal and unchanged bag/loot. |
| hard cases (reconnect, duplicate intent, lost ack, once-only effects, generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/reward_bag.rs:362 reinitializes owner and recovers committed and refused outcomes, verifies output count and empty quiver via reward owner. | Drop accepted reply and resume actual connection after bag handle retires → original reward result, exactly one mint. Race generation takeover during write → old session cannot consume. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/reward_bag_use.rs:285 tests the planner's 14 rewards and total 54000, crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/reward_bag.rs:24 asserts one forced donor quiver outcome end to end. | Drive each donor weighted cut-point on both sides through USE → exact reward, count and empty container where applicable. |
| client side (feature test, wire-recorded fixture) | NONE | — | Replay recorded Primal Bag use and inventory delta → bag disappears, quiver appears empty, result displays once. |

Gap size: M. Owner `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`.
