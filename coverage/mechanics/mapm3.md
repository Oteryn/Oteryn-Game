# Mechanics test coverage mapm3

| id | happy | refusals | hard | parity | client | gap size |
|---|---|---|---|---|---|---|
| M11b | PARTIAL | NONE | PARTIAL | PARTIAL | NONE | M |
| ADD-0012 | PARTIAL | NONE | PARTIAL | NONE | PARTIAL | L |
| ADD-0146 | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| I01 | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| I03 | PARTIAL | PARTIAL | NONE | PARTIAL | PARTIAL | M |
| I04 | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| I05 | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| I06 | PARTIAL | PARTIAL | PARTIAL | PARTIAL | NONE | M |
| I07 | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| I08 | FULL | PARTIAL | PARTIAL | PARTIAL | NONE | M |
| I09 | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| I10 | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | L |
| I11 | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| I12 | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| I13 | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | L |
| I14 | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | L |
| I15 | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| I16 | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| I17a | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| I17b | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| I17c | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| I17d | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| I18a | FULL | PARTIAL | NONE | PARTIAL | PARTIAL | M |
| I18b | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| I18c | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |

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
| hard cases (reconnect, duplicate intent, lost ack, once-only effects, generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/e2e_eqp_item_continuity.rs:22 drives command 9 unequip. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/e2e_eqp_cases.rs:342 asserts exact reply on signed successor and unchanged durable custody through item move. | Lose equip/drop ack during disconnect → original receipt with one transfer. Stale generation attempts unequip after relog → no write. |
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

### I09 Obracanie mebli

| aspect | status | evidence (test and production path) | missing tests (scenario → expected outcome) |
|---|---|---|---|
| happy path end to end (client intent → server route → durable state/PG → reply) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/item_transform_dispatch_tests.rs:164 drives wire and real BundleFacts via a test authority, asserts definition and map projection. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/item_rotate.rs:123 calls durable rotate owner and checks PG custody at :186. | Send native Rotate against carried and ground instances → reply plus same instance/custody with next appearance in PG and client delta. |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/item_rotate.rs:142 and :156 assert TooFar, StaleState and NotPossible through rotate_channel_item. | Wire requests with malformed target, inaccessible or revoked view, unselected capability, and denied house rotate → typed rejection, no revision bump. |
| hard cases (reconnect, duplicate intent, lost ack, once-only effects, generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/item_rotate.rs:144 replays and :150 checks generation-aware read plus two receipts for two actual rotations. | Lose reply after commit and reconnect → matching receipt and one rotation. Interrupt before commit while another session takes over → no partial orientation. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/item_transform_dispatch_tests.rs:191 pins chair successor 2359 and map revision via BundleFacts. | Reference complete chair, mirror and headboard cycles → exact variant order and return to start. |
| client side (feature test, wire-recorded fixture) | PARTIAL | crates/session/src/tests/e2e_i09_tests.rs:38 can replay captured predecessor and delta. :187 checks production state application, appearance and atomic malformed rejection. | Native rotate action plus recorded reply and delta → pending clears and final sprite updates exactly once. |

Gap size: M. Owner `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`.

### I10 Pakowanie, zestawy, niszczenie i płyny

| aspect | status | evidence (test and production path) | missing tests (scenario → expected outcome) |
|---|---|---|---|
| happy path end to end (client intent → server route → durable state/PG → reply) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/house_wrap.rs:46 drives house wrap roundtrip via serve_admitted at :1201 and asserts custody. crates/gameplay/dispatch/src/gameplay_transport/item_use/item_use_postgres_tests.rs:1152 asserts fluid spill and persisted transition through item use owner. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/b1t_house_destroy_wire.rs:132 asserts destroy wire outcome and PG retirement at :183 through map USE. | Wire ordinary kit use, non-house destruction and fluid spill → exact placed/retired items, quantity and reply. |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/house_wrap.rs:393 asserts NotInHouse. crates/gameplay/dispatch/src/gameplay_transport/item_use/item_use_postgres_tests.rs:1168 refuses full-vessel pours preserving both fluids. crates/gameplay/dispatch/src/gameplay_transport/connection/routing/use_item.rs:516 routes map destroy. | Wrong kit position, ACL loss, occupied target, unbreakable target, wrong tool, empty source and unreachable pour → exact refusal with no resource loss. |
| hard cases (reconnect, duplicate intent, lost ack, once-only effects, generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/house_wrap.rs:1071 and :1115 verify lost ack and real resume with preserved custody. crates/gameplay/dispatch/src/gameplay_transport/item_use/item_use_postgres_tests.rs:1117 checks repeat fluid-use receipt. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/b1t_house_destroy_wire.rs:149 checks House destroy replay on resume and one durable retirement. | Drop ack for kit placement and spill, then reconnect → one placement/spill each. Change generation during destroy → old intent cannot retire target. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/item_use/item_use_postgres_tests.rs:1157 pins accepted full-vessel divergence from Crystal through PG outcome. | Reference kit transforms, destruction residues and ground splash subtype/order → expected definition and timer sequence. |
| client side (feature test, wire-recorded fixture) | PARTIAL | apps/client/src/features/0207-house-furniture-wrap/tests/e2e_i10.rs:50 uses production reducer and :153 checks wrap/unwrap with optional captured refusals. | Replay recorded destroy and fluid-use result/deltas through native targeted use → correct feedback and updated target. |

Gap size: L. Owner `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`.

### I11 Gotowanie, pieczenie i przetwarzanie

| aspect | status | evidence (test and production path) | missing tests (scenario → expected outcome) |
|---|---|---|---|
| happy path end to end (client intent → server route → durable state/PG → reply) | FULL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/item_craft.rs:303 asserts oven wire result and PG craft record, :345–:363 checks consumption/output. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/item_craft_carried_fluid.rs:509 verifies milk/water dough and returned vessel via crates/gameplay/dispatch/src/gameplay_transport/item_craft.rs:86. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/item_craft.rs:416 asserts NothingToUse, NoRoom and StaleState, crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/item_craft_carried_fluid.rs:531 checks empty vessel conservation. | Use station across floor, trade-locked ingredient, wrong order/foreign target and changed content → exact refusal and no recipe record. |
| hard cases (reconnect, duplicate intent, lost ack, once-only effects, generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/item_craft.rs:383 checks restarted replay and single record, :325 checks no extra achievement. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/item_craft_carried_fluid.rs:567 verifies output and vessels are minted once. | Lose bake reply then reconnect → same outcome and one achievement increment. Change generation while write is blocked → ingredients preserved. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/item_craft_crystal_parity_tests.rs:88 tests station planner, :156 tests carried recipes. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/item_craft_carried_fluid.rs:518 pins actual donor output IDs for water and milk. | Run mill, cookie tray and chocolate/garlic recipes through use route → donor item IDs, quantities and output ordering. |
| client side (feature test, wire-recorded fixture) | PARTIAL | crates/session/src/tests/e2e_i11.rs:14 accepts captured inventory payloads and :72 checks session inventory projection and malformed rejection. | Recorded station-use reply with crafted output delta → actual targeted-use UI clears pending and renders output. |

Gap size: M. Owner `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`.

### I12 Rafinacja błyszczących kamieni

| aspect | status | evidence (test and production path) | missing tests (scenario → expected outcome) |
|---|---|---|---|
| happy path end to end (client intent → server route → durable state/PG → reply) | FULL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/mining.rs:230 drives wire through crates/gameplay/dispatch/src/gameplay_transport/mining/mod.rs:76 and asserts success, PG count and Petrologist award at :306. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/mining.rs:210 asserts Full with no refinement, :247 includes NothingToUse, :359 conflict rejection and :401 checks capability gate. | Missing backpack, forged operand, dead/control-lost actor or storage unavailable → StaleState, NothingToUse or Rejected as appropriate with intact stone/tool. |
| hard cases (reconnect, duplicate intent, lost ack, once-only effects, generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/mining.rs:271 resumes lost acknowledgement via real route, checks one receipt/reward and single stone/tool debit, :367 tests stale generation at owner. | Supersede generation while write is blocked and retry with new session → only current generation can refine, with one credit. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/mining.rs:286 pins one Petrologist increment and matching stone/tool unit debit through production. Reference random thresholds remain unverified. | Run donor roll boundaries and second output case through USE → exact selected output and unit costs. |
| client side (feature test, wire-recorded fixture) | PARTIAL | crates/session/src/tests/e2e_i12.rs:8 drives session replay and :57 validates inventory render model and malformed rejection. | Replay recorded targeted action reply and inventory delta into native feature → refined item shown and pending clears. |

Gap size: M. Owner `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`.

### I13 Otwieranie losowych worków nagród

| aspect | status | evidence (test and production path) | missing tests (scenario → expected outcome) |
|---|---|---|---|
| happy path end to end (client intent → server route → durable state/PG → reply) | FULL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/reward_bag.rs:14, :29 and :46 drive named bag/box cases, :299 asserts USE result, PG source retirement and minted outputs via crates/gameplay/dispatch/src/gameplay_transport/reward_bag_use.rs:119. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/reward_bag.rs:283 and :351 assert stale generation and capacity failures with source bag conserved. | Targeted instead of plain use, ground versus carried restrictions by bag family, trade/death gate, stale handle and insufficient weight headroom → exact refusal and zero mint. |
| hard cases (reconnect, duplicate intent, lost ack, once-only effects, generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/reward_bag.rs:362 replays after owner restart, preserving single craft record and reward count. | Lose reply and reconnect after rare reward mint → original result and one mint. Interrupt multi-output commit or replace generation → all-or-nothing inventory and receipts. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/reward_bag.rs:34 pins selected surprise quantities and :377 verifies forced output through route. Anniversary and present cases provide sampled outcomes. | Compare donor weighted endpoints and nested/ground reward placement per family → exact count and placement sequence. |
| client side (feature test, wire-recorded fixture) | PARTIAL | crates/session/src/features/0004-item-view-move/tests/e2e_i13.rs:46 loads captures when available, constructs fallback inventory payloads, then asserts real Session delta at :108. | Capture actual reward bag USE reply and admit/delta pair → native interaction settles once with exact reward and no consumed bag. |

Gap size: L. Owner `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`.

### I14 Mikstury, specjalne jedzenie, casks/kegs

| aspect | status | evidence (test and production path) | missing tests (scenario → expected outcome) |
|---|---|---|---|
| happy path end to end (client intent → server route → durable state/PG → reply) | FULL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/crystal_consumables.rs:3 runs the potion/food wire path with accepted outcomes and PG consumption in crates/gameplay/dispatch/src/gameplay_transport/item_use/item_use_postgres_tests.rs:594. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/item_craft_carried_fluid.rs:380 verifies charged flask fills and PG debit through crates/gameplay/dispatch/src/gameplay_transport/item_craft/dispenser.rs:29. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/item_craft_carried_fluid.rs:372 asserts NoRoom before charge, :413 denies dispenser use without a matching flask. | Potion at wrong vocation/level, cooldown, invalid target, food limit, exhausted dispenser, insufficient weight and stale custody → correct typed refusal with vitals, charges and ingredients unchanged. |
| hard cases (reconnect, duplicate intent, lost ack, once-only effects, generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/house_wrap.rs:1461 asserts resume recovers dispenser commit exactly once and conserves flasks. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/item_craft_carried_fluid.rs:503 exercises owner restart using the original intent. | Lose ack for special food or potion under generation change → one effect, consumption, flask return and achievement. Competing last-charge requests → only one fill. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/item_use/item_use_postgres_tests.rs:1333 exercises current mana potion variants. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/item_craft_carried_fluid.rs:384 pins 500/1000 dispenser charge accounting. | Drive reference potion range endpoints and special food multi-effect order with deterministic rolls → exact vitals, condition duration and empty-container behavior. |
| client side (feature test, wire-recorded fixture) | PARTIAL | crates/session/src/tests/e2e_i14.rs:11 applies inventory payload and :82 checks consumption followed by atomic malformed rejection. | Replay recorded potion vitals, flask return and cask charge deltas through native use UI → all panels agree after reconnect. |

Gap size: L. Owner `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`.

### I15 Energy Ring: tarcza many 2:1

| aspect | status | evidence (test and production path) | missing tests (scenario → expected outcome) |
|---|---|---|---|
| happy path end to end (client intent → server route → durable state/PG → reply) | FULL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/energy_ring.rs:191 sends item move via serve_admitted (:382), asserts active definition 3088, real damage result and PG expiry at :265 through equipment and timed owner. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/energy_ring.rs:186 proves carried ring cannot shield, :242 tests the wrong-slot effect predicate. | Attempt actual wrong-slot equip, occupied ring slot, stale handle or incompatible actor → correct item move refusal with no shield or timer start. |
| hard cases (reconnect, duplicate intent, lost ack, once-only effects, generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/e2e_eqp_item_continuity.rs:17 runs real ring restart. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/e2e_eqp_cases.rs:224 checks wire reply and :292 asserts durable receipt before restarting. | Lose ring equip or expiry publication ack then resume → one debit/retirement and one active-time interval. Stale equip after generation takeover → no shield. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/energy_ring.rs:243 verifies 5 damage costs 10 mana on real hit, :246 checks 10-minute equipped budget. crates/gameplay/spell/src/spell/actor_conditions/energy_ring_tests.rs:24 and :38 test combat staging overflow and spell-shield precedence. | Drive odd and insufficient mana, spell-shield precedence and bypass damage through real combat route → exact HP/MP and effect ordering. |
| client side (feature test, wire-recorded fixture) | PARTIAL | crates/session/src/tests/e2e_i15.rs:11 feeds vitals into production session and checks HP unchanged and mana debit at :54. | Replay recorded ring equip/expiry inventory and damage packets through native HUD → visible ring and vitals converge. |

Gap size: M. Owner `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`.

### I16 Inspekcja przedmiotów, wagi i imbuementów

| aspect | status | evidence (test and production path) | missing tests (scenario → expected outcome) |
|---|---|---|---|
| happy path end to end (client intent → server route → durable state/PG → reply) | FULL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/inspection.rs:5 invokes crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/inspection_fixtures.rs:25 using PG-backed connection. :78 sends item, catalogue and player requests and :103 asserts decoded reply via crates/gameplay/dispatch/src/gameplay_transport/connection/routing/inspection.rs:23. Item inspections read current state. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/inspection_fixtures.rs:98 asserts unselected capability, invisible player (3) and missing trade (2) at the wire. | Malformed request, exhausted look budget, stale handle, permission denied and expired trade offer → proper refusal without item or player details. |
| hard cases (reconnect, duplicate intent, lost ack, once-only effects, generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/inspection_holder_fixtures.rs:94 parks inspection on holder contention and :130 asserts both real owner reads complete. | Revoke permission or replace session during blocked item/player inspection → old reply never discloses private data. Lost grant ack and reconnect → durable permission state settles once. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/inspection_fixtures.rs:109 checks Weight/Total Weight presence via wire. crates/gameplay/dispatch/src/gameplay_transport/inspection.rs:1608 pins renderer formatting only. | Inspect loaded container, equipped imbuements and counted stack from reference fixture → exact total weight, attributes, levels and display order. |
| client side (feature test, wire-recorded fixture) | PARTIAL | crates/client-ui/src/features/0132-inspection/tests/e2e_i16.rs:10 calls production inspection reducer and asserts panel result. apps/client/src/features/0132-inspection/tests/play.rs:44 checks out-of-order results don't replace newer selection. | Feed recorded exact-instance weight/imbuement and permission replies into native panel → correct details and revocation behavior. |

Gap size: M. Owner `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`.

### I17a Skrót: zakładanie przedmiotu z plecaka

| aspect | status | evidence (test and production path) | missing tests (scenario → expected outcome) |
|---|---|---|---|
| happy path end to end (client intent → server route → durable state/PG → reply) | FULL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/hotkey_equip_fixtures.rs:312 runs real server and :420 asserts wire Moved via crates/gameplay/dispatch/src/gameplay_transport/connection/routing/hotkey_equip.rs:64. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/client_e2e/hotkey_equip.rs:80 asserts equipped item projection and PG transfer. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/hotkey_equip_fixtures.rs:392 asserts fear/foreign refusal and no PG mutations, :410 checks invalid definition payload. | Unnegotiated tier extension, no eligible carried copy, incompatible slot, no view and stale generation → exact refusal with no receipt. |
| hard cases (reconnect, duplicate intent, lost ack, once-only effects, generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/a1h_hotkey_equipment_checkpoint.rs:4 drives lost ack, crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/a1h_hotkey_equipment_checkpoint_fixtures.rs:150 asserts real resume, one equipped copy and receipt. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/hotkey_equip_fixtures.rs:539 checks duplicate does not toggle it back. | Change generation during a waiting equip before COMMIT → old connection cannot consume or equip the item. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/hotkey_equip_fixtures.rs:528 pins earliest started copy selection through dispatch. | Reference multiple copies with same tier/timer and deep carried order → exact selected instance across equip sources. |
| client side (feature test, wire-recorded fixture) | PARTIAL | apps/client/src/features/0179-hotkey-equip/tests/play.rs:14 sends 348 from actual binding, gates repeats and handles refusal. | Replay recorded Moved and inventory delta into native hotkey feature → equipped item visible and key unblocked. |

Gap size: M. Owner `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`.

### I17b Skrót: zdejmowanie do kontenera

| aspect | status | evidence (test and production path) | missing tests (scenario → expected outcome) |
|---|---|---|---|
| happy path end to end (client intent → server route → durable state/PG → reply) | FULL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/hotkey_equip_fixtures.rs:551 asserts fresh toggle unequips, PG worn count becomes zero and managed target gets exactly one item through crates/gameplay/dispatch/src/gameplay_transport/connection/routing/hotkey_equip.rs:64. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/hotkey_equip_fixtures.rs:392 exercises shared fear refusal with no receipt. | Toggle worn item with full main/managed bag or revoked destination → NoRoom or valid configured fallback and exact custody. |
| hard cases (reconnect, duplicate intent, lost ack, once-only effects, generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/hotkey_equip_fixtures.rs:568 replays unequip over wire, keeps equipped count zero and leaves one destination entry. | Lose unequip ack, reconnect with changed destination handles → original reply with no retoggle. Change generation while unequip waits → stale write rejected. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/hotkey_equip_fixtures.rs:551 pins worn toggle and managed destination in production. | Compare donor toggle with spare copies and blocked main/managed destination → expected selected item and return location. |
| client side (feature test, wire-recorded fixture) | PARTIAL | apps/client/src/features/0179-hotkey-equip/tests/play.rs:45 checks toggle sends same command shape and displays typed refusal. | Replay recorded toggle plus destination delta → ring/weapon slot empties and target container gets one item. |

Gap size: M. Owner `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`.

### I17c Skrót: zamiana broni, tarczy i amunicji

| aspect | status | evidence (test and production path) | missing tests (scenario → expected outcome) |
|---|---|---|---|
| happy path end to end (client intent → server route → durable state/PG → reply) | FULL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/hotkey_swap.rs:6, :16, :26 and :46 drive swaps. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/hotkey_equip_fixtures.rs:333 asserts wire outcomes and :655 asserts both hands/backpack and quiver PG state via crates/gameplay/dispatch/src/gameplay_transport/connection/routing/hotkey_equip.rs:64. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/hotkey_equip_fixtures.rs:333 checks full bag/full quiver NoRoom and absent quiver SlotMismatch. :649 checks no placement/revision/receipt change. | Move selected weapon or quiver between queue and execution, or submit mismatched tier → stale/slot refusal and intact original gear. |
| hard cases (reconnect, duplicate intent, lost ack, once-only effects, generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/hotkey_equip_fixtures.rs:344 replays wire, :625 recovers from restarted owner and checks one receipt with exact displaced edges. | Drop ack after both-hand swap or ammo merge → exact result on reconnect and one transfer. Supersede generation mid-swap → no partial hand or ammo changes. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/hotkey_equip_fixtures.rs:655 pins right/left replacement and quiver destination through production. | Reference ammo merge with partial and full stacks and deterministic displaced-slot order → exact placement and quantity. |
| client side (feature test, wire-recorded fixture) | PARTIAL | apps/client/src/features/0179-hotkey-equip/tests/play.rs:14 verifies shared hotkey input/result path. | Replay recorded two-hand and quiver deltas → native equipment clears displaced slots and shows correct ammo count. |

Gap size: M. Owner `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`.

### I17d Skrót: opóźnienia biżuterii i blokady

| aspect | status | evidence (test and production path) | missing tests (scenario → expected outcome) |
|---|---|---|---|
| happy path end to end (client intent → server route → durable state/PG → reply) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/hotkey_equip_coalescing.rs:5 drives ordinary burst. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/hotkey_equip_fixtures.rs:457 asserts ordered replies and :491 checks PG receipts via crates/gameplay/dispatch/src/gameplay_transport/connection/serve/hotkey_equip.rs:35. | Send ring and necklace actions at independent deadlines → typed replies and durable equips only at legal times. |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/hotkey_equip_fixtures.rs:457 verifies coalesced presses rejected and :503 verifies no receipts. :392 checks fear via route. | Press same jewelry inside its timer, then equip while dead or spell commit pending → rejected and no clock or custody advance. |
| hard cases (reconnect, duplicate intent, lost ack, once-only effects, generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/hotkey_equip_fixtures.rs:509 verifies duplicate final command with exactly three receipts. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/a1h_hotkey_equipment_checkpoint_fixtures.rs:131 tests lost ack and bounded clock checkpoint for hotkey equip. | Disconnect with coalesced action pending or replace generation while waiting → only an authorized action can settle and replay never restarts the delay. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/hotkey_equip_fixtures.rs:480 uses 201 ms for real ordinary release. crates/gameplay/dispatch/src/gameplay_transport/hotkey_equip.rs:741 tests exact 199/200 ms boundary and independent clocks at the gate only. | Drive ordinary and both jewelry boundaries via real hotkey at 199/200 ms → exact independent readiness and refusal order. |
| client side (feature test, wire-recorded fixture) | PARTIAL | apps/client/src/features/0179-hotkey-equip/tests/play.rs:34 checks pending input suppression and :58 checks typed refusal through the feature. | Replay recorded burst and cooldown refusals → order retained, pending clears and equipped state reflects only committed input. |

Gap size: M. Owner `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`.

### I18a Browse field: przegląd pola i podejście

| aspect | status | evidence (test and production path) | missing tests (scenario → expected outcome) |
|---|---|---|---|
| happy path end to end (client intent → server route → durable state/PG → reply) | FULL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/browse_field/wire.rs:43 serves real connection and :201 verifies distant open walks and replies with target view. :182 verifies PG-backed 31-entry browse without writes via crates/gameplay/dispatch/src/gameplay_transport/connection/routing/browse_field.rs:43. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/browse_field/wire.rs:206 checks other floor and no path TooFar. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/browse_field/fixture.rs:142 checks owner fence at read. | Malformed browse, absent capability/view, exhausted command budget, invalid page and revoked observer → exact rejection with no virtual view mutation. |
| hard cases (reconnect, duplicate intent, lost ack, once-only effects, generation fence) | NONE | — | Disconnect en route or lose Opened ack → resume yields a single fresh authorized view or clean rejection. Replace generation before read completes → no stale view. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/browse_field/wire.rs:182 pins 30-row paging and no persistence through production. :201 pins approach behavior. | Reference mixed tile stack → exact browse order and exclusions, and expected one-tile approach boundary. |
| client side (feature test, wire-recorded fixture) | PARTIAL | apps/client/src/features/0230-browse-field/tests/play.rs:81 drives native open/seek commands and typed outcomes. | Replay recorded autowalk/open/seek result and page deltas → exactly the selected tile and page display. |

Gap size: M. Owner `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`.

### I18b Browse field: przenoszenie przedmiotów

| aspect | status | evidence (test and production path) | missing tests (scenario → expected outcome) |
|---|---|---|---|
| happy path end to end (client intent → server route → durable state/PG → reply) | FULL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/browse_field/wire.rs:91 and :104 send real command 9 drop/pickup, assert PG ground/main/nested custody, receipts and page updates via crates/gameplay/dispatch/src/gameplay_transport/connection/routing/item_move.rs. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/browse_field/wire.rs:115 asserts direct move to virtual view NotSupported with unchanged custody and receipt count. | Pick stale or out-of-reach item, exceed capacity or submit unsupported counted move → typed refusal and original tile quantity. |
| hard cases (reconnect, duplicate intent, lost ack, once-only effects, generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/browse_field/wire.rs:218 sends original move with stale handles through restarted connection and verifies identical PG custody and receipts. | Drop pickup reply before delivery and perform real resume → original result and one move. Transfer generation while blocked → no stale pickup. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/browse_field/wire.rs:104 pins pickup to selected carried container and :115 pins virtual destination refusal via production. | Reference partial stack move with identical adjacent entries → proper stack selected, exact remainder and page ordering. |
| client side (feature test, wire-recorded fixture) | PARTIAL | apps/client/src/features/0230-browse-field/tests/play.rs:132 asserts native move uses session item command and typed outcome handling. | Replay recorded partial pickup and page delta → source quantity and target container update together. |

Gap size: M. Owner `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`.

### I18c Browse field: poziom wyżej z kontenera

| aspect | status | evidence (test and production path) | missing tests (scenario → expected outcome) |
|---|---|---|---|
| happy path end to end (client intent → server route → durable state/PG → reply) | FULL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/browse_field/wire.rs:133 drives ground container Open then Up through real connection. :156 asserts same view ID returns to field with exact handle and no navigation receipt via crates/gameplay/dispatch/src/gameplay_transport/container_view.rs:468. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/container_view/browse_tests.rs:412 asserts Stale when Up targets the virtual root using production planner. | Closed view, legacy capability, missing parent and moved/out-of-range container → wire Stale or view close as appropriate, with unrelated views preserved. |
| hard cases (reconnect, duplicate intent, lost ack, once-only effects, generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/browse_field/wire.rs:173 moves out of range, closes both field views and asserts navigation wrote no receipt. | Lose Up reply or reconnect during observation → no duplicate window or revived stale parent. Relog with reused view ID → no old target leak. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/browse_field/wire.rs:157 asserts Crystal parallel view IDs, original view retained, same tile and page zero. | Start with scrolled source field and nested ground container → Up preserves original page and resets the replaced view to first page in pinned order. |
| client side (feature test, wire-recorded fixture) | PARTIAL | apps/client/src/features/0230-browse-field/tests/play.rs:28 verifies the actual client Up request retains view ID, :185 checks native command selection. | Replay recorded Up with both view deltas → the replaced window shows the field and original window retains its page. |

Gap size: M. Owner `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`.
