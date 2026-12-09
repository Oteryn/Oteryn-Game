| id | happy | refusals | hard | parity | client | gap size |
|---|---|---|---|---|---|---|
| C19a | FULL | PARTIAL | PARTIAL | PARTIAL | FULL | M |
| C19b | PARTIAL | NONE | PARTIAL | NONE | NONE | M |
| C20a | FULL | NONE | PARTIAL | PARTIAL | FULL | M |
| C20b | PARTIAL | PARTIAL | PARTIAL | PARTIAL | FULL | M |
| C20c | PARTIAL | NONE | PARTIAL | PARTIAL | FULL | M |
| C20d | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| S08 | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | L |
| S13a | FULL | PARTIAL | NONE | PARTIAL | PARTIAL | M |
| S13b | PARTIAL | PARTIAL | NONE | PARTIAL | PARTIAL | M |
| S13c | FULL | PARTIAL | NONE | PARTIAL | FULL | M |

Statuses describe coverage verified by source inspection at base 16fe2d513bddc44394352cf46b08283604893f45. PARTIAL indicates an asserted slice of the aspect. NONE indicates no qualifying evidence identified for that aspect. PG cases were inspected without execution. For cadence-driven events, the happy path starts at the triggering event and ends at client publication. In-memory features are assessed against their authoritative owner state. Synthetic client replies establish feature coverage, with recorded server traffic tracked as a separate requirement within the client aspect.

### C19a Pierwszy plecak startowy

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | FULL | apps/game-server/src/qualification/client_phases/client_row_c19a.rs:19 checks the actual login inventory snapshot for item 2854. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/reaudit_starting_progression.rs:46 admits via crates/gameplay/dispatch/src/gameplay_transport/composed_admission/first_entry.rs:235 and verifies two PG container entries. apps/game-server/tests/support/item_loop_postgres_cases.rs:1193 drives the grant writer and checks the minted backpack slot. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | apps/game-server/tests/support/item_loop_postgres_cases.rs:1208 asserts NotAdmitted with unchanged PG footprint; :1238 verifies occupied slot skip. | Missing root interpretation -> RefusedStaleAuthority; missing definition or failed writer -> RefusedUnavailable, no inventory publication. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/reaudit_starting_progression.rs:61 repeats admission and asserts exactly three persisted instances. | Drop login reply after commit and reconnect -> same backpack identity; resume old generation -> fenced without another mint. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/reaudit_starting_progression.rs:53 pins exact rope then shovel, with one of each. | Compare backpack identity, slot and occupied-slot behavior against pinned Crystal first login. |
| client side (feature test, wire-recorded fixture) | FULL | crates/session/src/tests/e2e_c19a.rs:94 replays the captured join snapshot in Session::admit and checks exact installed inventory. apps/game-server/src/qualification/client_phases/client_row_c19a.rs:47 writes the live snapshot. | — |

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
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | FULL | apps/game-server/src/qualification/client_phases/client_row_c20a.rs:83 waits for real lethal combat and respawn, then :104 checks XP decreased through GeneralStats. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/scenarios/s3_death.rs:249 calls crates/gameplay/dispatch/src/gameplay_transport/composed_admission/death.rs:105 after lethal damage; :291 checks durable XP loss and :310 checks committed level installed. | — |
| refusals (every refusal code/branch of the route) | NONE | — | Trade transition or training flush failure -> Retry without loss; stale fence or unavailable writer -> no XP debit or success; missing progression binding -> no durable settlement. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/adventurer_blessing.rs:180 retries crates/gameplay/dispatch/src/gameplay_transport/pvp_death.rs:28 settlement and asserts same receipt and exactly one death row. | Lose post-commit progression update and reconnect -> same XP; stale generation cannot write or publish. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/adventurer_blessing.rs:152 pins exact loss and exemption examples at levels 20–22 through the death owner. | Pinned reference vectors for promotion, blessing totals, breakpoint rounding and low-XP clamp -> exact XP debits. |
| client side (feature test, wire-recorded fixture) | FULL | crates/client-ui/src/features/0199-cyclopedia-character/tests/e2e_c20a.rs:69 replays captured GeneralStats via apply_result and checks displayed XP/level before and after. apps/game-server/src/qualification/client_phases/client_row_c20a.rs:107 supplies live replies. | — |

Gap size: M · `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### C20b Śmierć: utrata przedmiotów i AoL

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/player_death_items.rs:175 drives crates/gameplay/dispatch/src/gameplay_transport/pvp_death.rs:28 → crates/gameplay/dispatch/src/gameplay_transport/player_death_items.rs:73 and checks drops, nested identity and AoL lifecycle in PG. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/scenarios/s3_death.rs:259 decodes real inventory publication after backpack loss. | Connected lethal combat with AoL and skull variants -> published inventory matches retained equipment and PG drops. |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/player_death_items.rs:154 verifies a failed drop blocks pending respawn consumption. | Wrong character, stale generation, invalid item selection and failed burn -> no unauthorized mutation and respawn remains pending. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/player_death_items.rs:169 recovers interrupted work with a rebuilt owner; :288 retries and asserts the receipt and footprint remain stable. | Lose inventory update after burn and advance generation -> successor sees one burn; stale owner cannot finish drops. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/player_death_items.rs:190 checks explicit exemption and full-loss branches through the item owner; ordinary draw expectations reuse production. | Independent donor draws per slot and blessing boundary -> exact drop identities and AoL consumption order. |
| client side (feature test, wire-recorded fixture) | FULL | crates/session/src/tests/e2e_c20b.rs:11 replays captured inventory via Session::apply_state_delta, asserts state and atomic malformed rejection. apps/game-server/src/qualification/client_phases/client_row_c20b.rs:17 reads the post-death inventory on real login. | — |

Gap size: M · `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### C20c Śmierć: błogosławieństwa i Twist of Fate

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/pvp_death.rs:54 invokes crates/gameplay/dispatch/src/gameplay_transport/pvp_death.rs:28 and :119 asserts PG retained regular shielding. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/scenarios/s3_death.rs:330 verifies PvE clears blessings. | Connected lethal PvP/PvE -> consumption report agrees with PG retained/consumed keys. |
| refusals (every refusal code/branch of the route) | NONE | — | Stale death fence, invalid blessing input and unavailable writer -> no new consumption or success report. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/adventurer_blessing.rs:177 verifies held blessings and :180 repeats settlement with a single durable occurrence. | Reconnect after Twist consumed before report -> one retained report; old generation cannot consume remaining blessings. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/pvp_death.rs:119 pins Twist-first PvP and crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/adventurer_blessing.rs:154 pins protected retention. | Pinned PvE with Twist, PvP without Twist and skull override -> exact consumed and retained sets. |
| client side (feature test, wire-recorded fixture) | FULL | crates/client-ui/src/features/0382-death-protection/tests/e2e_c20c.rs:33 decodes the captured reply and asserts the Twist notice. apps/game-server/src/qualification/client_phases/client_row_c20c.rs:22 queries the real latest receipt. | — |

Gap size: M · `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### C20d Śmierć: odrodzenie w świątyni

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | FULL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/character_home_town.rs:272 drives crates/gameplay/dispatch/src/gameplay_transport/composed_admission/death.rs:105 and verifies owner placement and PG temple coordinates at :299. apps/game-server/src/qualification/client_phases/client_row_c20d.rs:44 drives real lethal combat and asserts temple position with restored HP. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/player_death_items.rs:154 checks pending respawn cannot be consumed until drops finish. | Unreproducible temple cell, wrong occurrence, missing durable receipt or stale actor/fence -> stay dead, preserve pending record and publish no refill. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/character_home_town.rs:293 rebuilds the owner and reloads saved temple position; crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/player_death_items.rs:288 checks replay retains the same death record. | Disconnect after placement but before refill frame -> successor starts at temple with one settled receipt; obsolete generation cannot consume or publish. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/character_home_town.rs:272 pins citizen temple coordinates through the respawn owner; crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/scenarios/s3_death.rs:315 checks post-loss full pools. | Compare donor default and changed home-town fixtures and assert durable place → consume → refill ordering across a forced placement failure. |
| client side (feature test, wire-recorded fixture) | PARTIAL | apps/client/src/features/local-death-respawn/tests/play.rs:40 drives native death reset, suppresses queued commands, and re-enables input. crates/session/src/tests/e2e_c20d.rs:72 applies fixtures from observed temple/vitals re-encoded at apps/game-server/src/qualification/client_phases/client_row_c20d.rs:69. | Replay original spatial/vitals frames into the native reset plus movement path -> exact temple and no stale queued action. |

Gap size: M · `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### S08 PvP: czaszki, fragi i tryby

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | FULL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/pvp_live_fixtures.rs:918 runs serve_admitted with real intents, decodes replies and checks one PG frag at :1390. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/pvp_live/expert_cases.rs:191 sends mode changes through crates/gameplay/dispatch/src/gameplay_transport/connection/routing/combat_intent.rs:19 and asserts returned expert state. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/pvp_live/expert_cases.rs:148 checks unselected capability with no state emission; :224 checks black-skull rejection. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/pvp_live_fixtures.rs:1380 checks non-harm branches leave PG and HP unchanged. | Malformed mode and rate limit shared with legacy mode -> refused without update; busy holder/deadline -> rejected attack disposition; other owner error -> unregistered; add red/black threshold and world/mode/target restriction matrix. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/pvp_live_fixtures.rs:1320 replays a real cast and checks DuplicateReplay with no extra PG harm; crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/pvp_live/expert_cases.rs:238 refuses mismatched session. | Lose mode/death ack across reconnect -> same effective mode and exactly one frag/revenge record; stale connection cannot alter mode or award points. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/pvp_death.rs:62 pins 1000 points and seven-day revenge through crates/gameplay/dispatch/src/gameplay_transport/pvp_death.rs:28. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/pvp_live/expert_cases.rs:191 checks Hardcore/Optional overrides. | Pinned reference matrix for unjustified contribution splits, red/black thresholds and expiry, retaliation and mode precedence -> exact timers, points and skull deltas. |
| client side (feature test, wire-recorded fixture) | PARTIAL | apps/client/src/features/0087-pvp-expert/tests/play.rs:134 drives live client reducer with synthetic replies; apps/client/src/features/0134-party-skull/tests/e2e_s08.rs:98 runs the skull reducer with a capture-capable white-skull payload. | Replay captured mode override and skull progression -> correct final mode, white/red/black skull and stale generation ignored. |

Gap size: L · `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### S13a Czary drużyny: zasięg i odmowa

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | FULL | apps/game-server/src/qualification/client_phases/client_row_s13c.rs:226 drives real party invite, accept and cast, requiring Cast. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/party_buffs_fixtures.rs:466 drives the PG-backed roster read in crates/gameplay/dispatch/src/gameplay_transport/ordinary_combat/prepare.rs:276 and checks near/distant recipients. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | apps/game-server/src/qualification/client_phases/client_row_s13c.rs:196 asserts solo refusal with unchanged vitals and :244 asserts CoolingDown with unchanged vitals. | Party exists but only caster qualifies, stale/cross-Channel roster, or roster-read failure -> correct no-members/rejected result, zero spend and effects; test refusal before cooldown on failed qualification where applicable. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | NONE | — | Disconnect or move a member across range while roster is being read -> one coherent recipient snapshot; replay accepted cast -> no second install; old-generation cast after reconnect -> refused. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/spell/src/spell/party_tests.rs:333 exercises real spell resolution with 3D distance 36 included and 37 excluded. | Drive 36/37 including floor separation through production presence projection -> exact deterministic recipient set. |
| client side (feature test, wire-recorded fixture) | PARTIAL | crates/session/src/tests/e2e_s13a.rs:177 drives Session::cast_spell and checks refusal, no vitals delta and atomic malformed rejection. Qualification records decoded outcomes. | Replay original server refusal frames -> same disposition and unchanged vitals in the client stack. |

Gap size: M · `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### S13b Czary drużyny: koszt many

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | apps/game-server/src/qualification/client_phases/client_row_s13c.rs:235 sends a real cast and checks mana decreases. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/party_buffs_fixtures.rs:466 uses the real cast owner with PG-backed party. | Cast fixed and scaled spells for distinct roster sizes -> exact mana delta, charge belongs only to caster, retained outcome matches response. |
| refusals (every refusal code/branch of the route) | PARTIAL | apps/game-server/src/qualification/client_phases/client_row_s13c.rs:244 checks refusal on cooldown leaves vitals unchanged. crates/gameplay/spell/src/spell/party_tests.rs:371 checks insufficient mana in resolution. | Through the route, set mana 1 below the computed cost or overflow the cost -> appropriate refusal, no mana debit, condition or cooldown. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | NONE | — | Lose first cast ack, retry and reconnect -> one caster debit and one condition per eligible member; stale generation cannot spend. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/spell/src/spell/party_tests.rs:239 checks rounded cost 292 for three via real resolver and :333 checks 465 for nine via crates/gameplay/spell/src/spell/party.rs:76. | Drive exact-cost/one-short cases for fixed and scaled spells with current authored bases through dispatch -> independently computed costs. |
| client side (feature test, wire-recorded fixture) | PARTIAL | crates/session/src/tests/e2e_s13b.rs:116 drives Session::cast_spell, installs reduced mana and refuses a stale delta; it re-encodes server-observed vitals. | Original cast and vitals frames replayed to the native HUD -> exact lower mana and no second debit after duplicate reply. |

Gap size: M · `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### S13c Czary drużyny: efekty członków

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | FULL | apps/game-server/src/qualification/client_phases/client_row_s13c.rs:235 casts over the real connection and queries both peers. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/party_buffs_fixtures.rs:466 drives crates/gameplay/dispatch/src/gameplay_transport/ordinary_combat.rs:353 and :494 checks exact owner conditions; crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/party_effects_fixtures.rs:190 decodes projections for eligible and ineligible members. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | apps/game-server/src/qualification/client_phases/client_row_s13c.rs:244 checks cooldown refusal without a vitals change; crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/party_buffs_fixtures.rs:494 checks distant member receives no effect. | Party or actor replaced during staging, attachment failure or owner unavailable -> no partial installation and no spend; refusal on cooldown -> durations unchanged for every recipient. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | NONE | — | Drop ack and replay -> original durations/one debit; restart or reconnect a recipient mid-cast -> no ghost effect; new generation ignores stale install; legal recast replaces rather than stacks. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/party_buffs_fixtures.rs:499 exercises two-minute effects and pins shielding, skill and regen values in the production cast. | Compare tick timing, expiry and replacement/order with pinned current-reference samples under overlapping conditions. |
| client side (feature test, wire-recorded fixture) | FULL | crates/client-ui/src/features/0280-party-effects/tests/e2e_s13c.rs:57 feeds both live captures to PartyEffectsPanel::finish and asserts exact label, only the proper spell slot and invalid/refused preservation. apps/game-server/src/qualification/client_phases/client_row_s13c.rs:303 records both. | — |

Gap size: M · `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`
