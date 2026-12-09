| id | happy | refusals | hard | parity | client | gap size |
|---|---|---|---|---|---|---|
| P04 | FULL | PARTIAL | PARTIAL | NONE | PARTIAL | L |
| P23a | EXCLUDED (owner) | — | — | — | — | — |
| P23b | EXCLUDED (owner) | — | — | — | — | — |
| P23c | EXCLUDED (owner) | — | — | — | — | — |
| W15a | FULL | PARTIAL | PARTIAL | NONE | PARTIAL | M |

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
