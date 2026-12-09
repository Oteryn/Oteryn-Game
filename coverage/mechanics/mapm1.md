| id | happy | refusals | hard | parity | client | gap size |
|---|---|---|---|---|---|---|
| C01 | PARTIAL | PARTIAL | PARTIAL | NONE | PARTIAL | L |
| C02 | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | L |
| C03 | PARTIAL | NONE | PARTIAL | PARTIAL | PARTIAL | L |
| C04 | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | L |
| C05 | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |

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
