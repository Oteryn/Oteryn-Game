| id | happy | refusals | hard | parity | client | gap size |
|---|---|---|---|---|---|---|
| C01 | PARTIAL | PARTIAL | PARTIAL | NONE | PARTIAL | L |
| C02 | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | L |
| C03 | PARTIAL | NONE | PARTIAL | PARTIAL | PARTIAL | L |
| C04 | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | L |
| C05 | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| C06 | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | L |
| C07 | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| C08 | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | L |
| C09 | PARTIAL | NONE | NONE | PARTIAL | PARTIAL | M |
| C10 | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| C11 | PARTIAL | PARTIAL | NONE | PARTIAL | PARTIAL | L |
| C12 | PARTIAL | NONE | PARTIAL | PARTIAL | PARTIAL | M |
| C13 | PARTIAL | PARTIAL | PARTIAL | NONE | NONE | L |
| C14 | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | L |
| C15 | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |

Base `16fe2d513bddc44394352cf46b08283604893f45`. Coverage is mapped from static inspection of tests and callers. A framed server harness and a native client feature test cover different parts of the path. Parity credit applies only to the values or ordering asserted through the mechanic's caller. NONE means no qualifying assertion identified. Gap size estimates count parameterized scenarios together where the same harness can cover them.

### C01 Walka wręcz, obrona, tryby i pościg

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/pvp_live.rs:7` → `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/pvp_live_fixtures.rs:1167` sends framed ATTACK, decodes Ok and counts two distinct PG harm ordinals. Production swing owner `crates/gameplay/dispatch/src/gameplay_transport/attack/drain.rs:140`. | Native attack/mode input against a moving target → chase steps, first legal hit, durable harm and matching reply. Repeat with chase off → no chase. |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/pvp_live.rs:11` → `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/pvp_live_fixtures.rs:1073` checks a framed Rejected. `crates/gameplay/dispatch/src/gameplay_transport/attack.rs:412` maps target refusals. | Send stale and non-creature refs, both sides of PZ and reentry restrictions, and invalid mode payloads → appropriate dispositions and no target/harm mutation. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/pvp_live_fixtures.rs:409` checks a committed melee fault and installs the original hit once through the swing owner. | Disconnect after target acceptance or harm commit → resume in new generation, replay same command without extra harm or XP and reject old-generation input. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | NONE | — | Reference rolls for fight stances, armour, shielding and chase cadence → exact damage, defense ordering and step timing. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0017-attack/tests/play.rs:188` drives native battle request/result handling and checks only the matching reply clears pending. | Replay a recorded mode/target/stop exchange → reconcile the visible target, chase mode and refusal feedback. |

Gap size: L · Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### C02 Broń dystansowa, amunicja, różdżki

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/ranged_attack.rs:29` and `:35` → framed `serve_admitted` reply at `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/ranged_attack.rs:719`, bow PG quantity at `:1011`, wand runtime mana at `:1034`. Swing owner `crates/gameplay/dispatch/src/gameplay_transport/attack/drain.rs:140`. | Native target intent with wand/rod → assert exact paid mana in PG and after admission reload, plus reply and vitals. |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/ranged_attack.rs:53` and `:67` → `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/ranged_attack.rs:1079` checks no hit/payment receipt for range, missing ammo/mana and wall. | Incompatible ammo, floor mismatch, weapon changed before shot and stale target → no debit/hit. Assert each action-result branch, including shared targeting gates. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/ranged_attack.rs:73` → `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/ranged_attack.rs:911` parks a committed shot and checks one receipt, one arrow and zero late hit through the swing owner. | Drop reply and reconnect during bow and wand payment → one payment, no duplicate reward/training, old generation fenced. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/ranged_attack.rs:1017` asserts Extra quiver precedence on real shots. `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/ranged_attack.rs:1033` checks starter wand/rod element and paid training. | Reference distance/accuracy boundaries, break chance and wand damage/mana vectors → exact damage, consumption and training order. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0017-attack/tests/play.rs:188` checks the shared native command/result state. | Replay bow and wand server frames → ammo inventory, mana, impact/feedback and target UI agree with the shot outcome. |

Gap size: L · Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### C03 Krytyki, leech, odbicie i modyfikatory

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/equipped_offence.rs:6` → `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/equipped_offence_fixtures.rs:113` checks PG vitals after real swings. `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/equipment_mods.rs:9` → `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/equipment_mods_fixtures.rs:590` checks framed reply. | Native attack with worn modifiers → verify durable caster/target results and response in one test for crit/leech, reflection and perfect shot. |
| refusals (every refusal code/branch of the route) | NONE | — | Miss, immunity, illegal cleave neighbour and stale defender → no prohibited modifier effect or charge. Assert baseline reply and no reflection recursion. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/equipment_mods_fixtures.rs:486` drains the reflected kill through the reward owner and checks stable PG receipt count on redrain. | Lose acknowledgement during reflected lethal hit, then replace session → exact one reward, no repeated leech or effect credited to retired generation. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/equipment_mods_fixtures.rs:226` checks only primary leeches and `:409` checks perfect shot addition after block through the combat owner. | Reference exact critical/fatal, element conversion, amplification, block, shield and reflection order with low and capped HP/MP. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0199-cyclopedia-character/tests/navigation.rs:99` runs native session with encoded CombatStats, and projects tabs. | Recorded CombatStats plus swing frames → rendered modifier values, vital recovery and combat feedback match server output. |

Gap size: L · Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### C04 Rzucanie czarów i blokady

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/spell_cooldowns.rs:44` → `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/parameter_spell/cooldown_cast_replay.rs:69` sends indexed and spoken casts through production admission and checks result and deltas. | Native slot or speech → assert exact PG spend/build checkpoint and reload plus cast/cooldown/vitals reply. |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/parameter_spell/cooldown_cast_replay.rs:82` checks PZ Rejected and absence of cooldown through admitted spell dispatch. | Parameterize every reachable cast disposition and negotiated detail in `crates/protocol-oteryn/src/actor_spell.rs:175` → matching status/detail and unchanged payment/effects for each gate. Include malformed payload and overlapping locks to assert precedence. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/parameter_spell/cooldown_cast_replay.rs:100` checks indexed and spoken DuplicateReplay without cooldown republish. | Disconnect after payment before reply → reconcile once with same deadline and training. Send old generation during pending cast → no effects. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/parameter_spell/cooldown_cast_replay.rs:190` asserts reference Exura spell/group 1000 ms from real wire cast. | Exact deadline boundary and shared secondary lock across two spells → accept precisely at expiry and enforce reference gate/effect order. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `crates/client-runtime/src/features/local-spell-action-bar/tests/bar.rs:3` drives the action bar model and checks spell/group remaining durations. | Replay recorded accepted/refused indexed casts and snapshots → exact cooldown, pending release, feedback and reconnect countdown. |

Gap size: L · Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### C05 Czary z parametrem i znajdowanie gracza

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/parameter_spell.rs:8` → `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/parameter_spell_fixtures.rs:491` uses `serve_admitted` at `:866` and checks reply, 20 mana and private text. Production chat dispatch `crates/gameplay/dispatch/src/gameplay_transport/connection/routing/chat.rs:37`. | Native Say and named action-bar cast → check result/private feedback and exact paid resource/build after reload. |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/parameter_spell.rs:12` and `:21` → `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/parameter_spell_fixtures.rs:552` checks rejected, private reason and zero spend for offline/unknown/protected. | Missing, malformed and overlong name, exhausted and insufficient mana → exact route/refusal and no private location leak or payment. Test unsupported/unselected parameter capability. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/parameter_spell_fixtures.rs:491` reuses command ID at `:881` and checks duplicate and aggregate mana at `:568`. | Drop first reply after payment then resume/replay → one cost and no extra feedback, old generation fenced. Same ID with changed name → no new lookup. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/parameter_spell_fixtures.rs:568` pins adjacent text and cost through live chat and cast. | Crystal/current Tibia distance thresholds and floor boundaries → exact direction/wording and protection evaluated before revealing coordinates. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0007-chat/tests/play.rs:92` checks actual native chat composer and private-line rendering with a test peer. | Replay recorded Exiva success/refusal through native Say and named spell → private Game text/visual effect and no ordinary public echo. |

Gap size: M · Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### C06 Runy bojowe, leczenie i tworzenie

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/rune_use_bridge_postgres_tests.rs:45` → `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/rune_use_bridge_fixtures.rs:820` runs admitted USE and `:1474` checks PG debit. `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/magic2_conjure.rs:336` uses real cast completion and checks cast, quantities and costs. | Native attack and healing rune inputs plus conjure slot → live damage/heal or mint, exact charge/payment and inventory after reload, matching reply. |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/rune_use_bridge_postgres_tests.rs:30` through `:60` drives framed USE cases including capability, reach, protection, source and stale fences. `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/magic2_conjure.rs:301` checks full bag and absent reagent with zero durable effects. | Wrong entity kind, LOS, parallel charge depletion, and all spell-access refusals for heal/conjure → branch-specific result with unchanged resources and output. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/rune_use_bridge_fixtures.rs:1371` checks PG cost around lost-ack control loss. `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/magic2_conjure.rs:365` repeats the durable cast without another mint. | Reconnect during healing and conjure with a lost reply → one effect and payment across generations, stale transport cannot finish or re-spend. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/magic2_conjure.rs:349` checks actual mana/soul, runes and stack split through the owner. | Reference SD and healing formula/target order and conjure reagent/output/cooldown vectors → exact charge, resource and effect order in routed results. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0015-item-use/tests/play.rs:128` drives rune selection and native target conversion. | Recorded entity-target SD/heal and conjure exchange → correct target bytes, charge/item refresh and refusal UI. |

Gap size: L · Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### C07 Pola magiczne, obrażenia i wygasanie

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/field_runes.rs:217` drives `serve_admitted` at `:1199`, verifies charge and receipt at `:1837` and terminal Item owner decay at `:1957`. Fields also reach contact at `:1818`. | Native rune placement and movement → verify exact staged PG decay and contact vitals through the native and server reply path. |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/field_runes.rs:281` and `:286` drive missing extension/PZ through field USE with free failure asserted at `:1845`. | Occupied and blocked placement, off-floor, unreachable target and stale rune locator → exact result with no ground revision or debit. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/field_runes.rs:212` reaches recovery and restart at `:1920`, and checks terminal removal at `:1960`. | Lose placement ack and replace the caster generation before contact/expiry → one item, one charge, one scheduled tick sequence and no revived retired object. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/field_runes.rs:212` exercises authored safe fire output through real routing and owner-loss decay. | Use unmodified deadlines for reference fire/poison/energy → exact stage order, timers, tick damage and safe-versus-harmful handoff. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0015-item-use/tests/play.rs:177` feeds encoded synthetic map frames to native projection, checks refusal/expiry and pins the same fallback sprite on replacement. | Replay recorded placement/replacement/expiry → distinct authored replacement sprite, correct stack layer and expiry removal. |

Gap size: M · Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### C08 Stany, DoT, rozproszenia i regeneracja

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/field_runes.rs:137` drives admitted contact damage and `crates/gameplay/dispatch/src/gameplay_transport/spell_access_facts.rs:1064` drives the channel `tick_in_environment` owner and asserts exact regeneration. Production periodic owner `crates/gameplay/dispatch/src/gameplay_transport/spell_periodic.rs:203`. | Native DoT application followed by dispel and healing tick → PG state/reload matches live icons and vitals, with no tick after cleanse. |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/native_condition_relogin.rs:218` exercises durable condition write with stale lease and checks persisted snapshot unchanged. | Target immunity, cleanse with no removable state, stronger existing modifier and expired target → route-specific result with unchanged protected conditions and correct costs. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/native_condition_relogin.rs:189` re-admits a new session and `:321` checks restored regeneration phase. `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/field_runes.rs:156` exercises committed contact damage recovery. | Disconnect at a damaging tick or dispel commit boundary → no double tick or revived cleansed effect on resume, stale generation fenced. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/spell_access_facts.rs:1075` checks exact fed/hungry cadence through channel owner. | Reference poison/fire/energy curves, replacement, immunity, dispel priority and lethal tick order → exact remaining ticks, attribution and vitals. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/local-status-flows/tests/play.rs:185` drives native condition panel with synthetic timed icon data. | Recorded apply/tick/dispel/expiry stream → each icon and time updates with the same vitals, including reconnect snapshot. |

Gap size: L · Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### C09 Jedzenie i regeneracja HP/MP

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/item_use/item_use_postgres_tests.rs:594` runs food hotkey wire dispatch with accepted reply, durable receipt and quantities. `crates/gameplay/dispatch/src/gameplay_transport/spell_access_facts.rs:1064` checks ongoing production regeneration separately. | Native food USE → check item, timer and HP/MP across cadence and PG re-admission in the same scenario. |
| refusals (every refusal code/branch of the route) | NONE | — | Full stomach, missing/unsupported food, reserved or stale source and stale generation → matching USE refusal, no added food duration or consumed item. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | NONE | — | Drop food USE ack and resume before next tick → one item reduction and no extra food duration/tick. Old generation attempt → no mutation. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/spell_access_facts.rs:1075` checks Knight fed/hungry cadence and floor rounding through the channel owner. | Golden vectors for all vocation/promotion tiers, food extension cap and rest multiplier order → exact HP/MP and timing through expiry. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/local-status-flows/tests/play.rs:203` drives native rest panel and projects synthetic food time and multipliers. | Recorded food USE plus rest/vitals frames → item removal, countdown and HP/MP bars agree through food expiration. |

Gap size: M · Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### C10 Punkty duszy i odpoczynek

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/bed_regen.rs:75` drives first entry and verifies settled soul and one PG receipt. `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/rest_status.rs:109` exercises wire status separately. Live kill tick calls soul owner at `crates/gameplay/dispatch/src/gameplay_transport/composed_admission/vitals.rs:243`. | Client enters rest zone, earns a soul tick, leaves, then kills an eligible creature → exact persisted soul, status reply and vitals after reload. |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/rest_status.rs:130` checks stale and unselected status owner, `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/bed_regen.rs:26` checks promotion/current-account eligibility. | Free, soul-capped, wrong-zone or low-XP kill cases → expected status and no forbidden soul grant. Malformed query → correct wire refusal. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/bed_regen.rs:88` retries admission and asserts one receipt. `crates/gameplay/dispatch/src/gameplay_transport/resting_area.rs:274` tests retained cadence handoff through its session owner. | Disconnect at rest/kill grant boundary and transfer → no stale generation credit or duplicate grant, valid partial cadence retained. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/bed_regen.rs:26` verifies the 899/900 second boundary and premium/promotion interaction through admission. `crates/gameplay/dispatch/src/gameplay_transport/resting_area.rs:221` exercises the Winter 2026 cadence in the session owner. | Golden live kill minimum-XP boundary and unpromoted/promoted interval and cap → exact soul schedule applied through transport cadence. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/local-status-flows/tests/play.rs:203` asserts production rest panel flow using synthetic rest data. | Replay recorded soul rise, max and spend with rest status → HUD and rest-panel eligibility stay in sync. |

Gap size: M · Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### C11 Mnich: Harmonia, Serene, Battle Instinct

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/monk_virtues.rs:5` → `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/monk_virtues_fixtures.rs:35` real cast owner, `:324`/`:341` stance reload and `:759` live damage/refund. `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/battle_instinct_status.rs:79` composed status reply. | Native Monk slot through framed cast → durable stance/build plus exact Harmony/Serene/refund and Battle Instinct replies during and after combat. |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/battle_instinct_status.rs:87` checks stale item lease cannot query composed status. | Insufficient Harmony, invalid stance, wrong vocation, stale equipment and Serene break before cast → exact rejection/base behavior per gate and unchanged payment/refund state. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | NONE | — | Lose spender/stance reply during commit or replace session during Serene transition → one spend, one refund and persisted stance, old generation ignored. Rejoin during Battle Instinct → correct active bonus/expiry. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/monk_virtues_fixtures.rs:759` checks reference Tiger Clash damage band and `:779` refund/heal range through real cast. `:478` asserts integer-half Mantra projection. | Exact roll, Ascetic/Mantra and armor/defense order, Serene mob count/boundary and Battle Instinct expiry → deterministic live damage and skill values. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/local-status-flows/tests/play.rs:223` drives Battle Instinct status decode/queue and checks projected snapshot and panel. | Replay recorded Harmony fill/spend, Serene break and Battle Instinct enter/expire → HUD and skill display transition once per revision. |

Gap size: L · Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### C12 Modyfikatory czarów z ekwipunku

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/item_spell_augments.rs:5` and `:10` reach admitted cast. `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/parameter_spell_fixtures.rs:580` observes heal and adjusted cooldown, `:519` checks leech and `:548` PG training. Production cooldown caller `crates/gameplay/dispatch/src/gameplay_transport/native_combat_cast.rs:1453`. | Native equip then cast before/after unequip → exact updated outcomes, cooldown and durable resource/training through reload. |
| refusals (every refusal code/branch of the route) | NONE | — | Equip restriction or stale equip revision during augmented cast, cooldown and unsafe ally target → correct refusal/pending or clean base cast with no leaked augment. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/parameter_spell_fixtures.rs:499` checks duplicate replay and `:536` saves single mana training through PG owner. | Lose result between cast commit and equipment swap/reconnect → original result/heal/leech recovered exactly once, old generation cannot commit modifier. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/parameter_spell_fixtures.rs:519` asserts exact damage-linked leech and cap, `:597` checks shortened cooldown. | Reference multiple eligible items and matching/non-matching spell groups → exact stacking, crit/leech/target ordering and cooldown floor. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `crates/client-runtime/src/features/local-spell-action-bar/tests/bar.rs:3` checks the action-bar cooldown model used to display resulting timers. | Recorded equip, enhanced cast and removed augment → cooldown/vitals distinguish enhanced and base casts, with correct pending release. |

Gap size: M · Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### C13 Przywołańce, familiars i koniec właściciela

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/creation_vocation_entry.rs:812` drives familiar login and `:898` actual waiting-return owner with durable reread. `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/familiar_logout_reconciliation.rs:351` uses production logout and checks one clean end at `:484`. | Native player summon/familiar cast → live companion ownership and reply, PG familiar state and removal on logout/death/expiry in the same route test. |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/creation_vocation_entry.rs:808` checks revoked premium from live input owner and `:859` checks blocked return leaves durable state unchanged. | No room, summon limit, illegal summon species, inadequate level/premium and invalid controller scope → correct refusal and no power or mana debit. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/familiar_logout_reconciliation.rs:344` and `:459` exercise logout and grace resolution after an uncertain write and verify one clean end at `:484`. | Lose summon creation reply, reconnect/transfer then replay → no duplicate familiar, original receipt remains bound, retired owner cannot remove replacement. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | NONE | — | Reference vocation summon limits, familiar duration and inherited owner modifiers across spawn and return → exact timer/stats and cleanup order. |
| client side (feature test, wire-recorded fixture) | NONE | — | Native familiar cast and recorded appearances/departures → own companion is correlated to the correct entity generation, rendered, removed and restored from authoritative frames. |

Gap size: L · Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### C14 Doświadczenie, umiejętności, nauka czarów

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/automatic_spell.rs:57` applies PG XP and invokes level/vitals refresh which grants catalog rows. `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/skill_progress.rs:300` asserts wire progress reply. Training owner also reached through `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/ranged_attack.rs:996`. | Native hit/cast/kill → trained skill and XP threshold, one learned spell, durable reread and refreshed skills/catalog reply. |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/skill_progress.rs:104` checks capability and malformed input through wire. `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/automatic_spell.rs:76` denies stale grant writes. | Wrong-vocation, paid/quest-only learning, insufficient prerequisites and invalid reward bindings → exact route denial and no grant or XP mutation. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/automatic_spell.rs:71` retries durable award/refresh and checks identical learned rows and stale-generation rejection. | Disconnect at reward commit before level progress publication → one XP/training award and learn, catalog restored on rejoin. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/automatic_spell.rs:63` checks content eligibility through the grant owner. `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/skill_progress.rs:300` asserts scaled progress in the read model. | Independent Crystal/current vectors at consecutive XP and skill thresholds, including loyalty/base ordering and overflow carry → exact award and levels. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/local-status-flows/tests/play.rs:298` drives skills session panel and `apps/client/src/features/0287-actor-spell-catalog/tests/play.rs:24` delivers encoded catalog replacement and checks UI/logout. | Replay recorded before/after earned XP and automatic learning → updated trained/current levels and castable spell without duplicate entry. |

Gap size: L · Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### C15 Stamina łowiecka i premie doświadczenia

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/hunting_stamina.rs:9` → `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/hunting_stamina_fixtures.rs:301` drains real swings and reward owner then reads PG receipt/save at `:330` and `:367`. Reward path `crates/gameplay/dispatch/src/gameplay_transport/party_kill_settlement.rs:527`. | Native attack that crosses a stamina tier → assert XP and stamina in live reply, checkpoint and re-admission. |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/hunting_stamina_fixtures.rs:235` proves no stamina debit on nonlethal damage and `:363` checks restricted loot despite corpse creation. | Zero-XP, nonqualifying PvP and invalid/stale stamina write → no tick/debit and proper denial with unchanged XP and stamina. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/hunting_stamina_fixtures.rs:335` settles the same kill again and asserts no extra stamina spend. `:450` replays durable resting gain. | Lose kill payout/consumption ack and resume with new lease across checkpoint → exact one XP event and stamina debit, fenced old generation. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/hunting_stamina_fixtures.rs:333` and `:342` assert two minutes debited before 50% XP and `:363` asserts exhausted loot behavior. | Routed kill vectors around 840, 2340 and 2520 with Premium/free, starter bonus and party sharing → exact tier/multiplier and rounding after spend. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0199-cyclopedia-character/tests/navigation.rs:99` requests native GeneralStats and receives fake encoded stamina. | Replay recorded before/after stamina thresholds and rest gain → correct minutes, XP rate and tier UI across reconnect. |

Gap size: M · Owning test directory: `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`
