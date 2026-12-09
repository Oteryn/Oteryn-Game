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
| S01 | FULL | PARTIAL | PARTIAL | NONE | PARTIAL | L |
| S02 | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| S03 | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | L |
| S04a | PARTIAL | PARTIAL | PARTIAL | NONE | PARTIAL | M |
| S04b | PARTIAL | PARTIAL | PARTIAL | NONE | PARTIAL | L |
| S04c | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| S06 | PARTIAL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | L |
| S11 | FULL | PARTIAL | PARTIAL | NONE | PARTIAL | M |
| S14a | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| S14b | FULL | PARTIAL | PARTIAL | NONE | PARTIAL | M |
| S14c | FULL | PARTIAL | PARTIAL | PARTIAL | PARTIAL | M |
| S17a | EXCLUDED (owner) | — | — | — | — | — |
| S17b | EXCLUDED (owner) | — | — | — | — | — |
| S17c | EXCLUDED (owner) | — | — | — | — | — |
| S18 | PARTIAL | PARTIAL | NONE | PARTIAL | PARTIAL | M |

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
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/grizzly_npc/progression.rs:75` injects live facts read failure and verifies terminal refusal and zero completion receipts. | Table-drive premium, rank, level, not joined, active-task cap, repeat cap, already started, incomplete kills, no boss points and boss active -> exact dialogue per `crates/gameplay/dispatch/src/gameplay_transport/npc_command/grizzly.rs:419` and unchanged state. Invalid range/NPC or stale fence -> reject without spending. |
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
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/party_chat_fixtures.rs:134` sends through serve to PG relay and checks member delivery via production egress owner. `crates/gameplay/dispatch/src/gameplay_transport/guild_chat/wire.rs:66` dispatches party intent, `crates/gameplay/dispatch/src/gameplay_transport/guild_chat/party.rs:45` qualifies PG membership. `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/private_messages.rs:118` also drives live listeners across channels and checks recipient owner dequeue. | Serve recipient wire and decode party delta -> exactly one visible line for eligible recipient. |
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

### S01 Drużyna i wspólne XP

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | FULL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/party_membership_fixtures.rs:622` sends Query/Accept then verifies a cold owner reloads roster and leader at `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/party_membership_fixtures.rs:684`. Route calls owner at `crates/gameplay/dispatch/src/gameplay_transport/connection/routing/party.rs:14`. Real kill fixture checks PG shared awards at `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/party_xp_fixtures.rs:1663`. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/party_membership_fixtures.rs:574` checks stale fence and revoked invite; at line 675 checks NotLeader and at line 732 LogoutBlocked. | Malformed command, absent capability, self/unknown target, already grouped invitee, full roster, invalid succession handle and unavailable write -> exact route outcomes, no extra members or receipt effects. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/party_membership_fixtures.rs:732` checks durable replay preserves refusal after combat lock expires. Old item fence is refused at line 578. | Lose Accept or Pass ack after commit -> resume returns same roster once. Kill crosses session/node handoff -> one shared award per eligible member even if original client retries. Concurrent invites/accepts to different parties -> at most one roster membership. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | NONE | — | Reference goldens at level-ratio, distance and inactivity boundaries and with vocation mixes -> exact shared bonus and rounding order. Existing XP matrix pins Oteryn outputs. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0042-party/tests/play.rs:332` exercises real list command queue and panel selection, sorting and visible vitals after reply. | Record invite/accept/pass and shared-XP shield updates from server -> roster, authority controls and share status recover after reconnect. |

Gap size: L — `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### S02 Tarcze drużyny i zasady agresji

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | FULL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/party_skull_fixtures.rs:159` sends capability 134 query through serve, checks snapshot revision and expected reply/icons. PG membership and seeded aggression drive shield changes at `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/party_membership_fixtures.rs:605`. Route projects and filters visible icons at `crates/gameplay/dispatch/src/gameplay_transport/connection/routing/party_skull.rs:20`. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/connection/routing/party_skull/tests.rs:48` runs real route with fake authority and asserts unsupported capability and malformed requests. PG aggression prevents acceptance at `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/party_membership_fixtures.rs:614`. | Holder contention/deadline -> Busy payload, other durable error -> generic rejection. Nonvisible and stale entities -> omitted or rejected as appropriate with no leaked PvP state. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/party_skull_fixtures.rs:219` exercises observation of replaced aggression situations through wire, asserting new situation identities. Client stale projection coverage at `apps/client/src/features/0042-party/tests/play.rs:108`. | Drop icon or own-PvP reply and resume during party leadership change -> authoritative newest shield/status without duplicate updates. Old connection query -> no new PvP response. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/party_membership_fixtures.rs:638` pins member/leader shields and inactive shared-XP blink values on real wire. | Reference parity for aggression expiration, unjustified kill thresholds, incoming/outgoing skull precedence and party exceptions -> exact state and timing. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0134-party-skull/tests/play.rs:139` drives native input through recording peer and asserts decoded summary and refusal recovery. | Feed recorded query and push from same live session in either order -> visible entity skull and shield converge without flashing back. |

Gap size: M — `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### S03 Gildie, bank i wojny

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | FULL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/guild_wire.rs:214` sends Found, checks result/revision and persists roster readback. `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/guild_bank.rs:262` checks settled wire deposit and balances. `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/guild_war_fixtures.rs:315` observes war escrow and activation. `crates/gameplay/dispatch/src/gameplay_transport/connection/routing/guild.rs:39` routes to handlers selected at `crates/gameplay/dispatch/src/gameplay_transport/guild_intent.rs:32`. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/guild_wire.rs:261` asserts leader cannot leave and noninvitee cannot join. `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/guild_bank.rs:224` verifies insufficient funds and audit rollback. War wrong access rejects at `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/guild_war_fixtures.rs:823`. | Cover malformed/capability errors across bank and war, stale leadership and unavailable reads versus writes -> exact reject or unresolved semantics. Rank-improper withdraw/disband and stale war state -> no balance, escrow or roster mutation. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/guild_wire.rs:232` replays founding including replacement bytes. `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/guild_bank.rs:262` checks deposit replay; `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/guild_war_fixtures.rs:344` checks accept replay with an unchanged receipt count. | Lose bank withdrawal or escrow settlement ack across node handoff -> same result and one debit/payout. Race former leader after generation/role change -> old request cannot transfer funds. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/support/guild_war_fixtures.rs:329` checks next-save activation and literal seven-day duration in PG. | Reference rank permissions, fee, stake return, frag eligibility, kill limit and timeout tie-break -> exact payouts and terminal reason. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0040-guild/tests/play.rs:153` drives session controls and verifies guild membership affects roster and room access. | Replay server-recorded balances, ledger pages, war declaration and settlement -> panel amounts and war state agree with PG, refusals retain prior view. |

Gap size: L — `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### S04a VIP, grupy i obecność

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/vip/scenario.rs:115` runs wire Add, consent, privacy and group edits with projected state reads. `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/vip_presence.rs:116` uses real publication/refresh and PG presence read. VIP route delegates at `crates/gameplay/dispatch/src/gameplay_transport/connection/routing/vip.rs:13`. | Drive full target login through recipient serve -> presence delta and correct alert after committed consent, including hidden and logout transitions. |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/vip/scenario.rs:449` checks absent capability rejects; `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/vip_presence.rs:134` checks stale readers and unnegotiated presence suppression. | Malformed edit/group payloads, unknown account/entry, full contact/group cap, expired or foreign consent and unavailable observation -> exact response and unchanged list. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/vip/scenario.rs:115` checks replay with altered bytes. `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/vip_presence.rs:199` checks unavailable refusal replay leaves revision and receipt count stable after listener recovery. | Lose ack during successful consent and reconnect with old writer still active -> one consent and no duplicate presence alert. Rapid hide/show plus expired relay status -> stale hint cannot override last committed preference. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | NONE | — | Compare source contact/group limits, sort order, icon range and presence privacy/notification rules -> exact boundary outcomes. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0043-vip/tests/play.rs:94` sends shortcut and add through PlayLink and session, asserts panel shows Alice. | Replay server-recorded presence and group changes after reconnect -> privacy and notify settings drive exact alert/display, expired updates are ignored. |

Gap size: M — `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### S04b Wiadomości i kanały prywatne

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/private_messages.rs:103` drives direct tell through wire and PG relay to another owner's dequeue. `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/private_channel_world.rs:130` drives private-room speech via real dispatch at line 233 and checks one PG receipt. `crates/gameplay/dispatch/src/gameplay_transport/guild_chat/wire.rs:102` delegates private-channel owner, local/tell handling follows. | Drive both private-channel lifecycle and cross-node tell through actual sender/recipient framed serve -> correct target lines and channel projections. |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/private_messages.rs:139` checks offline grace returns NotOnline and produces no publish. `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/private_channel_world.rs:157` checks NotInvited and RoomNotOpen on real dispatch. | Unsupported capability, malformed PM, cross-world same-name recipient, missing relay, staff mute and closed/exhausted room quota -> exact statuses and no publish, receipts only as specified. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/private_channel_world.rs:130` tests durable send replay, stale egress reader and one receipt. At line 169 owner closure and reused room ID retain no stale lines. `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/private_messages.rs:103` checks tell replay emits one relay notification. | Lose ack during room create/invite and reconnect before expiry -> original reply and one room/invitation. Drop tell ack during cross-node reconnect -> at most one delivery and stale session cannot consume new queue head. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | NONE | — | Reference create premium gate, invitation limits, close-on-owner-leave and tell visibility order -> exact recipient set and messages. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0080-chat-private-channel/tests/play.rs:157` runs feature session and records join/send/create/invite/exclude/leave/list, asserting decoded conversation and own room. | Replay server-recorded direct-message and private-room recipient frames including exclusion -> separate correct tabs and unread state. |

Gap size: L — `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### S04c Kanały publiczne i wyciszenie

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/public_channels.rs:283` drives framed room open and Help mute/unmute through dispatch, checks persisted deadlines and speech refusal. Production chat dispatch calls public preflight at `crates/gameplay/dispatch/src/gameplay_transport/guild_chat/wire.rs:61`. | Send ordinary public room speech across nodes through recipient wire -> only current eligible room members see one line. |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/public_channels.rs:283` asserts Gamemaster denied and real muted speech at line 297. Runtime advertising preflight timing asserted at `crates/gameplay/dispatch/src/gameplay_transport/guild_chat/public_channels.rs:786`. | Malformed/missing capability, closed room, offline or protected target, relay unavailable and interval/spam interaction -> exact wire statuses and wait, no unauthorized broadcast. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/public_channels.rs:367` precommits Help mute then retries through wire after role change, preserving deadlines. `crates/gameplay/dispatch/src/gameplay_transport/guild_chat/public_channels.rs:971` exercises old-generation live room binding. | Cut transport after actual moderation commit -> reconnect reproduces original result and never extends mute. Old-generation room switch after downgrade -> denied and queue remains bound to new owner. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/public_channels.rs:290` pins condition versus speech deadline offset. `crates/gameplay/dispatch/src/gameplay_transport/guild_chat/public_channels.rs:885` pins runtime precedence of global spam mute over advertising interval. | Reference wording, timer rounding, room/vocation thresholds and staff bypass -> exact outcomes at boundaries on real wire. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0259-chat-public-channels/tests/play.rs:114` executes feature open/send/close with a scripted peer and verifies Tutor lines and room state. | Replay server moderation, mute countdown and revoked-room frames -> composer delay and selected tab follow authoritative response. |

Gap size: M — `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### S06 Stroje, dodatki i wierzchowce

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/appearance_change_postgres.rs:150` drives production appearance dispatch and verifies PG root revision plus projected outfit colors. `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/mount_taming/construction.rs:227` checks framed USE result and single material consumption. | Run native apply against full framed route `crates/gameplay/dispatch/src/gameplay_transport/connection/routing/appearance.rs:15` after earned outfit/addon/mount -> PG selections and self/observer frames agree after relog. |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/appearance_change_postgres.rs:130` refuses missing fence and wrong connection/lease, and at line 201 refuses stale root. Construction ownership refusal checked at `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/mount_taming/construction.rs:289`. | Malformed apply, invalid palette/addon, disallowed sex, wrong content revision, premium expiry and bad mount target -> exact failure and no root/unlock/attempt changes. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/mount_taming/construction.rs:183` drops ack, records control loss and resumes with the original reply and one consumed item, plus old appearance fences are rejected at `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/appearance_change_postgres.rs:130`. | Lose outfit/apply ack while unlock is changing -> one revision increment and current projection. Duplicate consumable unlock or old-generation retry -> no second debit/unlock. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/mount_taming/pairs.rs:117` samples source-derived failure buckets through real wire and checks item loss/despawn effects. | Pin independent Crystal tables for odds, failure actions and rewards, including exact RNG boundaries. Check current Tibia addon, palette, mounted speed and protected-area rules across representative outfits. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0025-appearance/tests/play_pc01_appearance_scenario_1.rs:60` drives outfit/color/addon/mount apply through feature queue and asserts confirmed selection after projection. | Replay server-recorded taming success/failure, unlock, remount and reload frames -> panel and world avatar agree, pending state resolves. |

Gap size: L — `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### S11 Rankingi postaci

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | FULL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/highscores_catalogue.rs:194` creates client UI request, sends it through real wire against seeded PG snapshots and applies foreign-world response to client panel. `crates/gameplay/dispatch/src/gameplay_transport/connection/routing/highscores.rs:77` chooses production typed/legacy read. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/highscores_catalogue.rs:162` asserts wrong world type is rejected. `crates/gameplay/dispatch/src/gameplay_transport/connection/tests/achievements_highscores.rs:276` asserts busy detail compatibility through real route with scripted authority. | Malformed typed and catalogue requests, absent selections, unsupported Loyalty combinations, unknown world, missing active snapshot and real PG holder failure -> exact rejection/terminal variant and no wrong-world rows. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `apps/client/src/features/0009-highscores/tests/play.rs:372` drives PlayLink requests and checks reordered stale reply cannot supply rows to a later filter. | Lose PG page reply across reconnect while snapshot rotates -> fresh page stays bound to one snapshot/authority. Repeat same command and send old-generation copy -> exact retained reply, no stale rows accepted. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | NONE | — | Reference tied ranks, vocation filters, page size, show-me position and category formulas -> exact rank values and stable page boundaries. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0009-highscores/tests/play.rs:419` runs session and records catalogue followed by one query. PG-backed UI payload application at `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/highscores_catalogue.rs:194`. | Use actual captured session frames for page/own-row and snapshot rollover -> native panel remains consistent under reconnect and stale replies. |

Gap size: M — `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### S14a Team Finder: ogłoszenia lidera

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | FULL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/team_finder_leader.rs:213` sends create and edit, checks exact PG template fields; at line 275 remove returns Accepted and deletes row. `crates/gameplay/dispatch/src/gameplay_transport/connection/routing/team_finder_leader.rs:21` calls production owner. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/team_finder_leader.rs:180` checks missing capability, free slots above capacity and malformed remove with no listing committed. | Expired session/generation, wrong role, invalid bounds/target and unavailable commit -> exact rejected or unsettled result, no new advertisement. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/team_finder_leader.rs:248` asserts duplicate edit leaves listing unchanged. At line 311 cold replay after removal cannot republish active ad. | Drop acknowledgment after upsert then resume, including replacement payload and stale writer -> one template revision and no resurrection after logout. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/team_finder_leader.rs:275` asserts Crystal-style repeated reset succeeds and at line 352 verifies logout retires the advertisement while preserving template. | Reference target categories, level/vocation masks and slot limits -> accepted/rejected boundaries and canonical listing values. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0232-team-finder-members/tests/play.rs:59` sends native discovery form through scripted exchange and waits for confirmed listing. | Replay actual edit/remove and logout frames -> form restores template without claiming active advertisement. |

Gap size: M — `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### S14b Team Finder: szukanie i zgłoszenia

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | FULL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/team_finder_members/cases.rs:216` advertises, browses wire listing, requests and asserts PG pending + leader's applicants view. `crates/gameplay/dispatch/src/gameplay_transport/connection/routing/team_finder_members.rs:13` delegates to live owner. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/team_finder_members/cases.rs:679` asserts malformed request, unknown handle, self request, unknown cursor and stale fence with preserved PG membership. | Unselected operation, expired/cross-world listing, vocation/level mismatch, unavailable read/write or stale page handle -> expected rejection/empty result and zero new pending requests. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/team_finder_members/cases.rs:270` checks wire replay and durable receipt, unchanged pending state and competing request rejection. | Drop request ack and resume while ad changes or closes -> reconcile original receipt without stale active request. Replay from obsolete generation -> no new pending row. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | NONE | — | Reference browse order, cursor boundaries, eligibility filters and cancel/reapply behavior -> exact listing/status ordering. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0232-team-finder-members/tests/play.rs:75` sends Browse and Request through scripted session and asserts free slots and stale request action disabled. | Replay server-recorded next page, cancellation and applicant notice -> correct row, cursor and current status on resume. |

Gap size: M — `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### S14c Team Finder: decyzje lidera

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | FULL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/team_finder_members/cases.rs:354` sends Invite/Deny and checks exact PG statuses + browse. At line 421 Accept creates exactly one Party invitation and at line 473 the applicant wire accepts into Party. `crates/gameplay/dispatch/src/gameplay_transport/connection/routing/team_finder_members.rs:13` delegates decisions to owner. | — |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/team_finder_members/cases.rs:504` asserts a full listing records a refused acceptance without creating invitation. At line 693 wrong actor cannot deny. | Malformed decision, unselected operation, stale applicant handle, missing pending row, invalid status transition or unavailable owner -> exact rejection/unsettled response and no Party or member mutation. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/team_finder_members/cases.rs:443` checks wire replay and conflicting durable replay, preserving exactly one invitation. | Drop ack after final-slot accept while another acceptance races -> one invitation/occupation and exact replay. Connect successor before stale leader sends decision -> no change by old generation. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/team_finder_members/cases.rs:401` checks Crystal map-insert semantics preserve invited or denied status after repeat Request. At line 466 declared capacity is unchanged while occupation is tracked separately. | Reference decision matrix across pending, invited, accepted and denied -> exact transitions, invitation ordering and applicant notification. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0232-team-finder-members/tests/play.rs:112` exercises framed session fixture for Applicants then Accept refused, surface shows refusal. | Replay actual Accept/Invite/Deny and Party invitation frames -> correct applicant state, occupancy and notification for both peers. |

Gap size: M — `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`

### S17a Transmisja: ustawienia nadawcy

EXCLUDED (owner)

### S17b Transmisja: widzowie i obraz

EXCLUDED (owner)

### S17c Transmisja: czat i moderacja

EXCLUDED (owner)

### S18 Mowa lokalna: say, whisper, yell

| aspect | status | evidence (file:line of the test, and the production path it reaches) | missing tests (concrete: scenario -> expected outcome) |
|---|---|---|---|
| happy path end to end (client intent -> server route -> durable state/PG -> reply) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/capability_chat_wire_tests.rs:241` drives a framed Say through real serve and ChatRuntime-backed fixture authority, checks accepted result and exact recipient delta. Production dispatch calls completion at `crates/gameplay/dispatch/src/gameplay_transport/guild_chat/wire.rs:120` and composed owner calls local fan-out at `crates/gameplay/dispatch/src/gameplay_transport/chat_intent.rs:1384`. Ordinary speech is live state. | Send Say/Whisper/Yell through composed authority and real recipient wire, with players at in-range, redacted and out-of-range cells -> precise text and audience per mode. |
| refusals (every refusal code/branch of the route) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/chat_intent.rs:1621` calls the production channel path. At lines 1686–1732 it asserts invalid text, low-level Yell, exhausted/muted spam and no invalid delivery. | Malformed wire, invalid actor or missing speech state, staff mute, Premium level boundary and repeat-Yell cooldown -> exact result and wait, no rejected fan-out. |
| hard cases (reconnect mid-action, replay/duplicate intent, lost ack, charge-once / no double reward, session-generation fence) | NONE | — | Drop speech acknowledgment after enqueue, reconnect then replay -> one recipient line and no second limiter charge. Send pending speech with stale generation -> no delivery, no new-session queue mutation. |
| parity with Crystal 201189f8 / current Tibia (values, formulas, order) | PARTIAL | `crates/gameplay/dispatch/src/gameplay_transport/chat_intent.rs:1698` pins local Yell threshold at 20; at line 2048 repeated low-level Yells exhaust shared budget before further channel work. | Crystal/current Tibia reference at radius and floor boundaries and Whisper redaction, Yell transform, time limits and Premium gates -> exact recipient text and cooldown. |
| client side (feature test, wire-recorded fixture) | PARTIAL | `apps/client/src/features/0007-chat/tests/play.rs:92` drives the local composer Say through real session queue and records intent. | Capture Say/Whisper/Yell recipient deltas and rejected Yell from server -> correct labels, redacted text and retry state in native console. |

Gap size: M — `crates/gameplay/dispatch/src/gameplay_transport/postgres_tests/`
