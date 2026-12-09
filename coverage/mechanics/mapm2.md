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
| S15a | PARTIAL | PARTIAL | PARTIAL | PARTIAL | NONE | M |
| S15b | PARTIAL | PARTIAL | PARTIAL | PARTIAL | NONE | M |
| W01c | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | L |
| W20b | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| M01 | PARTIAL | PARTIAL | PARTIAL | PARTIAL | FULL | M |
| M02 | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| M03 | PARTIAL | PARTIAL | NONE | PARTIAL | PARTIAL | M |
| M04 | PARTIAL | PARTIAL | NONE | PARTIAL | FULL | M |
| M05 | FULL | PARTIAL | NONE | PARTIAL | PARTIAL | M |
| M06 | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | L |
| M07 | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| M08 | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| M09 | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | L |
| M10 | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | L |
| M11a | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |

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

### S15a Ochrona po zalogowaniu

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/s15a_login_protection.rs:42 commits via composed admission, then asserts the real target protection owner crates/gameplay/dispatch/src/gameplay_transport/attack.rs:903 reads the clocked login window. | Fresh wire admission beside a live monster -> no monster target or damage through the deadline, then damage delta after expiry. |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/s15a_login_protection.rs:50 checks protected and eligible outcomes and verifies no outbound reentry gate. | Wrong actor or session, unpositioned actor and control loss without fight hold -> excluded from real monster acquisition; outside the window -> normal selection. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/channel_owner_auto_attack_tests.rs:703 asserts production target eligibility still respects the original login deadline while control is lost in fight. | Disconnect and resume before login expiry -> login clock neither resets nor vanishes; rejected old-generation admission cannot recreate protection. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/channel_owner_auto_attack_tests.rs:674 pins exact inclusive 10 seconds and next-microsecond expiry through crates/gameplay/dispatch/src/gameplay_transport/attack.rs:903. | Run the real AI acquisition tick on either side of the donor boundary, and verify the player's own attack remains available while protected. |
| client side (feature test, wire-recorded fixture) | NONE | — | Record real login followed by protected and expired ticks -> session stays undamaged until eligibility and applies the first valid HP delta. |

Gap size: M · `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### S15b Ochrona po ponownym połączeniu

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/channel_owner_auto_attack_tests.rs:638 loses/restores actual runtime control, then :654 drives crates/gameplay/dispatch/src/gameplay_transport/attack.rs:659 and observes ReentryProtected followed by Ok. | Start with a real admitted peer, disconnect and resume -> resumed attack reply is protected before four seconds and succeeds at expiry. |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/channel_owner_auto_attack_tests.rs:654 asserts gated intent does not install a target. | During actual resume, inbound monster hit and outbound melee/spell/condition routes respect their protection gates; stale control epoch cannot open the window. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/channel_owner_auto_attack_tests.rs:638 covers control-loss/restore predecessor and retry with a fresh attack intent at expiry. | Lose resume ack and replay the same claim -> one protection interval; superseded generation cannot install another or issue attacks. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/channel_owner_auto_attack_tests.rs:654 pins Oteryn's four-second boundary through the attack owner. | Compare the recorded reconnect policy with pinned Crystal/current reference behavior and assert any intentional differences through real admission. |
| client side (feature test, wire-recorded fixture) | NONE | — | Capture resumed connection and ReentryProtected followed by successful attack -> client clears pending attack, then accepts retry. Existing S15b client capture asserts logout InFight instead. |

Gap size: M · `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### W01c Ataki potworów

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | FULL | apps/game-server/src/qualification/client_phases/client_row_w01c.rs:30 drives a real spider encounter and asserts decreased HP from the wire. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/srx3_soul_war_attacks_fixtures.rs:251 checks source-callback HP settlement via crates/gameplay/dispatch/src/gameplay_transport/monster_profile_cycle/physical_spell/composed.rs:45. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/srx3_soul_war_attacks_fixtures.rs:230 runs the actual callback drain just before due time and asserts unchanged HP and cues. | Drive real callbacks with protected target, blocked LOS/range, despawned source, immunity, stale generation and unavailable write -> per-branch no harm or eligible retry with no early cue. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/srx3_soul_war_attacks_fixtures.rs:251 interrupts after canonical HP commit; :281 resumes and verifies no second application. | Disconnect after monster hit commit, resume on successor -> one health change and correct cue order; stale actor cannot receive retained damage. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/srx3_soul_war_attacks_fixtures.rs:230 checks due ordering and :272 pins a source roll bound through the callback owner. | Pinned ordered native slots, intervals/chances, signed damage and healing, range/area, effects and legacy-vs-native callbacks -> exact sequence through the runtime cadence. |
| client side (feature test, wire-recorded fixture) | PARTIAL | crates/session/src/tests/e2e_w01c.rs:54 applies real client ActorVitals decode and rejects malformed data atomically; qualification re-encodes the observed health at apps/game-server/src/qualification/client_phases/client_row_w01c.rs:61. | Replay original melee, spell and field combat frames -> exact HP and presentation order, no repeated effect. |

Gap size: L · `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### W20b Czary światła

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | FULL | apps/game-server/src/qualification/client_phases/full_e2ef7.rs:2493 drives real supported light casts and checks exact charged mana and light deltas from crates/gameplay/dispatch/src/gameplay_transport/composed_admission/world_map.rs:276; :2534 verifies fresh admission retains the condition and paid resources. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | apps/game-server/src/qualification/client_phases/full_e2ef7.rs:2515 asserts CoolingDown with unchanged vitals after a wire barrier. crates/gameplay/dispatch/src/gameplay_transport/actor_spell_commit_tests.rs:720 shows condition predecessor substitution cannot mutate HP or conditions. | Underlevel, non-premium strong light, insufficient mana and invalid active condition predecessor -> refusal, unchanged vitals and no light delta. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | apps/game-server/src/qualification/client_phases/full_e2ef7.rs:2531 reconnects with same state and paid mana; crates/gameplay/dispatch/src/gameplay_transport/actor_spell_commit_tests.rs:691 replays real joined commit without reinstalling light condition. | Drop cast reply during commit and resend on resumed transport -> one debit and unextended expiry; superseded generation cannot publish light. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | apps/game-server/src/qualification/client_phases/full_e2ef7.rs:2493 and :2576 drive exact level/color, mana and timed decay expectations for supported lights through real transport. | Overlap strong light with weaker light and let strong expire -> strongest current condition then fallback, with pinned per-tier timing/duration. |
| client side (feature test, wire-recorded fixture) | PARTIAL | crates/session/src/tests/e2e_w20b.rs:148 drives production entity delta reducer and checks visible level/color and malformed atomicity. apps/game-server/src/qualification/client_phases/client_row_w20b.rs:107 re-encodes observed appearance. | Feed original entity updates for overlapping light, decay and expiry into native renderer -> correct tint, level and eventual disappearance. |

Gap size: M · `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### M01 Ruch, autowalk, obrót i podążanie

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/autowalk.rs:457 drives real session route; crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/target_move.rs:140 asserts paced detour steps, :166 checks facing, :203 stop and :240 follow through crates/gameplay/dispatch/src/gameplay_transport/connection/serve/target_move.rs:68. | Disconnect after a settled step -> check PG last position and join snapshot agree with the last committed cell. |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/target_move.rs:272 checks lost target, no route and malformed payload; :406 rejects unselected capability. | Exceed rate or stale actor on turn/stop -> refusal without new motion; force path timeout -> disconnect and no orphan route; malformed follow-state query -> rejected. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/target_move.rs:92 resends intent and asserts DuplicateReplay and exact payload; :281 checks manual movement cancels queued walk. | Drop walk reply, reconnect mid-path -> only committed movement retained, old-generation turns/follows cannot move actor, accept fresh input. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/target_move.rs:140 asserts route avoids wall and steps are cardinal; crates/gameplay/dispatch/src/gameplay_transport/connection/serve/target_move.rs:115 clears attack for successful follow. | Pinned donor obstacle ties, diagonal pace, turn without step and target floor exit -> exact path, facing, attack-clear and stop ordering. |
| client side (feature test, wire-recorded fixture) | FULL | crates/client-runtime/src/features/0064-target-move/tests/e2e_m01.rs:9 feeds actual reply payloads into target-move decoding and compares visible results, with capture producer apps/game-server/src/qualification/client_phases/client_row_m01.rs:45. | — |

Gap size: M · `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### M02 Podejście do użycia i przesunięcia

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | FULL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/autowalk.rs:462 serves actual intents through crates/gameplay/dispatch/src/gameplay_transport/connection/serve/autowalk.rs:66 and :124; :935 asserts far USE walks around wall and commits, :950 asserts far MOVE after stepping, and :518 checks exactly one coin in durable backpack. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/autowalk.rs:1017 asserts unreachable TooFar and no way notice; :1103 checks removed source returns Stale and :1114 checks death cancels without another step. | Force route/precondition unavailable, stale generation or input denial in each pending USE/MOVE -> corresponding refusal, no final action or extra step; test holder-busy before and after a paced step. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/autowalk.rs:1103 duplicates pending MOVE without another walk; :680 verifies retained reconciliation and :719 resumes MOVE after interrupted mint including acknowledged-unknown paths. | Lose final successful transfer reply -> same moved result and one durable item on resume. Advance generation midway before USE target -> old action cannot toggle the door. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/autowalk.rs:935 asserts approach before action and :1017 asserts no-path feedback through real route. | Pinned Crystal approach samples for diagonal reach, source versus destination, cooldown and manual-step interruption -> exact stop distance and action order. |
| client side (feature test, wire-recorded fixture) | PARTIAL | crates/session/src/tests/e2e_m02.rs:78 drives session decoder through approach landing and atomic malformed rejection; apps/game-server/src/qualification/client_phases/client_row_m02.rs:62 observes real far USE and re-encodes its spatial state. | Original USE and MOVE result + movement frames -> native control shows terminal outcome once and no remaining pending action. |

Gap size: M · `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### M03 Schody, teleporty i blokada agresji

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | apps/game-server/src/qualification/client_phases/client_row_m03.rs:38 exercises real stair STEP and checks floor delta, then :68 asserts aggressive cast cooldown. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/floor_exhaust.rs:119 drives paced movement and checks exact stairs and same-floor teleporter positions via crates/gameplay/dispatch/src/gameplay_transport/paced_movement.rs:293. | Wire teleporter intent and reconnect -> durable landing state and returned spatial position agree; valid aggressive cast after lock succeeds. |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/floor_exhaust.rs:133 verifies CoolingDown and unchanged vitals before the boundary; :362 checks an exit into blocked teleport still arms the gate. | Unavailable or out-of-map destination, blocked landing and stale route -> no unintended floor/position update; while locked, check melee and rune branch codes and no expenditure. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | NONE | — | Disconnect between transition and publication -> successor sees a single landing and correct remaining lock; duplicate STEP or stale generation -> no second teleport or lock extension. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/floor_exhaust.rs:113 pins lock to movement commit timing and tests exact pre/post expiry through cast owner. | Use independently pinned reference time and displacement cases for stairs, teleports and safe-zone exit -> exact aggressive/nonaggressive order and no unintended lock. |
| client side (feature test, wire-recorded fixture) | PARTIAL | crates/session/src/tests/e2e_m03.rs:144 asserts floor change and cast refusal with no vitals delta via real Session step/cast; qualification re-encodes observations at apps/game-server/src/qualification/client_phases/client_row_m03.rs:76. | Original STEP, entity map and cooldown frames for stairs and teleport -> native prediction resets to exact landing and correct cast feedback. |

Gap size: M · `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### M04 Popychanie graczy i stworzeń

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/creature_push_fixtures.rs:492 serves real push requests through crates/gameplay/dispatch/src/gameplay_transport/creature_push.rs:16; :621 verifies creature and :660 verifies player displacement plus drowning owner state. apps/game-server/src/qualification/client_phases/client_row_m04.rs:244 checks real successful reply and observer update. | Push a player with a durable position binding into a field -> corresponding PG position/effect and observer/target publication. |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/creature_push_fixtures.rs:621 exercises Exhausted, NotPossible, OutOfReach, NotEnoughRoom and malformed Rejected; :605 tests NotMovable and :672 checks protection-zone exit. | NPC, dead/locked/stale issuer, map/lane unavailable and invalid frame -> correct refusal with unchanged actors; no-PvP boundary, diagonal player and busy target step -> branch-specific refusal and no effect. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | NONE | — | Lose successful push reply then retry/resume -> one relocation and field/trap callback; disconnect pusher or target mid-step -> old generation cannot push again or publish. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/creature_push_fixtures.rs:632 pins adjacency and occupancy; :660 verifies callback consequences through paced relocation. | Pinned donor timing/zone cases -> exact exhaustion boundary, target step-clock restart and condition/trap callback order. |
| client side (feature test, wire-recorded fixture) | FULL | crates/session/src/tests/e2e_m04.rs:39 drives real Session entity-delta application and :148 validates the original envelope. apps/game-server/src/qualification/client_phases/client_row_m04.rs:244 captures successful real observer delta. | — |

Gap size: M · `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### M05 Zwykłe drzwi i otwieranie

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | FULL | apps/game-server/src/qualification/client_phases/client_row_m05.rs:124 sends real USE open/close and requires resulting overlay replies. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/autowalk.rs:935 commits real bundle door USE through crates/gameplay/dispatch/src/gameplay_transport/composed_admission/objects.rs:403. Door pose is Channel owner state. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/autowalk.rs:1017 asserts an unreachable real USE returns TooFar with no movement. | Occupied doorway by actor, item or disconnected retained player -> Occupied, no revision bump; stale revision -> StaleState; unknown placement -> NothingToUse; invalid/dead actor or exhausted gate -> refusal and unchanged overlay. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | NONE | — | Lose successful ordinary door reply then resume/replay -> same returned pose and one revision advance; superseded generation cannot toggle. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | apps/game-server/src/qualification/client_phases/client_row_m05.rs:124 exercises both sampled plain door families and their revision order. | Pin donor appearance transitions and occupied precedence for ordinary families -> exact appearance, collision and revision across open/close. |
| client side (feature test, wire-recorded fixture) | PARTIAL | crates/session/src/tests/e2e_m05.rs:114 applies observed overlay payloads via production Session reducer, asserts four transitions and malformed atomicity. | Original bundle map delta for door open/close -> native interaction shows correct appearance and revision and never uses a stale handle. |

Gap size: M · `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### M06 Klucze i drzwi poziomu/zadania

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | FULL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/m06_keys_fixtures.rs:477 drives real key USE, asserts open pose/revision and :510 reads durable carried keys. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/m06q_quest_doors.rs:734 drives real PG-backed storage gate, :800 checks open/step and :2614 verifies actual progression-based level gate via crates/gameplay/dispatch/src/gameplay_transport/composed_admission/objects.rs:330. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/m06_keys_fixtures.rs:467 checks KeyMismatch and :531 checks Locked; crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/m06q_quest_doors.rs:734 checks missing storage and :2671 stale revision. | Foreign/vanished key, missing target or bad pin, out of reach, exhausted use and unavailable storage -> expected reply and no toggle/relocation; closure onto blocked displacement -> preserve pose/items. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/m06_keys_fixtures.rs:486 replays exact bytes without a second toggle and :495 rebuilds owner, retained Channel pose and PG key custody. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/m06q_quest_doors.rs:2665 checks level-door replay. | Lose reply between quest doorway step and displaced item publication, then resume -> one relocate/close across generations; stale connection may neither unlock nor close a successor's door. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/m06q_quest_doors.rs:2614 verifies real level boundaries and walk-through guard; crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/m06_keys_fixtures.rs:464 checks exact source appearance transition and wrong key. | Pin reference key/level/quest door ID families, item numbers, occupancy search order and already-open semantics -> exact transformation and close behavior. |
| client side (feature test, wire-recorded fixture) | PARTIAL | crates/session/src/tests/e2e_m06.rs:64 applies captured live overlay from apps/game-server/src/qualification/client_phases/client_row_m06.rs:120 and checks placement, state and invalid atomicity. | Capture keyed USE and quest-door enter/auto-close with wrong-key and missing-storage replies -> correct native feedback plus synchronized collision and pose. |

Gap size: L · `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### M07 Lina i wychodzenie z dziury

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | FULL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/vertical_move_fixtures.rs:1082 checks real USE outcomes through crates/gameplay/dispatch/src/gameplay_transport/item_craft.rs:242 → crates/gameplay/dispatch/src/gameplay_transport/item_craft/rope.rs:88; :1162 verifies ascended position and :1306 verifies durable pulled stack location/count. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/vertical_move_fixtures.rs:1076 checks Exhausted, :1137 interrupted control and :1146 ghost/reach refusals. crates/gameplay/dispatch/src/gameplay_transport/item_craft/rope_tests.rs:388 exercises stale/nonspot at the rope owner. | Unknown/lost custody or invalid pin, offered rope and blocked destination with all fallbacks exhausted -> no relocate or mint; assert route's exact refusal and correct fallback to other tool handlers. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/vertical_move_fixtures.rs:874 performs real resume after interrupted rope-item command and asserts retained reply/receipt and stable durable position. | Lose climb reply after local relocation, reconnect -> single floor change and cooldown; obsolete actor generation cannot republish a pulled player or close the door. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/vertical_move_fixtures.rs:1162 and :1297 assert exact climb/pull cells, fallback and creature-first selection through production owner. | Use independent source order fixtures for stacked items, simultaneous actors and all candidate landings -> correct chosen occupant and directional fallback. |
| client side (feature test, wire-recorded fixture) | PARTIAL | crates/session/src/tests/e2e_m07.rs:98 applies server-observed spatial output and asserts floor/position plus atomic invalid rejection. apps/game-server/src/qualification/client_phases/client_row_m07.rs:101 validates real USE and :148 writes a re-encoded spatial fixture. | Replay original rope USE replies and spatial frames for successful climb, pull and refusal -> native tool feedback and map state update once. |

Gap size: M · `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### M08 Łopata, maczeta, kosa, sierp, łom i kilof

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | FULL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/terrain_tool.rs:481 sends real tool USE, :530 asserts committed transform/revision/deadline in PG. Cases at :49–:105 supply concrete machete, scythe, sickle, crowbar and pick transforms. Caller crates/gameplay/dispatch/src/gameplay_transport/item_craft.rs:256 reaches crates/gameplay/dispatch/src/gameplay_transport/item_craft/terrain.rs:193. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/terrain_tool.rs:816 sends stale target revision and asserts StaleState and one prior receipt. | Missing/wrong tool, reserved item, unavailable inventory/index, stale fence, unsupported target and out-of-range tool -> assert exact refusal/fallback, no terrain/harvest mutation. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/terrain_tool.rs:642 replays a retained result with one receipt and :739 checks only one yield minted. :623 verifies receipt checkout blockage stays pending. | Lose USE ack between terrain commit and projection then resume with higher generation -> stable one transform/yield and old intent unable to mutate another cell. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/terrain_tool.rs:49 pins exact tool/item IDs in the common scenario; :773 advances durable staged regrowth through the production clock. | Pinned source tool/target and cooldown matrix, including shared multi-tool modes and seasonal harvest -> exact transforms, durations, yields and ordering. |
| client side (feature test, wire-recorded fixture) | PARTIAL | crates/session/src/tests/e2e_m08.rs:91 applies actual map snapshot/delta payloads and checks expected tile change. apps/game-server/src/qualification/client_phases/client_row_m08.rs:334 validates live use and transform and :411 records payloads. | Capture harvest and invalid tool cases -> native action consumes one result and shows matching inventory yield and tile state. |

Gap size: M · `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### M09 Łowienie ryb, skórowanie i zbieractwo

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | FULL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/standard_fishing.rs:199 sends real fishing USE and :251 verifies exact durable bait, rod and fish. :1119 runs gathering and :1133 asserts reply plus PG/visible transformation/yield through crates/gameplay/dispatch/src/gameplay_transport/item_craft.rs:200 and craft dispatch. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/standard_fishing.rs:233 asserts failed catch preserves bait and writes no craft; :1098 rejects trade-reserved sculpture input without a receipt. | Missing bait or skill, water out of season/depleted, already skinned corpse, invalid ownership, stale handle/fence, capacity/landing unavailable -> per-route code and no unauthorized yield/consumption. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/standard_fishing.rs:264 replays catch and asserts one fish/one receipt; :1073 injects lost sculpting ack and :1089 replays exact committed result. | Disconnect during catch and skin settlement after commit -> original outcome, one debit/yield/progression; old-generation retry and competing corpse action cannot reward twice. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/standard_fishing.rs:291 and :1133 drive literal corpse appearance/yield cases. :1362 checks sewer reset interval and nail consumption via PG. | Pin fishing skill-to-catch cutoffs, rare weights and bait priority plus knife/stake eligibility and each harvest tier -> exact deterministic draws, transformations and spending. |
| client side (feature test, wire-recorded fixture) | PARTIAL | crates/session/src/tests/e2e_m09.rs:52 exercises production session inventory decode and accepted/refused flow. apps/game-server/src/qualification/client_phases/client_row_m09.rs:407 checks actual fishing reply and matching counts, then re-encodes inventory at :344. | Replay original fishing, skinning and gathering frames into inventory/map UI -> correct matched transform and yield with no phantom award. |

Gap size: L · `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### M10 Pływanie, tonięcie, pułapki i pola

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | FULL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/underwater_drowning.rs:275 drives production STEP, :384 checks swim and restore spatial views, :764 checks underwater state and :811 trap hit, through crates/gameplay/dispatch/src/gameplay_transport/paced_movement.rs:293. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/field_runes.rs:144 runs routed field contact. apps/game-server/src/qualification/client_phases/client_row_m10.rs:76 asserts wire step and exactly 20 HP lost. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/underwater_drowning.rs:357 asserts ghost-mode Blocked, unchanged cell/outfit and feedback; :779 checks helmet suppresses drowning. | Refused movement callback, full occupied trap destination, blocked field and safe/no-PvP condition suppression -> unchanged position/HP or specified allowed effect with no unexpected resource spend. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/field_runes.rs:156 injects real field-owner commit interruption through field_case and checks hook reached. crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/underwater_drowning.rs:855 checks held trap state before retry in the movement owner. | Lose apply/publication ack after trap or drown tick then resume -> one committed damage and transform; stale generation cannot process prior callback, dry successor cannot keep drowning and repeated field tick cannot spend a second charge. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/underwater_drowning.rs:764 tests explicit water IDs, permanent outfit 267, water-to-water carry and exit; qualification asserts 20 HP drowning. | Pin all trap IDs/damage/decay and field step/periodic order, PvP immunity and diving equipment cases against source fixtures -> exact state, tick cadence and transforms. |
| client side (feature test, wire-recorded fixture) | PARTIAL | crates/session/src/tests/e2e_m10.rs:182 drives production ActorVitals client event and asserts HP/mana/revision and malformed rejection; qualification re-encodes observed vitals at apps/game-server/src/qualification/client_phases/client_row_m10.rs:49. | Replay original wet/dry outfit, trap transform and field/drowning frames -> native UI applies current effects exactly once and restores dry appearance. |

Gap size: L · `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### M11a Levitate: zmiana piętra czarem

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/vertical_move_fixtures.rs:1381 drives real spoken and parameter cast owners through crates/gameplay/dispatch/src/gameplay_transport/parameter_cast.rs:694, checks opposite floor moves at :1449 and mana at :1462. apps/game-server/src/qualification/client_phases/client_row_m11a.rs:19 captures live chat and published deltas. | Wire parameter cast both directions -> authoritative destination and paid mana match receipt, PG/relogin state and decoded reply. |
| refusals (every refusal code/branch of the route) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/vertical_move_fixtures.rs:1403 tests blocked relocation with Rejected, Poff, same cell and zero mana debit. | Bad direction, floor bound/occupancy/blocker, missing target tile, insufficient mana/cooldown and unavailable relocation authority -> expected response/feedback, unchanged position and no spend. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/vertical_move_fixtures.rs:1472 retries the same parameter cast and asserts identical result, vitals and destination. | Interrupt after relocation/payment commit then resume -> one floor change and 50 mana charged once. Older generation with retained proof -> cannot install or publish. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/vertical_move_fixtures.rs:1434 pins up/down destination vectors and exact 50 mana; :1418 checks feedback and effect. | Pinned Crystal/current samples for floor-change-allowed cells, projectile/solid blockers and edge floors -> exact accept/refuse geometry and cue/cost order. |
| client side (feature test, wire-recorded fixture) | PARTIAL | crates/session/src/tests/e2e_m11a.rs:49 applies re-encoded server-observed up/down spatial and vitals via real Session reducer, and checks invalid atomicity. apps/game-server/src/qualification/client_phases/client_row_m11a.rs:67 writes observations. | Replay original parameter cast and movement/vitals envelopes -> native panel shows failed direction feedback and accepted floor change without prediction residue. |

Gap size: M · `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

## Owner exclusions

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
