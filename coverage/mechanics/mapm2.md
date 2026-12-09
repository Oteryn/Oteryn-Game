| id | happy | refusals | hard | parity | client | gap size |
|---|---|---|---|---|---|---|
| C19a | PARTIAL | PARTIAL | PARTIAL | PARTIAL | NONE | M |
| C19b | PARTIAL | NONE | PARTIAL | NONE | NONE | M |
| C20a | PARTIAL | NONE | PARTIAL | PARTIAL | PARTIAL | M |
| C20b | PARTIAL | PARTIAL | PARTIAL | PARTIAL | NONE | M |
| C20c | PARTIAL | NONE | PARTIAL | PARTIAL | PARTIAL | M |

Statuses describe coverage verified by source inspection at base 16fe2d513bddc44394352cf46b08283604893f45. PARTIAL indicates an asserted slice of the aspect. NONE indicates no qualifying evidence identified for that aspect. PG cases were inspected without execution. For cadence-driven events, the happy path starts at the triggering event and ends at client publication. In-memory features are assessed against their authoritative owner state. Synthetic client replies establish feature coverage, with recorded server traffic tracked as a separate requirement within the client aspect.

### C19a Pierwszy plecak startowy

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/reaudit_starting_progression.rs:46 admits via crates/gameplay/dispatch/src/gameplay_transport/composed_admission/first_entry.rs:235 and verifies two PG container entries. apps/game-server/tests/support/item_loop_postgres_cases.rs:1193 drives the grant writer and checks the minted backpack slot. | First login -> decoded inventory includes the persisted backpack and opening it shows rope and shovel. |
| refusals (every refusal code/branch of the route) | PARTIAL | apps/game-server/tests/support/item_loop_postgres_cases.rs:1208 asserts NotAdmitted with unchanged PG footprint; :1238 verifies occupied slot skip. | Missing root interpretation -> RefusedStaleAuthority; missing definition or failed writer -> RefusedUnavailable, no inventory publication. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/reaudit_starting_progression.rs:61 repeats admission and asserts exactly three persisted instances. | Drop login reply after commit and reconnect -> same backpack identity; resume old generation -> fenced without another mint. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/reaudit_starting_progression.rs:53 pins exact rope then shovel, with one of each. | Compare backpack identity, slot and occupied-slot behavior against pinned Crystal first login. |
| client side (feature test, wire-recorded fixture) | NONE | — | Captured first-entry inventory and open-container replies -> equipped backpack opens with exact contents. |

Gap size: M · `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### C19b Startowy ekwipunek według profesji

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/reaudit_starting_progression.rs:181 admits vocation variants; :199 asserts item IDs, counts and slots in PG via crates/gameplay/dispatch/src/gameplay_transport/composed_admission/first_entry/starter.rs:175. | First login per vocation -> equipment and backpack replies match PG. |
| refusals (every refusal code/branch of the route) | NONE | — | Listed vocation missing pinned definition or grant rejected -> RefusedUnavailable; absent interpretation -> RefusedStaleAuthority; unlisted promoted vocation -> no legacy grant. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/reaudit_starting_progression.rs:203 repeats admission and checks unchanged item count after grant_starting_loadout. | Interrupt between backpack and profession grant -> reconnect completes kit once; stale generation cannot mint after lost reply. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | NONE | — | Assert independent Crystal item IDs, quantities, slots and grant order, including no kit for promotions and a current reference for Monk. The PG test derives expectations from the production table. |
| client side (feature test, wire-recorded fixture) | NONE | — | Captured starter inventory per vocation -> correct equipment slots and loose item counts. |

Gap size: M · `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### C20a Śmierć: utrata doświadczenia

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/scenarios/s3_death.rs:249 calls crates/gameplay/dispatch/src/gameplay_transport/composed_admission/death.rs:105 after lethal damage; :291 checks durable XP loss and :310 checks committed level installed. | Send lethal combat intent through the connection -> PG and post-respawn progression reply agree on lower XP and level. |
| refusals (every refusal code/branch of the route) | NONE | — | Trade transition or training flush failure -> Retry without loss; stale fence or unavailable writer -> no XP debit or success; missing progression binding -> no durable settlement. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/adventurer_blessing.rs:180 retries crates/gameplay/dispatch/src/gameplay_transport/pvp_death.rs:28 settlement and asserts same receipt and exactly one death row. | Lose post-commit progression update and reconnect -> same XP; stale generation cannot write or publish. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/adventurer_blessing.rs:152 pins exact loss and exemption examples at levels 20–22 through the death owner. | Pinned reference vectors for promotion, blessing totals, breakpoint rounding and low-XP clamp -> exact XP debits. |
| client side (feature test, wire-recorded fixture) | PARTIAL | apps/client/src/features/local-status-flows/tests/play.rs:335 exercises the live play queue and asserts synthetic SkillDisplay displays XP 5300. | Captured lethal-hit and post-respawn progression frames -> replace pre-death XP and level. |

Gap size: M · `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### C20b Śmierć: utrata przedmiotów i AoL

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/player_death_items.rs:175 drives crates/gameplay/dispatch/src/gameplay_transport/pvp_death.rs:28 → crates/gameplay/dispatch/src/gameplay_transport/player_death_items.rs:73 and checks drops, nested identity and AoL lifecycle in PG. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/scenarios/s3_death.rs:259 decodes real inventory publication after backpack loss. | Connected lethal combat with AoL and skull variants -> published inventory matches retained equipment and PG drops. |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/player_death_items.rs:154 verifies a failed drop blocks pending respawn consumption. | Wrong character, stale generation, invalid item selection and failed burn -> no unauthorized mutation and respawn remains pending. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/player_death_items.rs:169 recovers interrupted work with a rebuilt owner; :288 retries and asserts the receipt and footprint remain stable. | Lose inventory update after burn and advance generation -> successor sees one burn; stale owner cannot finish drops. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/player_death_items.rs:190 checks explicit exemption and full-loss branches through the item owner; ordinary draw expectations reuse production. | Independent donor draws per slot and blessing boundary -> exact drop identities and AoL consumption order. |
| client side (feature test, wire-recorded fixture) | NONE | — | Captured death/inventory stream -> removes committed losses and closes an obsolete backpack view. |

Gap size: M · `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### C20c Śmierć: błogosławieństwa i Twist of Fate

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/pvp_death.rs:54 invokes crates/gameplay/dispatch/src/gameplay_transport/pvp_death.rs:28 and :119 asserts PG retained regular shielding. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/scenarios/s3_death.rs:330 verifies PvE clears blessings. | Connected lethal PvP/PvE -> consumption report agrees with PG retained/consumed keys. |
| refusals (every refusal code/branch of the route) | NONE | — | Stale death fence, invalid blessing input and unavailable writer -> no new consumption or success report. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/adventurer_blessing.rs:177 verifies held blessings and :180 repeats settlement with a single durable occurrence. | Reconnect after Twist consumed before report -> one retained report; old generation cannot consume remaining blessings. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/pvp_death.rs:119 pins Twist-first PvP and crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/adventurer_blessing.rs:154 pins protected retention. | Pinned PvE with Twist, PvP without Twist and skull override -> exact consumed and retained sets. |
| client side (feature test, wire-recorded fixture) | PARTIAL | apps/client/src/features/local-status-flows/tests/play.rs:372 drives apps/client/src/features/0384-mechanics-status/protocol.rs:36; shared assertions at :126 and :141 check the synthetic Twist snapshot on acceptance and replay. | Replay captured mechanics-status replies -> correct consumption keys and one record per death. |

Gap size: M · `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`
