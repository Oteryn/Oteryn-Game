| id | happy | refusals | hard | parity | client | gap size |
|---|---|---|---|---|---|---|
| W07 | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| W10 | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| W11 | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| W17 | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | L |
| W21 | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| ADD-0023 | PARTIAL | PARTIAL | PARTIAL | NONE | PARTIAL | M |
| ADD-0066 | PARTIAL | PARTIAL | NONE | NONE | PARTIAL | M |
| ADD-0083 | PARTIAL | PARTIAL | NONE | NONE | PARTIAL | M |
| ADD-0286 | PARTIAL | NONE | NONE | PARTIAL | PARTIAL | M |
| ADD-0287 | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| S12 | PARTIAL | PARTIAL | PARTIAL | NONE | PARTIAL | L |
| UI-CHARACTERS | PARTIAL | PARTIAL | NONE | NONE | PARTIAL | M |
| UI-LOGIN | PARTIAL | PARTIAL | NONE | NONE | PARTIAL | L |
| UI-MINIMAP | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| UI-OBJECT-OVERLAY | PARTIAL | PARTIAL | PARTIAL | NONE | PARTIAL | M |
| UI-PREFERENCES | FULL | PARTIAL | PARTIAL | NONE | FULL | S |
| UI-SPELL-BAR | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| UI-WORLD-VIEW | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| W14a | EXCLUDED | EXCLUDED | EXCLUDED | EXCLUDED | EXCLUDED | — |
| W14b | EXCLUDED | EXCLUDED | EXCLUDED | EXCLUDED | EXCLUDED | — |
| W14c | EXCLUDED | EXCLUDED | EXCLUDED | EXCLUDED | EXCLUDED | — |
| W14d | EXCLUDED | EXCLUDED | EXCLUDED | EXCLUDED | EXCLUDED | — |
| W14e | EXCLUDED | EXCLUDED | EXCLUDED | EXCLUDED | EXCLUDED | — |

Coverage reflects static inspection at the pinned base. FULL covers the applicable aspect, PARTIAL identifies a verified slice, and NONE means no qualifying assertion was found. Scripted peer replies exercise the client but do not establish recorded production-wire coverage. For projection-only or local features, the happy-path gap is evaluated at the feature’s actual state boundary.

### W07 Soulpit i Soul Core

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/soulpit_shared_entry/native.rs:234` drives `crates/gameplay/dispatch/src/gameplay_transport/soulpit.rs:67` → `crates/gameplay/dispatch/src/gameplay_transport/soulpit/entry.rs:19`, asserts committed USE, one core debit and instance rows at :254, then checks return at :568. | Actual client USE through admission and PG -> decoded scope barrier, core decrement, mastery and return. |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/soulpit_shared_entry/native.rs:239` asserts undersized room rejects without debit through `crates/gameplay/dispatch/src/gameplay_transport/soulpit/entry.rs:19`. | Wrong obelisk/core, wrong tile, occupied slot, stale handle and solo gate -> route refusal and zero spend. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/soulpit.rs:245` and :261 assert stale crafting USE preserves custody through `crates/gameplay/dispatch/src/gameplay_transport/soulpit.rs:67`; native timeout at `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/soulpit_shared_entry/native.rs:459` leaves zero rewards. | Lose entry ACK and reconnect -> one core debit and same instance; retry terminal kill across generation -> one mastery. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | `apps/client/src/features/0015-item-use/tests/play_additional.rs:56` exercises the Crystal core-on-obelisk and exit interaction order via `apps/client/src/features/0015-item-use/input.rs:10`. | Pinned reference wave counts, delays and mastery/reward values -> production encounter matches each boundary. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0015-item-use/tests/activity_scope.rs:84` and :110 use a duplex peer to assert targeting and rendering through `apps/client/src/play/activity_scope.rs:206`. | Record actual entry, refusal and exit frames -> correct scene and inventory after replay. |

Gap size: M · crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/

### W10 Hazard i Primal Ordeal

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/srvgap2_primal_chain.rs:198` sends the production boss lever routed through `crates/gameplay/dispatch/src/gameplay_transport/endgame_entry.rs:55`, asserts scope and PG hazard/quest settlement at :609 and terminal return at :688. | Real client lever then hazard-selection intent -> durable selection and decoded return/reply. |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/endgame_entry.rs:208` drives the native Primal lever through `crates/gameplay/dispatch/src/gameplay_transport/endgame_entry.rs:55`, asserts exact Level refusal and unchanged counters at :225. | Malformed and unknown boss, unqualified room, stale scope and invalid Hazard selection -> distinct refusal and no handoff/selection write. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/srvgap2_primal_chain.rs:688` asserts one automatic return and receipt after production death settlement through `crates/gameplay/dispatch/src/gameplay_transport/hazard.rs:140`. | Drop lever ACK, reconnect during combat, retry stale-generation selection -> same run and one unlock. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/srvgap2_primal_chain.rs:496` and :633 assert source warmup and 60-second exit policy via the native Primal owner. | Exercise crystal-beast cadence at min/max counts and Hazard damage/level formulas against pinned reference values. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0117-boss-encounter/tests/play.rs:118` exercises the shared boss feature and panel reducer `apps/client/src/features/0117-boss-encounter/protocol.rs:13`. | Record native Primal lever, Hazard selection and return -> current scope and levels display correctly. |

Gap size: M · crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/

### W11 Soul War i Rotten Blood

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/w11_world_journeys.rs:265` drives real lever exchange through `crates/gameplay/dispatch/src/gameplay_transport/endgame_entry.rs:55`, asserts handoff and return at :350 and one Rotten Blood outfit/receipt at :388; Soul War reward owner invoked at :378. | Client through live PG for both chains -> final reward and return decoded in the client. |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/w11_published_soul_war_lever.rs:195` asserts incomplete final chain refusal and zero handoffs through `crates/gameplay/dispatch/src/gameplay_transport/endgame_entry.rs:55`. | Malformed key, absent access, level threshold, stale generation and unavailable room for each family -> precise reason with state unchanged. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/w11_published_soul_war_lever.rs:157` stalls the actual Spite publication ACK, reads the durable result and retries at :187. | Disconnect in each final instance and replay reward after reconnect -> one chest/outfit, stale actor unable to settle. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/w11_world_journeys.rs:241` asserts final-before-chain denial then uses real levers in chain order; `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/soul_war_parity.rs:58` verifies activated profile data and counts only three exact Crystal matches. | Settle real boss fights with pinned HP, XP, taint timers and phase damage expectations, including explicit current-Tibia differences. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0117-boss-encounter/tests/activity_additional.rs:362` and :378 drive both successful scripted client chains through `apps/client/src/features/0117-boss-encounter/protocol.rs:13` and assert boss summaries at :455. | Record live wire chains -> redraw each phase and show a single final reward on reconnect. |

Gap size: M · crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/

### W17 Areny i Tibiadrome

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/reaudit_arena_lifecycle_fixtures.rs:460` asserts Drome entry and :1222 checks persisted wave progress through the arena owner, exercised at :1260. `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/arena_pit_item_reset.rs:430` and :474 exercise Svargrond wire entry and durable ground retirement via the same command owner. | Use actual client on published Svargrond and Drome routes -> paid entry, fight, result and durable claim decoded for both. |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/reaudit_arena_lifecycle_fixtures.rs:423` asserts unqualified Drome entry and :457 checks no fee burn through real arena dispatch. | Exercise insufficient gold, rank locked, occupied arena, premium gate, cooldown, full inventory, invalid reward and stale actor -> each refusal with no fee or reward change. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/reaudit_arena_lifecycle_fixtures.rs:1260` drives `arena_match_command` after Channel restart and asserts identical replay, one award and one mint at :1279–1302. | Disconnect in an active wave, drop paid Svargrond ACK and replay under a new generation -> one fee, correct run ownership, no double reward. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/w17_drome_native_wave.rs:13` uses a test creature table and actual composed wave tick (`crates/gameplay/dispatch/src/gameplay_transport/tibiadrome.rs:704`); `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/reaudit_arena_lifecycle_fixtures.rs:579` checks spawned wave. | Published native pool -> five qualified profiles with source health scaling, rotation rewards and threshold order. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0170-arena/tests/play.rs:134` asserts request bytes through the session loop; :189 verifies inventory-full feedback via `apps/client/src/features/0170-arena/protocol.rs:7`. | Record real admission, wave transitions and reward receipt -> correct panel phase and claim status. |

Gap size: L · crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/

### W21 Wybór trudności bossów

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/boss_activity/difficulty.rs:93` drives actual Start through `crates/gameplay/dispatch/src/gameplay_transport/boss_difficulty.rs:45`, checks the new instance and PG difficulty at :105–117, then asserts durable victory and next unlock at :128 and :145. Preview/cancel are exercised in `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/boss_difficulty.rs:154` and :317. | Drive actual client Start and return against the same qualified PG owner -> native panel and instance scope agree after decoding the receipt. |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/boss_difficulty.rs:109`, :190, :211, :265, :288 and :317 assert unavailable, conflict, no profile, missing, changed and closed via route/owner at `crates/gameplay/dispatch/src/gameplay_transport/boss_difficulty.rs:45`. `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/boss_activity/difficulty.rs:62` and :77 assert locked starts at difficulty 2 and 0. | Malformed request, stale fence and accepted profile with no room -> exact invalid/admission refusal and no instance. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/boss_difficulty.rs:132` asserts duplicate transport reply and one context; :185 checks same ID with different payload at the durable owner. | Lose Start ACK then reconnect -> one instance and stable receipt; old generation cannot start or cancel. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/boss_activity/difficulty.rs:47` and :145 assert 28 as profile maximum and one-step unlock after real defeat through `crates/gameplay/dispatch/src/gameplay_transport/boss_difficulty.rs:45`. This is production-profile behavior evidence. | Approved reference difficulty profiles -> independent HP, damage, reward scaling and unlock caps across several levels. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0225-boss-difficulty/tests/play.rs:102` submits admitted native commands through the form in `apps/client/src/features/0225-boss-difficulty/view.rs:10`. | Replay production window, preview and start exchange -> correct selected level and pending state after ACK loss. |

Gap size: M · crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/

### ADD-0023 Efekty, liczby obrażeń i dźwięki

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/spell_presentation_publisher_tests.rs:320` asserts the live publisher emits an ambient cue on zone change. The session writes through `crates/gameplay/dispatch/src/gameplay_transport/connection/serve/native_cues.rs:256`, called at `crates/gameplay/dispatch/src/gameplay_transport/connection/serve/refresh.rs:171`. | Live damaging cast -> stored damage and correlated ordered number/effect/sound frames received by the client. |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/connection/serve/native_cues.rs:520` asserts no presentation snapshots without capability at the snapshot producer :6. | Refused cast, failed commit and out-of-interest victim -> no success cue or private damage number. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/spell_presentation_publisher_tests.rs:329` checks wrong observer suppression and :337 checks ambient re-entry after publisher reset. | Drop action ACK and resume, then replay request under stale generation -> one durable damage application, no duplicate transient cue. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | NONE | — | Pinned source damage/heal colour, missile/effect/sound IDs and result/cue ordering -> exact frames for physical, elemental and heal events. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0023-presentation/tests/play.rs:83` and :193 exercise `apps/client/src/features/0023-presentation/protocol.rs:10`, asserting source/secondary cues and sprite expiry. | Production frame recording for damage, heal, combat sound and ambient switch -> expected glyphs/audio and no cross-floor cues. |

Gap size: M · crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/

### ADD-0066 Szczegółowe powody odmowy

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/refusal_detail.rs:165` serves a composed PG-backed session and :198 asserts exact refused door USE bytes with no movement through `crates/gameplay/dispatch/src/gameplay_transport/connection/serve/result.rs:231`. | Native STEP, USE and MOVE through live PG -> corresponding precise HUD text, followed by a successful action clearing it. |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/refusal_detail.rs:193` checks distant door USE with/without capability. `apps/client/src/play/refusal_details/tests.rs:177` checks detailed text via `apps/client/src/features/0011-world-interaction/protocol.rs:44`. | Table-drive server blocked, paced, locked, capacity, stale object/handle and invalid STEcrates/gameplay/dispatch/src/gameplay_transport/postgres_tests/USE/MOVE branches -> precise selected trailer and legacy payload otherwise. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | NONE | — | Lose refused ACK and retry after reconnect -> same detail for that intent, stale-generation reply ignored, no mutation. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | NONE | — | Compare mapped reasons and priority for simultaneously blocked/locked/out-of-range actions against pinned Crystal/current Tibia messages. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/play/refusal_details/tests.rs:115` drives native STEcrates/gameplay/dispatch/src/gameplay_transport/postgres_tests/USE and clears feedback on success; `crates/session/src/features/0004-item-view-move/tests.rs:123` asserts MOVE decode with a duplex peer. | Replay real STEcrates/gameplay/dispatch/src/gameplay_transport/postgres_tests/USE/MOVE result frames through the native HUD, including unnegotiated responses. |

Gap size: M · crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/

### ADD-0083 Bieżący świat i kanał gry

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/connection/tests/admission.rs:387` runs real serve with fixture authority and :405 asserts exact identifiers and premium byte from `crates/gameplay/dispatch/src/gameplay_transport/connection/serve/snapshot.rs:26`; composed identity source at `crates/gameplay/dispatch/src/gameplay_transport/connection/authority/composed.rs:493`. | Join real composed Channel with distinct IDs and premium configuration -> served identifiers displayed by client. |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/connection/tests/admission.rs:407` asserts unselected domain omitted at `crates/gameplay/dispatch/src/gameplay_transport/connection/serve/snapshot.rs:26`. | Selected capability with no authority snapshot -> serve closes without publishing misleading IDs; malformed replacement -> HUD clears safely. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | NONE | — | Reconnect after Channel switch and delay old snapshot -> HUD and party retain only the new Channel and correct World. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | NONE | — | Compare pinned World label and premium presentation to reference UI where applicable; explicitly pin Oteryn-only channel semantics. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0083-channel-list/tests/play.rs:17` drives the feature initializer and replacement at :26 via `apps/client/src/features/0083-channel-list/protocol.rs:3`, asserting premium text at :21. | Replay recorded join plus Channel switch frames -> correct current-Channel text and party channel. |

Gap size: M · apps/client/tests/

### ADD-0286 Nazwy widocznych postaci i stworzeń

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/entity_names.rs:50` uses the composed serve caller; :76 and :99 assert names from PG-backed player and spawned monster through `crates/gameplay/dispatch/src/gameplay_transport/connection/serve/snapshot.rs:280` → `crates/gameplay/dispatch/src/gameplay_transport/entity_names.rs:19`. | Join then walk into named player/monster/NPC range -> native client receives and renders matching labels on updates. |
| refusals (every refusal code/branch of the route) | NONE | — | Without 286, hidden target and missing/stale name authority -> names omitted or observation rejected per branch, with zero leakage. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | NONE | — | Despawn or reuse identity at new generation during reconnect -> old label disappears and the new actor never inherits it. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/entity_names.rs:99` asserts native profile name Rat reaches the wire through `crates/gameplay/dispatch/src/gameplay_transport/entity_names.rs:19`. | Pinned Crystal/current Tibia names for creature/NPC variants, truncation and visibility rules -> expected names on live projection. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0006-world-spatial-entities/tests/scene.rs:137` asserts Rat/forge glyphs and :159 clears off-floor names through `apps/client/src/features/0006-world-spatial-entities/scene.rs:294`. | Recorded initial/refresh/despawn entity frames -> native glyphs appear, change and clear at correct times. |

Gap size: M · crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/

### ADD-0287 Katalog znanych i dostępnych czarów

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/connection/serve/spell_catalog.rs:197` and :229 assert snapshot/replacement on the actual producer with fixture authority; `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/spell_catalog.rs:50` asserts granted knowledge reloads through real first-entry reconciliation. | Learn through live route -> PG grant, recomputed eligibility and native catalog replacement. |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/connection/serve/spell_catalog.rs:317` asserts unselected domain omitted by the producer at :24. | Selected initial query unavailable -> join fails closed; transient refresh unavailable -> last catalog retained, retry updates once. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/spell_catalog.rs:40` rebuilds runtime and :50 asserts durable grant restored through admission. | Lose grant reply and reconnect, then receive old-generation replacement -> one grant and latest catalog only. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/spell_catalog.rs:129` asserts native rune labels and :139 checks cost/target fields at projection `crates/gameplay/dispatch/src/gameplay_transport/spell_catalog.rs:123` and its catalog helpers. | Use pinned Crystal/current Tibia levels, mana, soul, cooldown groups and vocation eligibility as an independent served-catalog oracle. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0287-actor-spell-catalog/tests/play.rs:35` checks panel replacement and disconnect clear through `apps/client/src/features/0287-actor-spell-catalog/protocol.rs:46`. | Replay recorded grant, cooldown and catalog replacement frames -> stable slot binding and correct availability. |

Gap size: M · crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/

### S12 Raporty graczy, GM i analizery

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/player_report.rs:73` and :209 exercise `crates/gameplay/dispatch/src/gameplay_transport/connection/routing/player_report.rs:8`; :319 asserts exact persisted report queue. `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/staff/nx1_world/scenario.rs:130` drives signed inspect and replay through `crates/gameplay/dispatch/src/gameplay_transport/staff_tools.rs:165`. | Native report, GM sanction and analyser item lookup through live owners -> persisted report/audit, correct target outcome and readable client results. |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/player_report.rs:233`, :275 and :306 assert rate limit, self/duplicate/invalid report and capability refusal; `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/staff/nx1_ban.rs:234` asserts protected target through `crates/gameplay/dispatch/src/gameplay_transport/staff_tools.rs:165`. | Exercise missing conversation, authority outage, unsigned/wrong group, expired proof, stale target, wrong scope, invalid sanction duration and unavailable analyser query -> precise outcomes and no writes. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/player_report.rs:248` and :296 assert original durable reply and stale-fence rejection; `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/staff/nx1_native.rs:86` asserts exact signed replay with one audit/action. | Drop report/sanction ACK and reconnect or move target during moderation -> one queue/audit/effect, previous generation rejected; analyser resets once. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | NONE | — | Pinned reference report limits/reasons, staff privilege hierarchy and analyser accounting order -> independent route and panel expectations. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0076-player-report/tests/play_additional.rs:60` and :72 assert intent and displayed report ID via `apps/client/src/features/0076-player-report/protocol.rs:1`; `apps/client/src/features/0010-analyser/tests/play.rs:79` and :94 assert query/result via `apps/client/src/features/0010-analyser/protocol.rs:1`. | Record production signed GM result, report receipt and analyser update -> correct feedback and no stale panel state. |

Gap size: L · crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/

### UI-CHARACTERS Wybór postaci i kanału

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | `apps/client/src/features/local-character-selection/mod.rs:176` tests the production directory/roster join at :106, asserts labels and availability. Ticket validation in `apps/client/src/native_entry/authorize.rs:417`. | Feed owner roster and two live Channel choices through native picker -> chosen character and Channel match resulting ticket and Game admission. |
| refusals (every refusal code/branch of the route) | PARTIAL | `apps/client/src/features/local-character-selection/mod.rs:188` proves unavailable/missing-world rows are flagged by join at :106. | Click unavailable/missing World, choose mismatched ticket or stale Channel, and cancel picker -> no admission; correct recovery message. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | NONE | — | Directory rotates during choice, user double-clicks Play, or abandons queued attempt -> at most one current ticket is consumed and obsolete callbacks cannot enter game. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | NONE | — | Reference selector order, last selection and Pvcrates/gameplay/dispatch/src/gameplay_transport/postgres_tests/region labels -> expected roster ordering and safe defaults on native picker. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/local-character-selection/mod.rs:187` asserts the production `ChannelChoice::label` at :75 on a joined row. | Recorded directory/roster/ticket fixture -> native picker reflects status and enforces exact selected topology. |

Gap size: M · apps/client/tests/

### UI-LOGIN Natywne logowanie

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/connection/tests/admission.rs:171` drives the production bootstrap at `crates/gameplay/dispatch/src/gameplay_transport/connection.rs:1064` with fixture authority and asserts ServerAccepted at :189; `apps/client/tests/native_login.rs:55` checks native form submission. | Native sign-in via device/browser, roster choice and live Game PG admission -> one active session and initial playable snapshot. |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/connection/tests/admission.rs:199` asserts rejected/unavailable/premium produce no acceptance; `apps/client/tests/native_login.rs:8` checks invalid form and retry projection. | Cover expired/used ticket, queue full, malformed bootstrap, TLS failure, browser cancellation, revoked device and wrong Channel -> correct native feedback and no active leaked session. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | NONE | — | Lose ServerAccepted after durable commit; duplicate Submit or deliver stale IME completion after edit; reconnect rotates generation -> exactly one session and current form state. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | NONE | — | Pinned reference login and character-selection transition order -> observable accepted/refused phases, with Oteryn device flow expectations pinned separately. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/tests/native_login.rs:49`–:63 asserts persistence, pending, retry and connected message on the production form; Bevy entrypoint `apps/client/src/bevy_shell/login/submission.rs:16` remains outside that test. | Replay recorded login admission and refusal through the Bevy client -> pending state clears once and only successful generation enters play. |

Gap size: L · apps/client/tests/

### UI-MINIMAP Minimapa i nawigacja

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/world_map_domain_tests.rs:441` asserts map on join/step via `crates/gameplay/dispatch/src/gameplay_transport/connection/serve/snapshot.rs:590`; `apps/client/src/features/local-minimap/tests/play.rs:225` asserts click emits exact TargetWalk coordinates. | Click map with live client/PG -> route reaches destination, persists position and updates marker from authoritative steps. |
| refusals (every refusal code/branch of the route) | PARTIAL | `apps/client/src/features/local-minimap/tests/play.rs:239` asserts no command without capability and :335 rejects another floor; through production `PlayView::minimap_click`. | Live blocked, unreachable, out-of-bounds and wrong-floor target -> correct walk result and no movement. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/world_map_domain_tests.rs:466` exercises generation-2 domain-17 resume through `crates/gameplay/dispatch/src/gameplay_transport/connection/serve/snapshot.rs:590`; `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/autowalk.rs:1108` checks duplicate deferred MOVE keeps one walk. | Disconnect during actual minimap TargetWalk and drop final movement ACK -> resumed map agrees with committed position and old commands do not move actor. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | `apps/client/src/features/local-minimap/tests/play.rs:318` verifies zoomed coordinate projection and floor order through native minimap. | Independent reference palette, icon priority and zoom/coordinate scenarios -> exact native draws and destination. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/local-minimap/tests/play.rs:142` and :219 assert native live projection and target command gating. | Record live map+walk frames -> render fog/floor/movement coherently after reconnect. |

Gap size: M · apps/client/tests/

### UI-OBJECT-OVERLAY Znaczniki interaktywnych obiektów

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/world_map_domain_tests.rs:626` drives the real serve path with fixture Use outcome and asserts domain-2 snapshot/delta at :634 through `crates/gameplay/dispatch/src/gameplay_transport/connection/serve/snapshot.rs:38`. | Use actual door with live owner -> committed revision and only that marker updates in native scene. |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/world_map_domain_tests.rs:572` drives fail-closed conflicting domains and :581 asserts disconnection. :639 checks domain 17 omitted on the legacy overlay route through `crates/gameplay/dispatch/src/gameplay_transport/connection/serve/snapshot.rs:38`. | Overlay authority disappears at nonzero revision or old placement USE is refused -> no fabricated marker update; reconnect resyncs revision. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/world_map_domain_tests.rs:658` resumes revision 2 and `apps/client/src/features/local-world-object-overlay/tests/play.rs:70` validates replacement evicts stale markers through `apps/client/src/features/local-world-object-overlay/protocol.rs:21`. | Drop committed door ACK and replay request across generations -> one transition, one current marker and stale frames ignored. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | NONE | — | Pinned reference door and interactive object marker colours, placement and visibility precedence -> expected rendering for overlapping/floor cases. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/local-world-object-overlay/tests/play.rs:14` and :70 assert native marker addition and replacement via `apps/client/src/features/local-world-object-overlay/protocol.rs:4`. | Record real overlay and map-carried object updates -> same rendered marker state on their respective protocols. |

Gap size: M · apps/client/tests/

### UI-PREFERENCES Ustawienia lokalne i skróty

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | FULL | `apps/client/src/features/local-reference-preferences/tests/play.rs:263` drives the production PreferenceStore at `apps/client/src/features/local-reference-preferences/store/publication.rs:4`, commits rebind and scale, reloads at :281 and asserts changed input and rendering at :289–302. The durable boundary is the local file. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | `apps/client/src/features/local-reference-preferences/tests/play.rs:308` exercises production binding validation at `apps/client/src/features/local-reference-preferences/bindings.rs:114` and asserts invalid save preserves store at :338–351. | Submit conflicting shortcut and invalid import through the Bevy options panel -> visible error with current UI and saved settings preserved. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `apps/client/src/features/local-reference-preferences/tests/play.rs:125`–:154 drives production SettingsState across character switches, restart and failed save/backup restore. | Switch characters while a save is pending then restart -> saved edits land only in their original character profile. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | NONE | — | Compare reference keyboard presets, default binding precedence and layout choices with an independently pinned profile fixture. |
| client side (feature test, wire-recorded fixture) | FULL | `apps/client/src/features/local-reference-preferences/tests/play.rs:263` verifies restored bindings reach native input and UI-scale rendering. `apps/client/src/features/local-reference-preferences/tests/play.rs:221` exercises PlayView settings application directly. | Local setting changes use no wire fixture. |

Gap size: S · apps/client/tests/

### UI-SPELL-BAR Pasek czarów, odnowienia i zasoby

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/parameter_spell/cooldowns.rs:101`–:133 asserts real cast result and ordered cooldown update through `crates/gameplay/dispatch/src/gameplay_transport/connection/serve/cooldowns.rs`; `apps/client/src/features/local-spell-action-bar/tests/play.rs:240` asserts native slot dispatch and countdown. | Actual native slot cast through live PG -> committed mana/soul and decoded countdown and feedback in the same client. |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/connection/tests/spell_vitals.rs:271` asserts exact cooling-down and rejected cast frames through `crates/gameplay/dispatch/src/gameplay_transport/connection/serve/result.rs:247`; `apps/client/src/features/local-spell-action-bar/tests/play.rs:143` checks death gating. | No resource, unknown/unlearned spell, invalid target/direction and stale generation -> expected bar feedback and zero spend. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/parameter_spell/cooldowns.rs:190` and :244 assert new generation and retained cooldown on resume; `crates/gameplay/dispatch/src/gameplay_transport/connection/tests/spell_vitals.rs:281` checks fixture authority pays once on retry. | Lose ack after committed mixed slot action and resume -> no repeated item/cast spend or fallback; late frame for older generation ignored. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/parameter_spell/cooldowns.rs:126`–:133 asserts spell/group durations and first reply ordering in fixture path through `crates/gameplay/dispatch/src/gameplay_transport/connection/serve/cooldowns.rs`. | Reference independent per-spell resource costs, simultaneous group cooldown and client rounding across clock boundaries -> exact values and ordering. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/local-spell-action-bar/tests/play.rs:250` and :297 check last slot intent and rendered countdown via `apps/client/src/features/local-spell-action-bar/protocol.rs:7`. | Record real mixed-slot cast, refusal, sparse cooldown and vitals updates -> expected UI across resume. |

Gap size: M · apps/client/tests/

### UI-WORLD-VIEW Mapa serwera i widok świata

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/world_map_domain_tests.rs:437` drives join/STEcrates/gameplay/dispatch/src/gameplay_transport/postgres_tests/resume through `crates/gameplay/dispatch/src/gameplay_transport/connection/serve/snapshot.rs:590`; :469 checks door revision. `apps/client/src/features/local-world-view/tests/play.rs:39` asserts native map draw from a synthetic event. | Real client join and walk against composed world with durable state -> persisted position, correct rendered tile and wire origin. |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/world_map_domain_tests.rs:572` asserts incompatible overlay state disconnects without snapshot via `crates/gameplay/dispatch/src/gameplay_transport/connection/serve/snapshot.rs:38`. | Selected bundle snapshot owner unavailable, malformed map data and invalid item-handle update -> fail closed without partially replacing scene. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/world_map_domain_tests.rs:495` verifies increasing map revision on generation-2 resume and :1067 verifies floor replacement; `apps/client/src/features/local-world-view/tests/play.rs:187` asserts push/result order through `apps/client/src/features/local-world-view/protocol.rs:6`. | Drop replacement snapshot commit across reconnect during floor shift -> atomic new map, no old-floor or stale-generation data. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | `apps/client/src/features/local-world-view/tests/play.rs:4` tests own-floor draw restriction and :197 verifies replacement origin/floor rendering via `apps/client/src/features/local-world-view/view.rs:131`. | Pinned reference aware range, floor occlusion and object stack ordering -> matching edge and transition visuals. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/local-world-view/tests/play.rs:39` and :98 assert rendered replacement and removal of old geometry via `apps/client/src/features/local-world-view/view.rs:131`. | Replay recorded join, movement and floor-replacement frames through native renderer -> correct viewport and no stale tiles. |

Gap size: M · apps/client/tests/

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
