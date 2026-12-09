| id | happy | refusals | hard | parity | client | gap size |
|---|---|---|---|---|---|---|
| P03 | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | L |
| P05 | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| P06 | FULL | PARTIAL | PARTIAL | NONE | PARTIAL | M |
| P07 | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| P08 | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | L |
| P09 | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| P10 | PARTIAL | PARTIAL | NONE | PARTIAL | NONE | M |
| P11 | PARTIAL | PARTIAL | PARTIAL | PARTIAL | FULL | L |
| P12a | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| P12b | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| P12c | FULL | PARTIAL | NONE | PARTIAL | PARTIAL | M |
| P13 | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| P14 | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| P15 | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| P16 | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | L |
| P20 | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | L |
| P22a | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| P22b | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| P22c | FULL | PARTIAL | PARTIAL | NONE | PARTIAL | M |
| P22d | FULL | PARTIAL | PARTIAL | NONE | PARTIAL | M |
| S16a | PARTIAL | PARTIAL | PARTIAL | NONE | PARTIAL | L |
| S16b | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | L |
| S16c | PARTIAL | PARTIAL | PARTIAL | PARTIAL | NONE | M |
| W08 | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | L |
| ADD-0031 | PARTIAL | PARTIAL | PARTIAL | NONE | PARTIAL | L |

Coverage mapped at `16fe2d513bddc44394352cf46b08283604893f45`. Assessments are from source inspection. Client fixtures that encode or inject replies cover the feature slice. Parity is partial when production assertions pin only selected reference values or ordering. Gap sizes estimate individual scenarios, including cases grouped into a single table-driven test.

### P03 Prey: wybór i premie

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/prey.rs:194` sends select through `crates/gameplay/dispatch/src/gameplay_transport/connection/routing/prey.rs:13` and `crates/gameplay/dispatch/src/gameplay_transport/prey.rs:98`, asserts decoded selection and PG fee/timer at `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/prey.rs:251` and `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/prey.rs:306`. | Select each bonus and fight its creature -> damage, mitigation, XP or loot change on the matching kill and never on a different race. |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/prey.rs:194`, `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/prey.rs:221`, `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/prey.rs:459` and `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/prey.rs:530` assert locked slot, unaffordable rerolls and missing capability through `crates/gameplay/dispatch/src/gameplay_transport/prey.rs:75`. | Malformed payload, out-of-range selection, unavailable kill drain, unavailable lane, failed timer flush and unavailable PG -> correct reject or unavailable result and unchanged slot/fee. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/prey.rs:485` reinitializes admission, verifies immutable selection replay and stale/mismatched rejection at `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/prey.rs:497` and `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/prey.rs:510` through `crates/gameplay/dispatch/src/gameplay_transport/prey.rs:96`. | Drop paid reroll ack during commit and reconnect -> one fee, original reply and remaining hunting time restored. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/prey.rs:200` pins 7200 s and grade bounds and `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/prey.rs:319` pins level × 200 on `crates/gameplay/dispatch/src/gameplay_transport/prey.rs:98`. | Reference vectors for damage, defense, XP and loot chance at grade boundaries -> exact rounding and modifier order in live combat. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0140-prey/tests/play.rs:300` drives the session feature through real codecs and applies the resulting selection. | Replay a captured server expiry/refusal frame -> timer and displayed quote update without optimistic mutation. |

Gap size: L · `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### P05 Talizman łowcy nagród

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/task_board/scenarios.rs:771` sends BuyTalisman and checks reply, coin burn and Inbox grant via `crates/gameplay/dispatch/src/gameplay_transport/task_board.rs:273`. | Equip the just-minted talisman and kill an eligible bounty -> durable bounty credit and advertised bonus, with no bonus when unequipped. |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/task_board/scenarios.rs:656` and `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/task_board/scenarios.rs:812` assert refusal 4 through `crates/gameplay/dispatch/src/gameplay_transport/task_board.rs:273`. | Malformed upgrade path, maxed path and insufficient points -> correct refusal with no points or item mutation. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/task_board/scenarios.rs:702` injects a receipt failure and checks rollback. `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/task_board/scenarios.rs:803` asserts byte replay with unchanged audit through `crates/gameplay/dispatch/src/gameplay_transport/task_board.rs:273`. | Reconnect after committed purchase with ack dropped -> same grant and one fee. Superseded lease -> no upgrade or charge. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/task_board/scenarios.rs:784` asserts 5000 gold and source item 51978 through `crates/gameplay/dispatch/src/gameplay_transport/task_board.rs:273`. | Pin donor upgrade costs and damage/leech/elite modifier ordering at rank boundaries -> exact observed combat and progression deltas. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0072-task-board/tests/play.rs:235` encodes BuyTalisman and applies refusal to the live panel. | Captured purchase and upgrade success -> correct balance, next cost and all path ranks. |

Gap size: M · `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### P06 Koło rozwoju

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | FULL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/wheel_allocation.rs:712` sends Save via `crates/gameplay/dispatch/src/gameplay_transport/connection/routing/wheel_allocation.rs:13`, asserts reply and applied vitals at `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/wheel_allocation.rs:801`, then reloads and resets at `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/wheel_allocation.rs:970` and `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/wheel_allocation.rs:987`. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/wheel_allocation.rs:719`, `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/wheel_allocation.rs:830` and `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/wheel_allocation.rs:864` assert stale fence, stale revision and free-account rejection through `crates/gameplay/dispatch/src/gameplay_transport/wheel_allocation.rs:238`. | Malformed operation and total over earned budget -> rejection without a change to points, vitals or receipts. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/wheel_allocation.rs:810` repeats Save without stacking effects, `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/wheel_allocation.rs:724` fences stale lease and `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/wheel_allocation.rs:970` checks reload through `crates/gameplay/dispatch/src/gameplay_transport/wheel_allocation.rs:238`. | Drop the commit reply and reconnect across owner restart -> replay the same occurrence without issuing a second revision. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | NONE | — | Reference level/vocation/point matrix and exact dedication totals -> persisted points and HP/MP match reference thresholds. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0148-wheel-allocation/tests/play.rs:170` drives the feature queue and checks the allocated and reset panel at :251 and :298. | Apply a recorded refusal and allocation reply -> retained preset and authoritative revision visible. |

Gap size: M · `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### P07 Atelier klejnotów i rezonans

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | FULL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/atelier/wire_paid.rs:1137` compares accepted reply to stored revision and `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/atelier/wire_paid.rs:1244` verifies fee through `crates/gameplay/dispatch/src/gameplay_transport/connection/routing/atelier.rs:11`. `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/wheel_allocation.rs:444` checks socket reply and PG vessel. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/atelier/wire_paid.rs:858` and `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/atelier/wire_paid.rs:1071` assert premium, resources, capacity or operation refusal with unchanged custody through `crates/gameplay/dispatch/src/gameplay_transport/atelier.rs:307`. | Max grade, ruleset migration pending and in-vessel dismantle through wire -> refused reply and unchanged gems, fragments and gold. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/atelier/wire_paid.rs:872` checks occurrence rebinding and replay of recorded refusal. `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/atelier/wire_paid.rs:1450` asserts restart replay and unchanged custody through `crates/gameplay/dispatch/src/gameplay_transport/atelier.rs:307`. | Real transport drops committed reshape ack across lease supersession -> new session can recover receipt, old session cannot change custody. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/atelier/wire_paid.rs:1244` and `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/atelier/wire_paid.rs:1301` pin fee and custody/output through `crates/gameplay/dispatch/src/gameplay_transport/atelier.rs:307`. | Reference draw weights and exact resonance interactions by grade/vocation -> observed combat effect and modifier order. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0148-wheel-allocation/tests/play.rs:373` checks staged reshape, request 6214 and projected modifiers at :459–470. | Recorded reshape refusal and recovered success -> quote remains actionable only for current revision. |

Gap size: M · `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### P08 Biegłość broni i katalizatory

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/proficiency_modification_fixtures.rs:255` calls authority behind `crates/gameplay/dispatch/src/gameplay_transport/connection/routing/weapon_proficiency_modify.rs:22` and checks paired orb burn and rank at `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/proficiency_modification_fixtures.rs:432`. `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/weapon_proficiency_receipt_fixtures.rs:104` checks wire modification success. | Earn proficiency by fighting, then send all paid modification operations on wire -> reply, persisted XP/perks/catalyst and live attack effect agree. |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/proficiency_modification_fixtures.rs:456` checks RankMax from authority behind `crates/gameplay/dispatch/src/gameplay_transport/connection/routing/weapon_proficiency_modify.rs:22`. | Malformed type-specific payload, insufficient dust, exhausted rate and invalid offer selection -> expected refusal and unchanged rank/catalyst. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/proficiency_modification_fixtures.rs:449` checks one orb burn on owner replay. `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/weapon_proficiency_receipt_fixtures.rs:170` and `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/weapon_proficiency_receipt_fixtures.rs:210` cover stale receipt query fence and reconnect replay. | Drop OrbRank ack at commit and race old-generation mutation with reconnect -> recover one receipt, one burn and no second rank write. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/proficiency_modification_fixtures.rs:426` checks 125-dust rank step, orb rank 10 and free clear through `crates/gameplay/dispatch/src/gameplay_transport/connection/routing/weapon_proficiency_modify.rs:22`. | Reference curve across all ranks plus perk stacking order -> exact cost and live damage for each breakpoint. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0195-weapon-proficiency/tests/play.rs:108` drives browse projection and checks XP and paged request. `apps/client/src/features/0195-weapon-proficiency/tests/play.rs:4` checks encoded control and refusal. | Recorded catalyst success and stale revision -> show authoritative rank and preserve draft only on retryable refusal. |

Gap size: L · `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### P09 Codzienne nagrody i premie XP

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | FULL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/daily_reward.rs:406` sends shrine/query/claim to `crates/gameplay/dispatch/src/gameplay_transport/connection/routing/daily_reward.rs:15` and asserts reply and PG claim/line counts at `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/daily_reward.rs:421`. `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/daily_reward.rs:677` runs the kill/expiry case. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/daily_reward.rs:421` checks missing shrine and already claimed, `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/daily_reward.rs:122` checks denied remote access, and `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/daily_reward.rs:741` exercises invalid and stale requests through `crates/gameplay/dispatch/src/gameplay_transport/connection/routing/daily_reward.rs:15`. | Expired remote access after opening, malformed v2 claim and slot selection from a stale offer -> exact refusal with no token or claim consumed. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/daily_reward.rs:704` uses a write fault and checks rollback, and `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/daily_reward.rs:790` restarts and checks replay/claim counts through `crates/gameplay/dispatch/src/gameplay_transport/connection/routing/daily_reward.rs:15`. | Drop remote paid claim ack and reconnect under new generation -> one token debit and one grant, old generation cannot claim. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/daily_reward.rs:597` pins ordered thirty-day reward lines, `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/daily_reward.rs:665` pins XP duration and `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/daily_reward.rs:186` checks reset suffix through `crates/gameplay/dispatch/src/gameplay_transport/connection/routing/daily_reward.rs:15`. | Spring and autumn Berlin reset transition plus boost ordering with event and stamina XP -> exact reset epoch and awarded XP. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0182-daily-reward/tests/play.rs:120` drives query/claim and checks claimed status and rendered details. | Apply recorded v2 remote claim and refusal -> token count and entitlement visibly reconcile. |

Gap size: M · `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### P10 Regeneracja ze serii nagród

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/daily_resting.rs:90` reads PG streak, installs it in the fixture and drives `crates/gameplay/dispatch/src/gameplay_transport/composed_admission/vitals.rs:200`; `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/daily_resting.rs:146` asserts HP/MP and soul. | Claim streak via wire, walk into a resting tile and tick -> bonuses activate and a reload derives the same tier from PG. |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/daily_resting.rs:146` asserts free and outside rates via `crates/gameplay/dispatch/src/gameplay_transport/composed_admission/vitals.rs:315`. | Lose Premium during a due tick or reserve/fence the actor -> no premium credit escapes the current owner. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | NONE | — | Reconnect during partial cadence and deliver the same tick twice -> elapsed time credits once. Run a stale-generation tick -> live character gets no second credit. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/daily_resting.rs:138` documents the Crystal comparison and asserts exact 120-second base and doubled HP/MP plus soul through `crates/gameplay/dispatch/src/gameplay_transport/composed_admission/vitals.rs:356`. | Reference vocation/promotion and stamina threshold matrix -> exact cadence, caps and fractional remainder across zone exit. |
| client side (feature test, wire-recorded fixture) | NONE | — | Feed live vitals after crossing the resting boundary -> HUD follows authoritative HP/MP/soul; the feature has no dedicated resting command. |

Gap size: M · `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### P11 Osiągnięcia i źródła nagród

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/nx6_wayfarer_fixtures.rs:227` drives production NPC talk and `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/nx6_wayfarer_fixtures.rs:264` checks quest progress, unique PG achievement and the notice bytes at :294–307. | Drive one real route per award-source group (quest, kill, exploration and repeatable progress) -> durable eligible award and one live notice. |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/nx6_wayfarer_fixtures.rs:273` repeats completion through production NPC talk and asserts one achievement/receipt. | Unqualified player, wrong quest stage and failed award insert -> appropriate NPC reply and no award/progress commit. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/nx6_wayfarer_fixtures.rs:214` drops the post-commit acknowledgement and :245–275 verifies recovery and one receipt through the NPC owner. | Reconnect under a new generation between commit and notice publication -> one durable award and recoverable total; stale producer cannot send a second award. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/nx6_wayfarer_fixtures.rs:300` pins the Wayfarer grade/3-point wire representation from the production notice owner. | Reference tier/points/threshold vectors for broader catalogue -> correct totals, exact threshold awards and notice order. |
| client side (feature test, wire-recorded fixture) | FULL | `apps/client/src/features/0008-achievement-notices/tests/play.rs:156` decodes the exact server payload asserted in `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/nx6_wayfarer_fixtures.rs:304` and verifies panel text and points. `apps/client/src/features/0008-achievement-notices/tests/play.rs:222` checks recovery snapshot without old notices. | — |

Gap size: L · `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### P12a Tytuły: odblokowanie i wybór

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | FULL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/srv6_title_task_board.rs:39` commits source progress and sends unlock/select through `crates/gameplay/dispatch/src/gameplay_transport/character_info.rs:220`, with PG ownership asserted at :46. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/srv6_title_task_board.rs:41` exercises below-threshold unlock and `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/srv6_title_task_board.rs:93` checks owner fence. `crates/gameplay/dispatch/src/gameplay_transport/character_info.rs:61` parses distinct unlock/select operations. | Bad title ID, selecting a valid unearned title and lost entitlement at selection -> refusal and no selected-title overwrite. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/srv6_title_task_board.rs:57` reads/requalifies persisted titles and :93–97 checks stale fence plus conditional revocation through the durable title owner. | Lose select ack and reconnect -> selected title is restored once, old generation cannot reselect or reactivate revoked title. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/srv6_title_task_board.rs:39` and :51 exercise point and dish thresholds through `crates/gameplay/dispatch/src/gameplay_transport/character_info.rs:220`. | Pin donor IDs, source qualifiers and thresholds for exploration/achievement titles -> exact eligible list and selected title. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0097-character-info/tests/play_additional.rs:251` feeds earned-title sources to panel; :321 encodes select and verifies selected row. | Apply a recorded revoke on reconnect -> obsolete title disappears and selected indicator clears. |

Gap size: M · `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### P12b Odznaki Cyklopedii

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | FULL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/cyclopedia_character.rs:85` queries durable awards and :118–126 sends hide and reads it back through `crates/gameplay/dispatch/src/gameplay_transport/cyclopedia_character.rs:128`, retaining earned badges. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/cyclopedia_character.rs:70` asserts malformed request and :127–153 checks unearned badge, consent/revocation and direct-owner stale lease via `crates/gameplay/dispatch/src/gameplay_transport/cyclopedia_character.rs:128`. | Malformed visibility subcommand, absent capability and stale generation over the route -> rejection with no edit. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/cyclopedia_character.rs:145` replays hide after newer show and checks visibility unchanged, then rejects stale lease at :152 through the PG owner called from `crates/gameplay/dispatch/src/gameplay_transport/cyclopedia_character.rs:137`. | Drop hide ack, reconnect and apply show before recovering old reply -> public state stays shown and one edit receipt per intent. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/cyclopedia_character.rs:93` pins loyalty badge IDs/order and :105 verifies permanence through `crates/gameplay/dispatch/src/gameplay_transport/cyclopedia_character.rs:151`. | Reference thresholds at all loyalty and achievement boundaries -> exact badge IDs and public ordering. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0199-cyclopedia-character/tests/visibility.rs:11` uses PlayLink for query, hide and refusal and checks server-confirmed filtering. | Feed recorded self and consenting viewer replies -> earned/hidden separation survives reconnect. |

Gap size: M · `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### P12c Cyklopedia: postać, zgony i PvP

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | FULL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/cyclopedia_character.rs:278`, `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/cyclopedia_character.rs:291` and `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/cyclopedia_character.rs:323` send tabs through `crates/gameplay/dispatch/src/gameplay_transport/connection/routing/cyclopedia_character.rs:10` and compare accepted replies to PG death, build and PvP facts. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/cyclopedia_character.rs:253` rejects missing capability, undefined tab, zero page limit and malformed tab via `crates/gameplay/dispatch/src/gameplay_transport/cyclopedia_character.rs:106`. | Query another character without consent, stale session generation and unavailable PG -> reject without leaking prior target data. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | NONE | — | Page while a PvP row arrives then reconnect and resend -> repeat snapshot stays stable for the old command and fresh page uses current data. Old fenced session -> reject. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/cyclopedia_character.rs:379` pins extended death field order and `apps/client/src/features/0199-cyclopedia-character/tests/play.rs:204` pins donor defence field order. | Drive live stat changes and PvP kills in reference order -> exact derived values, tie-breaks and history paging. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0199-cyclopedia-character/tests/play.rs:83` decodes general and combat payloads, `apps/client/src/features/0199-cyclopedia-character/tests/navigation.rs:234` filters confirmed PvP history. | Feed captured extended death and PvP pages -> render names, justified flag and page boundaries. |

Gap size: M · `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### P13 Lojalność i premie umiejętności

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | FULL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/loyalty.rs:149` seeds the PG Platform projection and sends a skill query through `crates/gameplay/dispatch/src/gameplay_transport/loyalty_skills.rs:104`; :154–166 asserts full base and projected levels and :210–230 checks the read preserves stored build. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/loyalty.rs:104`, `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/loyalty.rs:115`, `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/loyalty.rs:192` and `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/loyalty.rs:199` cover absent capability, malformed request, inactive generation and stale fences via `crates/gameplay/dispatch/src/gameplay_transport/loyalty_skills.rs:33`. | No published training formula and PG content digest mismatch -> absent projection with no build update. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/loyalty.rs:169` checks duplicate returns retained bytes after account points change and :199–222 verifies generation/lease rejection and unchanged build via `crates/gameplay/dispatch/src/gameplay_transport/loyalty_skills.rs:59`. | Drop reply after projection read and reconnect -> retained or fresh data according to command lineage, no revision change. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/loyalty.rs:154`–189 pins title, 50% cap and eight Paladin outputs through `crates/gameplay/dispatch/src/gameplay_transport/loyalty_skills.rs:68`. | Reference threshold vectors for other vocations and exact fractional progress rollovers -> correct title and absolute levels. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0274-loyalty-skills/tests/play.rs:241` drives query/replay and clears UI on logout. | Inject a recorded extended projection after reconnect -> HUD retains distinct trained/current/loyalty fields. |

Gap size: M · `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### P14 Trening offline

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | FULL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/loop_training/exercise.rs:496` sends statue handle and verifies wire reply at :503 and durable logout state at :323. `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/loop_training/exercise.rs:1740` exercises the subsequent admission settlement through `crates/gameplay/dispatch/src/gameplay_transport/loop_training/mod.rs:199`. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/loop_training/exercise.rs:293` and :335–372 cover blocked statue and absent choice capability, invalid choice and stale generation through `crates/gameplay/dispatch/src/gameplay_transport/loop_training/wire.rs:21`. | Unmapped handle, wrong item policy, occupied or no-logout tile at commit -> refusal with no reservation or logout marker. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/loop_training/exercise.rs:1772`–1815 asserts duplicate admission keeps the same settlement and build. `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/loop_training.rs:122` rejects stale settlement with no build initialization via `crates/gameplay/dispatch/src/gameplay_transport/loop_training/mod.rs:199`. | Drop statue acknowledgement before disconnect completes and reconnect twice -> one logout reservation and one settlement under current lease. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/loop_training/exercise.rs:1635` pins 43200 seconds and :1772 checks settled tries/default pool behavior through `crates/gameplay/dispatch/src/gameplay_transport/loop_training/wire.rs:28` and `crates/gameplay/dispatch/src/gameplay_transport/loop_training/mod.rs:199`. | Reference minimum break, cap and per-vocation rates for all families -> exact tries and elapsed-pool debit. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0054-training/tests/play.rs:243` verifies statue intent encoding and :262–265 asserts receipt drives logout UI. | Play captured choose-skill and reconnect settlement frames -> correct skill and pool appear on next login. |

Gap size: M · `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### P15 Trening na manekinach

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | FULL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/loop_training/exercise.rs:956` starts through `crates/gameplay/dispatch/src/gameplay_transport/loop_training/wire.rs:54`, checks stop result plus PG charges/tries/receipt at :1335–1361 and checks accepted framed replay at :1444–1472. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/loop_training/exercise.rs:1114` asserts second start refusal without replacing the lease and :1484–1502 checks cooldown with no new receipt through `crates/gameplay/dispatch/src/gameplay_transport/loop_training/wire.rs:54`. | Concurrent players starting the same reserved dummy, malformed start and a no-charge weapon -> correct refusal before either item/cadence changes. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/loop_training/exercise.rs:1185` rejects stale activity, :1250 tests blocked stop and :1408–1472 checks replay and one PG receipt through `crates/gameplay/dispatch/src/gameplay_transport/loop_training/wire.rs:54`. | Cut the socket after a committed final charge and reconnect -> one burn, exactly one award and dummy reservation released. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/loop_training/exercise.rs:1053` pins two spent charges and 7/14 tries at server save through `crates/gameplay/dispatch/src/gameplay_transport/loop_training/wire.rs:54`. | Compare donor public/private dummy and weapon-family cadence at event cutover -> exact tries, charge count and cooldown. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0054-training/tests/play.rs:132` exercises real client feature with encoded start/status/stop and checks charges and refusal. | Replay captured expiry/burn status after reconnect -> stop feedback and disabled controls match durable charges. |

Gap size: M · `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### P16 Błogosławieństwa i Twist of Fate

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/henricus.rs:280` drives production NPC dialogue into `crates/gameplay/dispatch/src/gameplay_transport/npc_command/premium_purchase.rs:169`, verifies five PG blessings and fee at :298–309. `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/death_protection.rs:129` proves committed Twist of Fate consumption reaches wire. | Buy Twist of Fate via eligible NPC, die in PvP, then query holdings over the same session -> only Twist of Fate consumed and regular blessings retained. |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/henricus.rs:200` and :241 check partial ownership and funds with no writes via `crates/gameplay/dispatch/src/gameplay_transport/npc_command/premium_purchase.rs:229`. `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/retro_twist_of_fate.rs:76` checks retro refusal from the durable owner. | Expired/mismatched quote, closed NPC context and missing Premium through normal dialogue -> exact text and no blessing or charge. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/henricus.rs:326` and :396 replay paid dialogue including after death without charging or restoring holdings. `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/adventurer_blessing.rs:180` replays death settlement once. | Drop purchase acknowledgement, reconnect with stale buy in flight and retry after death -> one fee, one consumption and no bless restoration. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/henricus.rs:302` pins package price and `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/adventurer_blessing.rs:152`–175 verifies exact XP loss and preservation. `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/death_protection.rs:135` checks Twist of Fate priority. | Reference PvE/PvP matrix across world types, skull, blessing counts and levels -> exact loss, consumption order and cost. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0199-cyclopedia-character/tests/play.rs:332` drives dedicated holdings and refuses while retaining Twist of Fate. `apps/client/src/features/0003-npc-service/tests/play.rs:195` fences closed dialogue frames. | Captured NPC quote/success and death protection update -> holdings and fee reconcile across relogin. |

Gap size: L · `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### P20 Premium, promocja i relokacja

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/promotion_npc_fixtures.rs:159` drives production NPC owner through `crates/gameplay/dispatch/src/gameplay_transport/npc_command/premium_purchase.rs:171`, verifies PG promotion and fee at :185–206. `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/character_home_town.rs:554` checks first-entry relocation and durable position via `crates/gameplay/dispatch/src/gameplay_transport/composed_admission/first_entry.rs:569`. | Wire login with current Premium, buy promotion on wire, expire entitlement and reconnect -> confirmed promotion reply, free temple spawn and retained permanent promotion. |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/promotion_npc_fixtures.rs:244` checks no-charge refusal via `crates/gameplay/dispatch/src/gameplay_transport/npc_command/premium_purchase.rs:229` and `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/character_home_town.rs:521` checks relocation failure rolls back via `crates/gameplay/dispatch/src/gameplay_transport/composed_admission/first_entry.rs:569`. | Expired and uncertain Premium at premium-only admission, level/vocation mismatch and expired NPC quote -> correct refusal with unchanged fee and placement. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/promotion_npc_fixtures.rs:191` recovers receipt with one fee, then :285 checks expiry hides benefit while durable promotion persists. `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/character_home_town.rs:582`–613 checks restarted relocation and one obligation consumption. | Expire or renew Premium in the cut between placement and publication, reconnect with an old-generation purchase -> one relocation and one promotion debit. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/loyalty_premium_days.rs:36`–86 pins one point per day and correction from the PG control writer. `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/character_home_town.rs:582` pins configured Thais fallback through first entry. | Reference price and eligibility by vocation, promoted formulas and fallback towns -> exact PG state, debits and expired entitlement placement. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0003-npc-service/tests/play.rs:157` and :195 assert generic production dialogue routing and late-frame cleanup. `apps/client/src/features/0199-cyclopedia-character/tests/play.rs:417` renders confirmed promoted vocation. | Replay recorded promotion and expired-account admission frames -> displayed vocation and spawn agree with server. |

Gap size: L · `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### P22a Tracker bestiariusza

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | FULL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/cyclopedia_tracker.rs:518` sends wire add and query, checks row at :568–572 and remove/re-add at :809–820 via `crates/gameplay/dispatch/src/gameplay_transport/connection/routing/cyclopedia_tracker.rs:17` and `crates/gameplay/dispatch/src/gameplay_transport/cyclopedia_tracker.rs:353`. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/cyclopedia_tracker.rs:495` checks negotiation and :545–562 checks unknown and malformed requests, :809 checks full list refusal via `crates/gameplay/dispatch/src/gameplay_transport/connection/routing/cyclopedia_tracker.rs:14`. | Stale generation, unavailable write lane and DB write failure -> rejected command with unchanged membership. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/cyclopedia_tracker.rs:538` re-adds the same race and checks identical snapshot, :678 reloads membership via `crates/gameplay/dispatch/src/gameplay_transport/cyclopedia_tracker.rs:245`. | Cut the wire after add commit, reconnect then replay add/remove -> one membership change and consistent response current for the lineage. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/cyclopedia_tracker.rs:530` verifies production thresholds match loaded content, :795–819 checks configured cap via `crates/gameplay/dispatch/src/gameplay_transport/cyclopedia_tracker.rs:353`. | Independent Crystal vectors across Bestiary difficulty classes and multiple entries -> exact thresholds, cap and display order. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0197-cyclopedia-tracker/tests/play.rs:152` drives add/remove across cached publication through the client session. | Replay a real captured Bestiary completion snapshot -> completed label, selected row and count remain stable. |

Gap size: M · `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### P22b Tracker bosstiariusza

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | FULL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/cyclopedia_tracker.rs:628` credits the boss, :637 sends wire Add and asserts tracked boss with one kill via `crates/gameplay/dispatch/src/gameplay_transport/connection/routing/cyclopedia_tracker.rs:17` and `crates/gameplay/dispatch/src/gameplay_transport/cyclopedia_tracker.rs:353`. :678 asserts durable restoration. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/cyclopedia_tracker.rs:552`–561 rejects wrong-kind key and add/remove before first boss kill through `crates/gameplay/dispatch/src/gameplay_transport/cyclopedia_tracker.rs:329`. | Boss-specific cap and stale lease with valid boss key -> reject without adding or removing a row. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/cyclopedia_tracker.rs:678` verifies rebuilt owner and :650 asserts revision/count on a second credited kill via `crates/gameplay/dispatch/src/gameplay_transport/cyclopedia_tracker.rs:291`. | Drop add ack and race duplicate add with generation change -> exactly one membership row, no stale deletion or duplicate kill. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/cyclopedia_tracker.rs:642` pins Nemesis thresholds 1/3/5 through `crates/gameplay/dispatch/src/gameplay_transport/cyclopedia_tracker.rs:360`. | Reference Bane and Archfoe thresholds, stage completion flags and ordering -> exact snapshot for each category. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0197-cyclopedia-tracker/tests/play.rs:65` round-trips both widgets independently and :325 converges after a dropped update. | Recorded boss threshold-crossing delta -> completed stage appears without resetting Bestiary. |

Gap size: M · `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### P22c Trwałość trackerów

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | FULL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/cyclopedia_tracker.rs:518` and :637 send wire Add for each kind and `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/cyclopedia_tracker.rs:670` rebuilds owner, decodes PG-backed snapshot and checks both counts via `crates/gameplay/dispatch/src/gameplay_transport/cyclopedia_tracker.rs:245`. :680–698 asserts committed removals. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/cyclopedia_tracker.rs:794`–802 verifies obsolete row filtering/pruning on a fresh add through `crates/gameplay/dispatch/src/gameplay_transport/cyclopedia_tracker.rs:353`, and :809 verifies overflow leaves loaded list intact. | Cross-character or stale-generation add/remove and transaction failure -> no membership changes in either character or kind. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/cyclopedia_tracker.rs:658`–679 rebuilds owner with retained command ingress and :803 re-adds existing member without exceeding cap through `crates/gameplay/dispatch/src/gameplay_transport/cyclopedia_tracker.rs:353`. | Commit membership then drop ack and reconnect using a new generation -> one row, stable reply recovery and stale writer rejected. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | NONE | — | Use differently ordered adds/removes across a relogin -> loaded ordering, independent caps and persistence match reference behavior. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0197-cyclopedia-tracker/tests/play.rs:152` asserts cached domain updates preserve confirmed add/remove for both kinds. | Replay recorded reconnect join snapshots after removals -> old cached membership cannot resurrect a row. |

Gap size: M · `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### P22d Odświeżanie trackerów po zabiciu

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | FULL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/cyclopedia_tracker.rs:574` drives real rat kill/settlement and :629–653 asserts revisioned rat and boss deltas via `crates/gameplay/dispatch/src/gameplay_transport/kill_reward.rs:4708` and `crates/gameplay/dispatch/src/gameplay_transport/cyclopedia_tracker.rs:291`. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/cyclopedia_tracker.rs:495` tests capability omitted on join and :623–635 verifies untracked boss excluded from snapshot via `crates/gameplay/dispatch/src/gameplay_transport/cyclopedia_tracker.rs:318`. | Transient tracker PG read failure while refresh marked -> no delta until read recovers, then exactly one current delta. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/cyclopedia_tracker.rs:574` settles rat while disconnected and :629 gets next join and cadence delta through `crates/gameplay/dispatch/src/gameplay_transport/cyclopedia_tracker.rs:291`. `apps/client/src/features/0197-cyclopedia-tracker/tests/play.rs:325` checks duplicate client update convergence. | Replay same death settlement and retry refresh after dropped delta during generation change -> one kill credit and next current snapshot converges. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | NONE | — | Kill at each reference completion boundary while tracked and untracked -> exact count/stage and push ordering for both kinds. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0197-cyclopedia-tracker/tests/play.rs:42` fences stale detail over a newer update and :325 reconciles lost boss update. | Use paired captured join and live delta frames for both kinds -> preserve newer count across stale detail and reconnect. |

Gap size: M · `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### S16a Potwierdzony wybór profesji

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/tutorial_vocation.rs:743` sends Newhaven submit through `crates/gameplay/dispatch/src/gameplay_transport/tutorial_vocation.rs:86` and asserts reply, PG starter kit and Paladin build. `crates/gameplay/dispatch/src/gameplay_transport/vocation_choice.rs:651` exercises the durable core behind `crates/gameplay/dispatch/src/gameplay_transport/first_vocation_vitals.rs:21`. | Send Dawnport NPC offer and confirm over the wire -> one vocation receipt, correct NPC confirmation and live vocation after reload. |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/tutorial_vocation.rs:238` and :768 reject outside Newhaven, invalid prereqs or repeat selection. `crates/gameplay/dispatch/src/gameplay_transport/vocation_choice.rs:820` checks current NPC validation helper only. | Dawnport confirmation from wrong NPC/generation, missing training formula and concurrent build revision change -> distinct refusal and no grant. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/vocation_choice.rs:678` recovers the exact receipt after reopening the PG root. `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/tutorial_vocation.rs:775` checks stale wire closure and one occurrence via `crates/gameplay/dispatch/src/gameplay_transport/tutorial_vocation.rs:103`. | Lost NPC reply after durable confirmation plus reconnect and re-confirm -> a single conversion, one grant and intact current build. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | NONE | — | Reference Dawnport NPC eligibility, supported choice IDs, confirmation order and initial kit/vitals by vocation -> exact reply and state. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0504-tutorial-vocation/tests/native_poll.rs:101` drives Newhaven offer polling on a duplex session and checks refusal/retry. `apps/client/src/features/0003-npc-service/tests/play.rs:195` checks generic NPC late-result handling. | Replay captured Dawnport confirmation and Newhaven accepted selection -> selected vocation rendered once and prompt dismissed. |

Gap size: L · `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### S16b Profesja: umiejętności i statystyki

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/vocation_choice.rs:651` calls the retained build owner and :661–666 asserts durable conversion preserves training. `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/skill_progress.rs:300` drives real PG-backed skill display after a seeded build change through `crates/gameplay/dispatch/src/gameplay_transport/skill_progress.rs:33`. | Choose or change vocation on wire, then query stats/skills -> exact converted progress, HP/MP/capacity and authoritative reply from the same committed build. |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/vocation_choice.rs:625` asserts mismatched build stops before any revision/receipt and `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/skill_progress.rs:309`–320 checks stale generation/lease and inactive generation via `crates/gameplay/dispatch/src/gameplay_transport/skill_progress.rs:33`. | Unknown or unavailable vocation formula and live/PG build mismatch during choice -> reject conversion with unchanged stats and no publish. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/vocation_choice.rs:670`–697 verifies restart and same occurrence replay. `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/tutorial_vocation.rs:555`–587 confirms stale position capture cannot overwrite refill under resumed fence via `crates/gameplay/dispatch/src/gameplay_transport/first_vocation_vitals.rs:25`. | Crash after build commit but before stat projection -> reconnect reinstalls exact converted stats once and old tick cannot replace them. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/vocation_choice.rs:666` checks cumulative progress preservation against a fixture formula and `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/skill_progress.rs:303`–308 checks 50% magic and 25% sword projection via `crates/gameplay/dispatch/src/gameplay_transport/skill_progress.rs:33`. | Independent donor matrices for every native vocation and promoted variants -> exact tries, growth, refill and stat rounding from the real caller. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0199-cyclopedia-character/tests/play.rs:35` rejects delayed vocation projection, `apps/client/src/features/0274-loyalty-skills/tests/play.rs:18` applies trained/current/loyalty rows. | Apply recorded before/after conversion and reconnect frames -> stats and vocation shift together without stale rows. |

Gap size: L · `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### S16c Próby profesji przed poziomem 20

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/dawnport_trial.rs:148` calls production paced movement and reads live and PG vocation. `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/dawnport_trial.rs:334` asserts all five tile conversions via `crates/gameplay/dispatch/src/gameplay_transport/paced_movement.rs:1548` and `crates/gameplay/dispatch/src/gameplay_transport/dawnport_trial.rs:242`. | Send framed STEP onto the trial tile and reconnect -> step reply, durable vocation and subsequent stat snapshot agree. |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/dawnport_trial.rs:352` verifies same-vocation no-op and :386 verifies level 20 still moves but adds no build receipt through `crates/gameplay/dispatch/src/gameplay_transport/dawnport_trial.rs:119`. | Ambiguous/hidden trial marker, dead actor or fenced training flush, and stale position while flushing -> no vocation write; movement publication follows the corresponding branch. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/dawnport_trial.rs:300`–316 retains unresolved training on a moved STEP, then drains callback once through `crates/gameplay/dispatch/src/gameplay_transport/paced_movement.rs:1548`. | Drop STEP reply after conversion commit and reconnect, then replay stale generation -> one build receipt and one refill. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/dawnport_trial.rs:334`–390 checks donor first-step/unassigned behavior, mapping and level-20 cutoff via `crates/gameplay/dispatch/src/gameplay_transport/dawnport_trial.rs:66`. | Check level 8/9 refill edge and level 19/20 neighboring tile crossing against reference -> exact vitals and vocational state. |
| client side (feature test, wire-recorded fixture) | NONE | — | Use recorded trial-step and vocation/vitals updates -> movement and changed vocation display together, level-20 no-op preserves existing vocation. |

Gap size: M · `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### W08 Animus Mastery

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/soulpit_lifecycle/completion_atomicity.rs:145` commits completion and mastery in the same PG owner transaction. `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/animus_mastery.rs:179` reads durable keys through `crates/gameplay/dispatch/src/gameplay_transport/animus_mastery.rs:53` after direct mastery seeding. | Complete four waves through the real instance owner R@soulpit/owner_runtime:378 then issue the client query -> only surviving eligible characters see the new mastery and XP bonus. |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/animus_mastery.rs:227` rejects malformed requests in dispatch and :244–276 checks limit and missing fence via `crates/gameplay/dispatch/src/gameplay_transport/animus_mastery.rs:59`. `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/soulpit_lifecycle/completion_atomicity.rs:104` checks failure leaves no award. | Change survivor lease during owner progress commit, request unavailable XP capability, and fail PG page read -> reject without exposing or adding mastery. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/soulpit_lifecycle/completion_atomicity.rs:166` replays completion with unchanged event/mastery snapshot. `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/animus_mastery.rs:162` verifies original page replay after new grants. `crates/gameplay/dispatch/src/gameplay_transport/soulpit/owner_runtime.rs:388` compares survivor fences before write. | Drop last-wave ack then restart the instance owner and reconnect with a superseded survivor -> one completion/reward and stale participant earns nothing. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/animus_mastery.rs:173`–204 verifies key order and :427–433 pins the five-mastery 200 basis-point suffix through `crates/gameplay/dispatch/src/gameplay_transport/animus_mastery.rs:78`. | Reference first and maximum XP tiers, duplicate species and modifier order in a real kill -> exact XP once and correct list. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0168-animus-mastery/tests/play.rs:121` sends page/previous commands and :193 checks refused/malformed/retry results. | Recorded XP-extended response after a real completion -> display updated mastery and its exact XP bonus. |

Gap size: L · `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### ADD-0031 Samouczek i wskazówki

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/tutorial_session_tests.rs:16` drives actual wire transport and checks notice order through `crates/gameplay/dispatch/src/gameplay_transport/connection/serve/effects.rs:47` using StepAuthority. `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/newhaven_corruptor.rs:328` drives production tutorial progress owner used by `crates/gameplay/dispatch/src/gameplay_transport/tutorial_movement.rs:93`. | Step into hole and across forcefield/hunting tiles on a real composed PG session -> blocked/moved replies with correct notices and durable progress, one starter grant. |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/tutorial_session_tests.rs:44` verifies capability-gated effects through `crates/gameplay/dispatch/src/gameplay_transport/connection/serve/effects.rs:47`, with StepAuthority supplying the events. | Pending vocation or travel, missing current fence, and reconciliation failure through R@tutorial_movement:25–63 -> movement rejected with no hint/progress. Hole block -> status hint with no movement. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `apps/client/src/features/0031-tutorial-notices/tests/play.rs:49` checks client de-duplication and reconnect semantics. `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/newhaven_corruptor.rs:673` checks durable tutorial progress and one claim after lifecycle recovery. | Drop STEP ack during forcefield transition then resume under a new generation -> one durable progress/kit change and no stale notice publish. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | NONE | — | Replay reference tutorial event order and coordinates across hole, forcefield, hunting and starter kit -> matching text/hint IDs, milestones and grant ordering. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0031-tutorial-notices/tests/play.rs:6` drives PlayLink and verifies live refresh, `apps/client/src/features/0031-tutorial-notices/tests/play.rs:132` exercises session-to-panel event handling. | Feed captured STEP result plus tutorial delta from a real composed session -> hint appears after its step and is cleared when the session ends. |

Gap size: L · `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### P23a Prey Hunting Tasks: wybór potwora

EXCLUDED (owner)

### P23b Prey Hunting Tasks: zabicia

EXCLUDED (owner)

### P23c Prey Hunting Tasks: nagrody

EXCLUDED (owner)

### S17a Transmisja: ustawienia nadawcy

EXCLUDED (owner)

### S17b Transmisja: widzowie i obraz

EXCLUDED (owner)

### S17c Transmisja: czat i moderacja

EXCLUDED (owner)

### S16d Dawnport: pokoje, drzwi i ekwipunek

EXCLUDED (owner)

### W14a Konfigurowalne mnożniki i etapy XP

EXCLUDED (owner)

### W14b Przełączniki autoloot i autobank

EXCLUDED (owner)

### W14c Płatny system VIP OT

EXCLUDED (owner)

### W14d Komendy wygody OT

EXCLUDED (owner)

### W14e Aury, shadery i skrzydła OTC

EXCLUDED (owner)

### X01 Utrata skilli i ML po śmierci

EXCLUDED (owner)

### X02 Dokładny wzór melee dawcy

EXCLUDED (owner)

### X03 Dokładny wzór czarów dawcy

EXCLUDED (owner)

### X04 Obrażenia własnych summonów przez AoE

EXCLUDED (owner)

### X05 Uniwersalny decay przedmiotów na ziemi

EXCLUDED (owner)

### X06 Lua i administracyjne API dawcy

EXCLUDED (owner)
