# Character creation without a vocation, V1 proposal

**Status: Proposed. The Game side is drafted and off.** Every World is `REQUIRED` until the Game
control role changes it, so create version 2 and bootstrap version 4 stay the only forms a World
takes. The publication to Platform (section 4.2) has its own switch, off by default, and no World can be
set to `FORBIDDEN` through the ops command while that switch is off. The draft has not been compiled
as a whole, and its tests have not run.

Owner decision, as relayed by the Platform line: on Worlds that use the in-game start, the player
chooses the vocation only in the game. Existing contract versions stay valid.

All `path:line` references are to Game commit `9d078f6924e3d619a6472b2a53b2d2fedb3da4d6`, before the
draft. Short names:
`DU` = `crates/gameplay/durability/src/durability`, `GT` =
`crates/gameplay/dispatch/src/gameplay_transport`.

## 1. Summary

| Item | In force | Proposed addition |
|---|---|---|
| Create command (`CreateCharacter`, `PLATFORM_USER_CREATE`) | `contract_version` 2, five vocations | `contract_version` 3, member `requested_vocation` absent |
| Bootstrap intent (`INITIAL_CHARACTER_BOOTSTRAP`) | `contract_version` 4, five vocations | `contract_version` 5, member `requested_vocation` absent |
| Which one a World takes | not stated anywhere | per-World policy `REQUIRED` or `FORBIDDEN`, owned and published by Game |
| Receipt | version 1, does not echo the vocation | unchanged, one new result code |

## 2. Create command intent, version 3

The body is version 2 without the member `requested_vocation`. Every other member, its order, its
limits and the authentication are those of version 2 (`DU/character_command.rs:65`). Members in
canonical order:

`contract_version` (3), `command`, `variant`, `issuer_authority`, `issuer_decision_id`,
`source_revision`, `operation_id`, `account_id`, `target_world_id`, `requested_name`,
`requested_sex`, `issued_at_source`, `expires_at_source`, `audience`.

```json
{"contract_version":3,"command":"CreateCharacter","variant":"PLATFORM_USER_CREATE","issuer_authority":"OTERYN_PLATFORM_CHARACTER_AUTHORITY","issuer_decision_id":"0192a000-0000-7000-8000-0000000000a1","source_revision":"17","operation_id":"0192a000-0000-7000-8000-000000000001","account_id":"0190f2a1-3b4c-7d5e-8f60-718293a4b5c6","target_world_id":"01934f10-7c02-7001-805b-3b1122334401","requested_name":"Aldric","requested_sex":"Male","issued_at_source":"1790000000","expires_at_source":"1790000300","audience":"OTERYN_GAME_CHARACTER_AUTHORITY"}
```

- Absence is the only spelling of "no vocation". `null`, an empty string, `"None"` and any of the
  five names make a version 3 body invalid (`CHAR_CMD_INTENT_INVALID`).
- A version 2 body without the member stays invalid. Version 2 does not change its meaning.
- The intent binding stays `0x03 || sha256(exact received intent bytes)`
  (`DU/character_command.rs:215`). The version is inside the hashed bytes, so a version 2 and a
  version 3 intent never have the same binding. The tag is not a contract version and does not change.
- The same `operation_id` or `source_revision` rules apply across both versions: re-issuing a
  decided operation in the other version is a conflict.
- The receipt keeps its version 1 shape. It does not echo the vocation today and does not start to.

## 3. Bootstrap intent, version 5

The body is version 4 without `requested_vocation`; `interpretation_context` and every other member
are unchanged (`crates/gameplay/durability/src/character_bootstrap_intent.rs`). The rules for
absence are those of section 2.

The reconciliation read says which version it asks for. Version 4 is hard-coded today (`encode_read_request`,
same file, near line 373). The draft takes the version from the operator, who starts a version 5
operation with the ops command option `--intent-version 5` or the node control line
`vocationless <operation_id>`. A version 5 operation is read with:

```json
{"contract_version":5,"operation_id":"01890f4e-7c00-7000-8000-000000000011"}
```

Platform answers in the version of the stored decision or refuses; it never converts one into the
other.

### 3.1 Binding

Decided on 2026-12-24: the existing tag `0x03` layout, byte for byte. This is the version 4 layout
(`binding()`, same file, lines 152-180) with tag `0x03` in place of `0x04` and with the final
vocation length and bytes left out:

`03 | issuer_decision_id (16) | source_revision (i64 BE) | operation_id (16) | account_id (16) |
target_world_id (16) | issued_at (i64 BE) | expires_at (i64 BE) | profile, ruleset, content and
starter revisions (each u16 BE length + bytes) | name (u16 BE length + bytes) | sex (1 Female, 2 Male)`

Reason: the startup integrity check expects exactly this when `creation_vocation` is `NULL`
(`DU/character_authority/creation_integrity.rs:22` and `:32`), because historical version 3 roots
have it. The check then passes unchanged, and an older binary can still start on a database that
holds such a root. Vectors for both sexes are in the version 5 fixture manifest.

The cost: tag `0x03` alone no longer tells the retired version 3 from version 5. So each side stores
the contract version with the operation and checks it before the binding:

- a stored version 3 operation is never answered as version 5, and a version 5 operation is never
  answered as version 3, although the binding bytes are equal. Either case is a conflict;
- Game adds the nullable column `intent_contract_version` to `game_character_operation_receipts`. New
  code writes 4 or 5. `NULL` is a receipt from before the column or from an older binary. A version 5
  intent matches only a receipt that holds 5;
- version 3 stays refused on the wire.

An operation committed as version 4 and re-issued as version 5, or the reverse, is a conflict.

## 4. Per-World signal

Nothing in Game states today whether a World takes a vocation at creation:

- the current interpretation, including the starter revision, is one row for the whole deployment,
  not one per World (`DU/character_authority.rs:1131`);
- `game_world_registered_starter_revisions` is per World, but it lists accepted historical starter
  revisions (`DU/character_authority.rs:185`). It is not a creation policy.

So Platform must not derive the answer from a World name, status, starter revision or a failed
create. Game states it.

### 4.1 Policy

Game keeps one durable policy per `world_id`, with a strictly increasing `policy_revision` per World:

| Value | Versions Game accepts for that World |
|---|---|
| `REQUIRED` | create 2, bootstrap 4 |
| `FORBIDDEN` | create 3, bootstrap 5 |

- Every World has an explicit row. The migration inserts `REQUIRED`, revision 1, for each World that
  has a Channel assignment, and the first Channel assignment of a new World inserts the same row. So a
  decision always has a row to lock, and it cannot race with the first `FORBIDDEN`.
- A World without a row is a fault, not a default: Game answers as in section 5, "policy cannot be
  read". On Platform, which may not have received a policy yet, no policy means `REQUIRED`.
- There is no "optional" value. Exactly one form is valid per World at any time.
- Only the Game control role sets the value (`game_world_set_creation_policy`, or
  `oteryn-game-ops character world-policy`). The runtime role reads and locks the row, and can only raise
  the revision above one that Platform holds (`game_world_creation_policy_raise`, section 4.2).
- Game refuses to set `FORBIDDEN` unless that World can finish the choice: the current starter
  revision is `newhaven-starter-r1`, the start position is the Newhaven islet temple
  (32534, 32513, 7; `crates/gameplay/quests/src/tutorial/steps.rs:4`), and capabilities 31 and 504
  are served. The database checks the starter revision; the ops command checks the start position from
  the node configuration. The build that knows the policy serves both capabilities.
- While any World is `FORBIDDEN`, the database refuses a new interpretation with another starter
  revision.

### 4.2 Publication to Platform

Game is the caller, over the mTLS identity and origin of the existing character command routes:

`POST /internal/v1/game-auth/character-commands/world-policy`

```json
{"contract_version":1,"operation":"PublishWorldCreationPolicyV1","source_authority":"oteryn:character-authority:primary","world_id":"01934f10-7c02-7001-805b-3b1122334401","vocation_at_creation":"FORBIDDEN","policy_revision":"2","observed_at":"1790000000"}
```

| Platform holds | Answer |
|---|---|
| no policy, or a lower `policy_revision` | `200`, stored |
| the same revision and the same `vocation_at_creation` | `200`, no change (`observed_at` may differ) |
| the same revision and another value, or a higher revision | `409` with the held revision, unchanged |
| unknown World, malformed body | `404`, `400` |

Success body:

```json
{"contract_version":1,"result":"accepted","world_id":"01934f10-7c02-7001-805b-3b1122334401","policy_revision":"2"}
```

Conflict body, where `policy_revision` is the revision that Platform holds:

```json
{"contract_version":1,"result":"conflict","world_id":"01934f10-7c02-7001-805b-3b1122334401","policy_revision":"7"}
```

`policy_revision` keeps increasing across a Game restore. A restored Game database can hold a lower
revision than Platform. On a `409`, Game raises its own revision to the held one plus one, in one
transaction and without changing the value, and publishes again. The value that wins is the one Game
enforces after the restore. If somebody set `FORBIDDEN` after the restored backup was taken, it has to
be set again.

The publication is off by default: `platform.world_creation_policy_enabled` in the node
configuration, which needs `[platform.character_commands]`. While it is on, Game publishes every
World's policy at startup and again every 60 seconds, so a change reaches Platform within a minute and
a restored Platform database is filled again without an operator. The repeats carry the same revision
and value, which Platform answers with `200`. A failure is retried after 1 second, then with a backoff
of at most 10 seconds. After a `409` Game reads its row again and raises the revision only if the
refused policy is still the current one. `oteryn-game-ops character world-policy` refuses `FORBIDDEN`
while the switch is off. Until Platform has a policy for a World it treats the World as
`REQUIRED`. The published value drives the form; it is not the authority. Game checks its own row
again when it decides.

## 5. Decision and refusals

The policy check runs in the deciding transaction, with the policy row locked for share, directly
after the World is accepted (`check_create` in `DU/character_command.rs`, `WORLD_NOT_ACCEPTED`) and
before the account limit and the name check.

| Case | Create | Bootstrap |
|---|---|---|
| version matches the policy | goes on | goes on |
| create 2 or bootstrap 4 for a `FORBIDDEN` World | final `CHAR_CMD_VOCATION_MODE_MISMATCH` | rejected, nothing committed |
| create 3 or bootstrap 5 for a `REQUIRED` World | final `CHAR_CMD_VOCATION_MODE_MISMATCH` | rejected, nothing committed |
| version 3 or 5 with `requested_vocation` in any form | `CHAR_CMD_INTENT_INVALID` | invalid intent |
| any other version | `CHAR_CMD_UNSUPPORTED`, as today | invalid intent, as today |
| policy cannot be read | transient, no receipt | unavailable |

`CHAR_CMD_VOCATION_MODE_MISMATCH` is new. The receipt's result codes are a closed set in Platform's
command contract (section 7), so Platform must accept the code before Game may emit it.

A refused operation is final. Platform shows the player the form that matches the new policy and
issues a new decision with a new `operation_id` and `source_revision`. An intent in flight when the
policy changes is judged by the policy at decision time; intents live at most 300 seconds.

### 5.1 Sale and World transfer before the choice

Until the vocation is chosen, Game refuses the Bazaar listing escrow and the World transfer of the
character with the existing code `CHAR_CMD_CHARACTER_NOT_TRANSFERABLE`. The check reads the present
vocation (`none`), not `creation_vocation`, so it ends with the choice. Both commands already return
this code for other reasons (`DU/bazaar/characters.rs:64`,
`DU/character_services/world_transfer.rs:93`), so the closed sets do not change. Neither command checks
the vocation today; the Bazaar snapshot accepts `none` as vocation id 6
(`DU/bazaar/characters.rs:500-508`).

## 6. What is shown until the choice

| Surface | Before the choice | After the choice |
|---|---|---|
| Public projections | vocation id 6, `none` (`docs/contracts/OTERYN_GAME_PUBLIC_PROJECTIONS_V1.md:180-196`) | the chosen vocation |
| Highscores | character not listed | listed |
| Admin character read | `none` (`crates/admin/agent/src/read/players.rs:97`) | the chosen vocation |
| Account character list (LCFA v1) | carries no vocation | carries no vocation |

`creation_vocation` stays `NULL` for the life of the character: it records the creation decision,
not the present vocation. Platform shows "none" as "not chosen yet", never as an error, and must not
offer a vocation change for such a character.

## 7. Does the Newhaven start work without a vocation today?

**The in-game half does, by reading the code. The creation half did not at the commit above; items
1 to 5 below are drafted since.** The tests named here were not run for this
draft.

Already present:

- `creation_vocation` is nullable. Build state and creation progression are seeded only when it is
  set (migrations 2890 and 3780), and the build is otherwise created later.
- A login with vocation `none` places a non-access character on the islet and offers the hint; death
  returns there (`crates/gameplay/quests/src/tutorial/steps.rs:56-94`).
- First entry accepts a character without a vocation and gives the main backpack but no vocation kit
  (`GT/composed_admission/first_entry.rs:199-222`, `first_entry/starter.rs` beside it).
- The choice is offered only to a vocationless character in the tutorial area, needs capabilities 31
  and 504 (`GT/tutorial_vocation.rs:95`, `:139`, `:212`), and commits build and kit together.
- The client supports capability 504 (`crates/session/src/capability_support.rs:194`).
- The PostgreSQL case `GT/postgres_tests/tutorial_vocation.rs` drives the choice from a root with a
  `NULL` creation vocation.

Missing in Game at that commit:

1. create version 3 beside 2: `CreateWire` requires the member and the version must be 2
   (`DU/character_command.rs:65-82`, `:131`);
2. bootstrap version 5 beside 4: the consumer accepts only version 4 and only five names
   (`crates/gameplay/durability/src/character_bootstrap_intent.rs:23`, `:245-310`), and the read
   request is fixed to version 4;
3. an optional vocation in both intents, bound as `NULL` in both root inserts
   (`DU/character_command.rs:702`, `DU/character_authority/bootstrap_character.rs:138`);
4. the World policy: migration, control command, check (migration 5239), publication
   (`crates/gameplay/native-admission-source/src/creation_policy.rs`);
5. the refusal of a Bazaar listing and a World transfer before the choice (section 5.1);
6. an end-to-end case that creates through version 3, enters, chooses and logs in again, plus one
   through version 5, plus an older client without capability 504, which today can enter but cannot
   choose. Drafted: the durable half, `apps/game-server/tests/support/authority_cases/character_vocationless_creation.rs`.
   Open as tests: entry, choice, second login and the old client. The refusal of the old client is
   written: a fresh admission without capability 504 ends in `ADMISSION_CAPABILITY_REQUIRED`, before a
   slot or the grant is used, only for a character without a vocation on a `FORBIDDEN` World
   (`GT/composed_admission/admission.rs`).

The in-game choice itself needs no change.

## 8. Compatibility and rollout

Create 2 and bootstrap 4 stay valid without an end date. Characters created with a vocation are
untouched. Order:

1. Both sides accept this contract and settle section 9.
2. Platform deploys the new result code, the policy route and the version 3 and 5 issuers, all off.
3. Game deploys the create 3 and bootstrap 5 readers and the policy, and publishes `REQUIRED` for every World.
4. Joint qualification on a test World set to `FORBIDDEN`.
5. The Game control role sets one World to `FORBIDDEN`. Platform hides the vocation field for that
   World once it holds the policy. Production needs the owner's decision.

Rollback of a World: set it back to `REQUIRED` with a higher revision. Vocationless characters already
created stay valid and can still choose.

Rollback of the Game binary to one older than step 3, in this order:

1. set every World to `REQUIRED` and wait until Platform holds these policies;
2. Platform stops issuing create 3 and bootstrap 5, and 300 seconds pass, the longest life of an intent;
3. stop the policy publisher, then start the older binary.

The older binary answers create 3 with `CHAR_CMD_UNSUPPORTED` and treats bootstrap 5 as an invalid
intent. Its startup integrity check accepts the characters created through version 5.

Platform text that must change with acceptance: its command contract states that in Newhaven "the
vocation is chosen at character creation" and that no path may create a character without one
(`docs/contracts/OTERYN_V2_CHARACTER_AUTHORITY_COMMAND_CONTRACT.md:320`, Platform `1a221b8d`). On
the Game side, `docs/contracts/CHARACTER_AUTHORITY_PLATFORM_BOUNDARY.md:371-391` needs the matching
amendment. This proposal changes neither.

## 9. Questions and answers

Platform gave its positions on 2026-12-24. The coordinator read the character-authority side on the
same day without a blocking finding. The contract is still proposed: neither side has finished it.

| # | Question | Platform position | Still open |
|---|---|---|---|
| Q1 | Bootstrap 5 binding: reuse the tag `0x03` layout or add `0x05`? Game recommends `0x03`. | no objection, if Platform verifies by the stored contract version and never by the tag alone, and version 3 stays refused on the wire | - (decided: `0x03`, section 3.1) |
| Q2 | Is the signal pushed by Game (section 4.2) or read by Platform? | pushed, stored per World, no policy means `REQUIRED` | - |
| Q3 | One new result code for both directions? | yes, `CHAR_CMD_VOCATION_MODE_MISMATCH`; Platform accepts it before Game may emit it | - |
| Q4 | May operator bootstrap ignore the World policy? | no, one rule per World | - |
| Q5 | Which Worlds become `FORBIDDEN`, and when? | reads the owner's decision as the target for every World, one test World first | owner, before production |
| Q6 | What does a client without capability 504 see on such a World? | entry refused with "update the client", only for a character without a vocation | - |

## 10. Examples

`docs/contracts/fixtures/character-create-v3/` and
`docs/contracts/fixtures/character-bootstrap-intent-v5/` hold accepted and rejected bodies. Each
`manifest.json` lists size, sha256, expected result, and the expected binding of the accepted bodies.
Files have no trailing newline. "Accepted" means well formed; the World policy is judged separately.
The unit tests of the two consumers named in the manifests read these files.
