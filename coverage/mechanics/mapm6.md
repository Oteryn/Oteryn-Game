| id | happy | refusals | hard | parity | client | gap size |
|---|---|---|---|---|---|---|
| P04 | FULL | PARTIAL | PARTIAL | NONE | PARTIAL | L |
| P23a | EXCLUDED (owner) | — | — | — | — | — |
| P23b | EXCLUDED (owner) | — | — | — | — | — |
| P23c | EXCLUDED (owner) | — | — | — | — | — |
| W15a | FULL | PARTIAL | PARTIAL | NONE | PARTIAL | M |
| W15b | FULL | PARTIAL | PARTIAL | PARTIAL | NONE | L |
| W15c | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | L |
| W15d | PARTIAL | PARTIAL | PARTIAL | PARTIAL | NONE | L |
| ADD-0240 | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| P17 | FULL | PARTIAL | PARTIAL | NONE | PARTIAL | M |

Coverage mapped at `16fe2d513bddc44394352cf46b08283604893f45`. Read-only wire routes and live-only fan-out are assessed against their actual state owners. Client fixtures are identified by the exercised boundary. Parity requires assertions against reference behavior.

### P04 Zadania tygodniowe i bounty

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | FULL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/task_board.rs:1325` sends bounty claim, checks points and PG XP. `crates/gameplay/dispatch/src/gameplay_transport/task_board.rs:321` commits through the revision sequencer at `crates/gameplay/dispatch/src/gameplay_transport/task_board.rs:433`. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/task_board.rs:1347` asserts repeat claim code 2. At `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/task_board.rs:1362` the retired action is rejected and no-token reroll returns code 4 with identical custody. | Malformed action, wrong command/capability, absent catalogue, missing fence and failed receipt binding -> reject with no mutation. Exercise list/offer limits and wrong creature/selection -> exact refusal and unchanged board. Inject PG read failure and unavailable write -> respective rejection and unavailable handling. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/task_board.rs:230` drives live serve, disconnects after commit, resumes, checks exact result and one PG receipt. At `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/task_board.rs:1341` bounty replay preserves the reply and awards once. | Lose ack during paid reroll and weekly delivery -> original result after resume and a single debit/credit. Send pending paid intent with superseded generation -> old connection cannot charge. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | NONE | — | Use fixed reference snapshots at weekly reset, kill/XP breakpoints and talisman levels -> exact points, costs and reward order. Existing claim assertion derives expected XP from the loaded bounty. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0072-task-board/tests/play.rs:159` exercises `PlayLink::task_board_full_request` through the session and recorded peer commands, showing the delivery refusal and full board. The peer emits fixture replies. | Replay a server-recorded reset, daily claim and reroll exchange -> counters refresh, rejection leaves values unchanged, pending clears once. |

Gap size: L — `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### P23a Prey Hunting Tasks: wybór potwora

EXCLUDED (owner)

### P23b Prey Hunting Tasks: zabicia

EXCLUDED (owner)

### P23c Prey Hunting Tasks: nagrody

EXCLUDED (owner)

### W15a Dziennik zadań

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | FULL | `crates/gameplay/dispatch/src/gameplay_transport/quest_log_postgres_tests.rs:90` commits progress in PG then sends framed List/Quest through serve and checks domain 16 list and mission line at `crates/gameplay/dispatch/src/gameplay_transport/quest_log_postgres_tests.rs:151`. Route observes journal at `crates/gameplay/dispatch/src/gameplay_transport/connection/routing/quest_log.rs:55`. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/quest_log_postgres_tests.rs:122` exercises selected and unselected capability and checks domain output absence when unselected. | Third query in one second, malformed payload, unlisted quest, unloaded copy, invalid or over-quota mission pairs -> exact rejection and no tracker update. Include ListOnly with missing observation -> empty rejection. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `apps/client/src/features/0016-quest-log/tests/play.rs:102` sends tracking via PlayLink after auto-track, reduces a rejected reply, polls and reissues the intent. | Lose tracking ack and resume -> one consistent tracking set. Replay completed progress behind a newer snapshot -> no revision regression or repeated banner. Send old-generation Track -> tracking unchanged. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | NONE | — | Known quest start, stage change and completion from reference -> exact visibility, ordered missions and text. Free/premium tracker limits -> exact cutoff behavior. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0016-quest-log/tests/play.rs:102` checks protocol payload and state during refusal recovery through the real PlayLink and outbox. | Feed server-recorded list, detail and mission-track exchange -> visible missions and pinned tracking match the server projection. |

Gap size: M — `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### W15b Skrzynie nagród zadań

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | FULL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/m35_claim_sets.rs:1114` sends retained world-object USE, checks committed and PG reward/quest/obligation counts. `crates/gameplay/dispatch/src/gameplay_transport/composed_admission/objects.rs:498` reaches chest mint owner. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/m35_claim_sets.rs:1125` asserts fresh repeat NothingToUse. `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/quest_chest_postgres_tests_fixtures.rs:213` checks no room and zero receipt/reservation. | Wrong world, dead actor, active trade, out of range, floor mismatch and stale target -> exact dispositions and floor detail with no mint. Fail mint or quest participant writes -> no partial reward or orphaned claim. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/m35_claim_sets.rs:1114` duplicates same intent and asserts one claim and consumed obligation. | Drop reply after mint before quest projection -> reconnect recovers same response, one reward and one journal credit. Simultaneous choices under a shared marker -> one mint. Old-generation retry -> no new claim. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/m35_claim_sets.rs:275` identifies Goblin Temple; the scenario checks literal source bag inventories in both claim orders at `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/m35_claim_sets.rs:1338`. | Source-pinned catalogue cases -> exact slot order, nested attributes, shared-storage behavior and legacy key provenance. |
| client side (feature test, wire-recorded fixture) | NONE | — | Click actual quest chest in client and replay captured USE/inventory/journal frames -> one reward projection. No-room reply -> visible reason and no inventory change. |

Gap size: L — `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### W15c Zadania Grizzly Adamsa

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/grizzly_npc/progression.rs:11` starts task via wire, seeds completed kills, then reports and checks durable points and XP at `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/grizzly_npc/progression.rs:41`. `crates/gameplay/dispatch/src/gameplay_transport/npc_command/grizzly.rs:624` commits through progression owner. | Run NPC acceptance -> authoritative party kill credit at cap -> report -> boss entitlement and reward in one unseeded journey. |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/grizzly_npc/progression.rs:75` injects live facts read failure and verifies terminal refusal and zero completion receipts. | Table-drive premium, rank, level, not joined, active-task cap, repeat cap, already started, incomplete kills, no boss points and boss active -> exact dialogue per `@D/npc_command/grizzly.rs:419` and unchanged state. Invalid range/NPC or stale fence -> reject without spending. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/grizzly_npc/progression.rs:41` repeats report and at `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/grizzly_npc/progression.rs:144` observes one XP and one quest receipt. | Lose report/paid boss ack then reconnect -> one reward/debit and recovered dialogue. Old generation reports after new admission -> zero additional XP or boss points. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/grizzly_npc/progression.rs:118` asserts promotion must precede completion of the second ready task, and level-50 promotion value. At `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/grizzly_npc/progression.rs:49` PG XP increases by literal 800. | Reference task catalogue -> all level bands, thresholds, point/XP schedule, repeat limits and boss point exchanges match fixtures. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0003-npc-service/tests/play.rs:195` checks real NPC feature submit and delayed projection after close. The NPC reply reducer renders its tab at `apps/client/src/features/0003-npc-service/tests/play.rs:157`. | Play captured Grizzly acceptance, reward and refusal frames -> correct conversation and journal display. |

Gap size: L — `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### W15d Wykonywalne scenariusze zadań

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/paradox_tower_journey_fixtures.rs:860` drives final native USE, checks PG completion, reward and journal. `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/threatened_dreams_journey.rs:351` drives item-on-object and checks durable stages and consumption. World-object routing calls callbacks at `crates/gameplay/dispatch/src/gameplay_transport/composed_admission/objects.rs:605`. | Cover remaining catalogue chains from first trigger to finale, e.g. multi-actor gate progression -> eligible members receive correct final progress, ineligible member gets none. |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/paradox_tower_journey_fixtures.rs:843` asserts Talon forfeiture rejects chest, leaves inventory unchanged and does not complete. | Wrong tool, wrong stage, occupied destination, out-of-cohort actor, insufficient offerings and stale overlay -> assert route-specific refusal, no debit or teleport, no phantom journal progress. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/paradox_tower_journey_fixtures.rs:874` reopens wire with retained continuity and checks same chest result and single reward. `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/threatened_dreams_journey.rs:375` covers book-use replay. | Disconnect during paid callback and resume with lost ack -> one offering debit and one transition. Competing actors activate same resettable gate -> bounded cohort, consistent reset. Old generation -> cannot resume another actor's pending use. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/paradox_tower_journey_fixtures.rs:836` pins the west approach, forfeiture tile and 32 Talons against the source-derived journey. Threatened Dreams pins stage order and book consumption at `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/threatened_dreams_journey.rs:360`. | Fixture each remaining journey from its source -> exact route conditions, reward quantities and ordering, including alternative outcomes. |
| client side (feature test, wire-recorded fixture) | NONE | — | Run an actual scenario through native movement, NPC and USE with recorded server replies -> correct gate, dialogue, inventory and final journal. |

Gap size: L — `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### ADD-0240 Czat drużynowy

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/party_chat_fixtures.rs:134` sends through serve to PG relay and checks member delivery via production egress owner. `crates/gameplay/dispatch/src/gameplay_transport/guild_chat/wire.rs:66` dispatches party intent, `crates/gameplay/dispatch/src/gameplay_transport/guild_chat/party.rs:45` qualifies PG membership. | Drive relay listener into recipient serve and decode recipient frame -> each eligible session gets one party line. Current test delivers decrypted relay line to the owner directly. |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/party_chat_fixtures.rs:202` checks departed sender NotAllowed and suppressed egress. | Malformed or unselected party intent and stale sender fence -> rejection. Mute and flood limit -> exact disposition/wait. Missing relay or unavailable PG -> ChatUnavailable and zero delivery. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/party_chat_fixtures.rs:150` uses PG barrier to prove replay does not send twice, then rejects stale and unnegotiated recipients at `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/party_chat_fixtures.rs:180`. | Lose send ack and reconnect -> one publish and recovered disposition. Replace sender generation before replay -> stale transport cannot publish. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/party_chat_fixtures.rs:195` asserts regular member can send, plus departure visibility at line 207. | Reference room lifecycle -> verify open availability, membership scope and mute/exhaustion ordering against captured behavior. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0240-chat-party-room/tests/play.rs:120` drives real composer and reduces results, clearing only accepted unedited drafts. Fixture rejection preserves wait at `apps/client/src/features/0240-chat-party-room/tests/play.rs:164`. | Replay recorded recipient wire and reconnect history -> actual party tab shows only current permitted lines and preserves unsent draft. |

Gap size: M — `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### P17 Zgody i listy Exiva

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | FULL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/parameter_spell/exiva_settings.rs:149` opens via wire, edits and checks PG revision and read-back/cast result. `crates/gameplay/dispatch/src/gameplay_transport/connection/routing/exiva_settings.rs:5` dispatches to transaction at `crates/gameplay/dispatch/src/gameplay_transport/exiva_settings.rs:74`. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/parameter_spell/exiva_settings.rs:348` asserts bad flags, unknown player and missing capability reject without revision change. | Malformed opcode, unresolved name, full list, invalid guild and unavailable checkout or stale fence -> expected rejection or pending result with unchanged preferences. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/parameter_spell/exiva_settings.rs:177` commits then replays on new wire, reaches durable replay directly and checks one revision per edit. | Drop ack after commit, resume via route -> same result and unchanged revision. Reuse command id with changed intent or obsolete generation -> no re-edit. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | NONE | — | Run reference permission precedence matrix across PVP mode, war, allow-all, guild, party, VIP and named player -> pinned allow/deny precedence and options wire order. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0147-exiva-settings/tests/play.rs:94` exercises PlayLink open, add by name, remove and list requery through session queue with recorded calls. | Replay server-recorded permission flags and guild edit followed by failed refresh -> panel shows saved edit and retry state. |

Gap size: M — `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`
