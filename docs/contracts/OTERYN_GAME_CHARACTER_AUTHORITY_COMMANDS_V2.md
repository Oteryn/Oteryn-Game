# Character Authority services v2 (G-3)

Status: **implemented against Platform proposal revision 2 @01fe12b and
accepted for testing, pre-production and staging; canonical merge and
activation pending**. This records
the Game producer-side contract and the resolved LCFA interpretation below;
it does not activate services or authorize production.

Owner implementation authorization: 2026-11-13. Source:
[Platform proposal at the pinned revision](https://github.com/Oteryn/oteryn-platform/blob/01fe12b496672089d09e70936f2781f9dded0410/docs/contracts/OTERYN_V2_CHARACTER_SERVICES_COMMAND_CONTRACT_PROPOSAL.md).
The proposal is accepted with notes for testing, pre-production and staging
(owner 2026-11-28, as its status line records). Production requires a separate
owner decision.

## Wire implementation

`crates/gameplay/native-admission-source/src/character_services_v2.rs` defines
separate validated types for list request/response, read request, intent,
receipt, private service snapshot, watermark and acknowledgements. Constructors
and decoders use the same closed validation. The decoder retains member order
and rejects noncanonical re-encoding, duplicates, unknown/missing members,
escapes, trailing whitespace, invalid UUIDv7/decimal strings, wrong variants,
invalid nullable-state combinations and oversize bodies. Wire names use NFC
and Unicode general categories Cc/Cf; requested names use CHAR-NAME-1 ASCII.
The already-locked Unicode implementations are reused, without a new version.

Bounds are 512/8192 for list, 512/4096 for read, 1024/256 for receipt,
2048/256 for state, 512/256 for watermark. The paths are the proposal's five
compiled `/internal/v2/game-auth/` paths. No listener is added. Command calls reuse the existing command mTLS identity,
HTTP/1.1/TLS 1.3 transport and deadline/capacity conventions. V2 responses
reject chunked framing, non-identity encoding and nonempty failures, and
require no-store. Dedicated service-state delivery is described below.

`MAX_INTENT_TTL_SECONDS` is 300 and `MAX_FUTURE_SKEW_SECONDS` is 5.
`CharacterCommandIntentV2::valid_at` requires a trusted clock and exclusive
expiry. A deletion deadline need only be strictly later than scheduling on the
wire; 60 days must not be enforced as a wire invariant.

The twelve §9 golden blocks are copied byte-for-byte, without a terminal
newline, into `fixtures/character-services-v2/`. Nine are valid; three are
intentionally invalid. Other canonical request/response examples are tested
inline. The binding cancellation/finalization examples are in
`docs/contracts/fixtures/character-authority-commands-v2/`; all decimal u64
values remain JSON strings and member order is canonical. V1 codecs and
decisions are unchanged; their fixture assertions are not modified.

## Decisions and storage

Migrations 2830–2833 prepare repeatable receipts, lifecycle/deletion state,
released-name holds, and the independent service-state outbox, respectively.
0087 remains unchanged. Storage for the companion is installed with decisions
so mutations cannot commit without their services work; its publisher is a
separate delivery part. Full original intent and receipt bytes are immutable.
The existing issuer-wide operation advisory lock serializes all receipt writers.

`DELETION_GRACE_SECONDS` is 60 days; `RELEASED_NAME_HOLD_SECONDS` is 30 days.
The fixture schedule is synthetic wire data chosen to exercise ordering and
binding; it is not evidence of the runtime scheduler's 60-day deletion policy.
The portfolio lock precedes the root/CharacterLease locks. Cancel and finalizer
recheck the same durable deletion under those locks. Pending and deleted roots
cannot acquire a fresh session or ordinary gameplay revision. Finalization
retains the CharacterId and gameplay references, emits a DELETED snapshot and
omits the character from LCFA; it does not physically erase gameplay history.
The old comparison key remains reserved for everyone until its hold expires.

Service changes carry immutable revision-chain and audit evidence, preserving
all existing progression metadata. A missing initialized progression state is
an unavailable dependency, never fabricated progression. Account security,
current node incarnation, restore fence, ownership, revision and offline state
are checked in the deciding transaction. Unsafe/unavailable or backward-moving
service time commits nothing; finalization waits. The service clock reuses
the existing Character Authority/account-closure trusted server clock. A null or
backwards source time is unavailable; no new production clock assurance value is
selected. Production clock assurance remains a deployment prerequisite.

Refusals use the closed §5 codes. A same-comparison-key rename uses
`CHAR_CMD_NAME_UNAVAILABLE`: the closed vocabulary has no separate no-op code.
A mismatched deletion generation uses `CHAR_CMD_STALE_PRECONDITION`. A second
schedule uses `CHAR_CMD_LIFECYCLE_CONFLICT`. A sex change requires a known, different current sex. Same-sex requests and
legacy roots with no authenticated sex use `CHAR_CMD_SEX_CHANGE_NOT_ALLOWED`.
The change preserves outfit selections and grants by key. Appearance resolves
the selected outfit's look for the new sex when the character next logs in.
Definite refusals store only
REJECTED facts; dependencies and ambiguous database outcomes store no refusal.
Subject to the current process/incarnation and recovery fences, exact replay
publishes the original bytes unless durable publication has been stopped for
that receipt. A contradictory binding cannot overwrite it.

### Restore/cancel before finalization

The `RestoreCharacter` service operation is represented on this wire by
`CancelCharacterDeletion`. Game commits it only while the character is in
`DELETION_PENDING`, the unexpired intent's `issued_at_source` is strictly before
`deletion_effective_at`, `deletion_operation_id` matches the pending deletion generation,
and `expected_character_revision` matches the current CharacterRevision. The
same ownership, account-security, offline, process and recovery fences described
above also apply.

On success, Game atomically returns the character to `ACTIVE`, clears the
pending deletion schedule from current state, advances CharacterRevision and
the applicable projections, and stores a `COMMITTED` receipt with `CHAR_CMD_OK`
in the same transaction; HTTP publication of that stored receipt follows later
through the receipt route and its retry rules. The receipt retains the matched `deletion_operation_id` as the
immutable audit binding.

For a fresh decision, refusal precedence for a cancel, in the order Game decides
(`crates/gameplay/durability/src/durability/character_services.rs`):

1. after the process/incarnation and recovery fences, a receipt already stored
   for this operation is handled as replay or binding conflict; a durable
   publication stop returns conflict rather than publishing it
   (`crates/gameplay/durability/src/durability/character_services.rs:87-105,203-226`);
2. an operation already occupied by a v1, creation/bootstrap, Bazaar or account
   deletion decision, or a command, operation-id or listed-revision binding
   mismatch, is an
   existing-operation conflict (`character_services.rs:227-248`);
3. canonical JSON with a unique matching command, operation id, source revision
   and command variant stores `CHAR_CMD_INTENT_INVALID` when its remaining
   payload is invalid. Opaque, oversized, non-canonical or ambiguous input
   remains non-terminal. A fully decoded intent checks the stored
   `(variant, source_revision)` uniqueness and leaves a contradictory prior
   pair non-terminal
   (`character_services.rs:249-279`);
4. intent time and account-closure checks produce `CHAR_CMD_INTENT_INVALID`,
   `CHAR_CMD_INTENT_EXPIRED` or `CHAR_CMD_ACCOUNT_NOT_ELIGIBLE`;
5. unknown account-security evidence is unavailable and stores no refusal;
   refused security produces `CHAR_CMD_ACCOUNT_NOT_ELIGIBLE`;
6. after allowed security, a missing root produces
   `CHAR_CMD_CHARACTER_NOT_FOUND`, while a root owned by another account
   produces `CHAR_CMD_OWNER_MISMATCH` (`character_services.rs:283-303`);
7. only then, in `execute`, a finalized character produces
   `CHAR_CMD_DELETION_WINDOW_CLOSED`, before any revision check;
8. `expected_character_revision` mismatch: `CHAR_CMD_STALE_PRECONDITION`;
9. a character that is not pending deletion: `CHAR_CMD_LIFECYCLE_CONFLICT`;
10. the session and Store-reservation checks;
11. `deletion_operation_id` mismatch: `CHAR_CMD_STALE_PRECONDITION`;
12. intent submitted at or after `deletion_effective_at`:
   `CHAR_CMD_DELETION_WINDOW_CLOSED`.

Thus an expired cancel against a finalized character is refused with
`CHAR_CMD_INTENT_EXPIRED`, but unknown security and other unavailable
dependencies do not enter `execute` or create a durable refusal.

### Terminal finalization

After the current process/incarnation and recovery fences, stored-receipt lookup
precedes every fresh-decision check. When the same operation, command, listed
source revision and exact intent has a stored receipt, Game returns that receipt
byte-for-byte unless the
durable publication-stop row applies; a stopped receipt or contradictory
binding returns conflict (`crates/gameplay/durability/src/durability/character_services.rs:87-105,203-226`).

Finalization is terminal. Once the pending deletion has finalized, no command
can reactivate or otherwise mutate the character. `CancelCharacterDeletion`
(restore) against a finalized character is refused with
`CHAR_CMD_DELETION_WINDOW_CLOSED`, decided after the intent-level checks of the
cancel precedence above and before the revision check, the same
code a cancel receives when submitted at or after the deadline
(`crates/gameplay/durability/src/durability/character_services.rs`, `execute`).
Every other enabled character service command is refused with
`CHAR_CMD_LIFECYCLE_CONFLICT`, after the revision check. A command outside the
activation allowlist is refused with `CHAR_CMD_UNSUPPORTED` only after canonical
decoding and an exact command, operation-id and source-revision match to the
listed key. The refusal claims the same variant/revision occupancy and uses the
same account-scoped clock rollback check as an enabled command.

Automatic finalization is not a command and has no command receipt: Game
records a `FINALIZE` change without an operation id
(`crates/gameplay/durability/src/durability/character_services.rs:133-166`) and emits a
private `DELETED` tombstone on the services feed
(`apps/game-server/migrations/2833_character_service_projection.sql:31-49`). LCFA
omits the finalized character
(`crates/gameplay/durability/src/durability/account_characters_projection.rs:32-47`);
the private services feed keeps the tombstone.
A refused cancel after finalization stores its REJECTED receipt like any other
decision. Subject to the process/incarnation and recovery fences, that stored
receipt is replayed byte-for-byte unless its durable publication stop applies.
The refused
post-finalization golden carries only the REJECTED prefix and suffix; this
contract introduces no new result code.

The fixtures in `docs/contracts/fixtures/character-authority-commands-v2/`
are two alternative branches from the proposal's §9 schedule receipt
(operation `...0001`, character revision 9), not one history: branch A is the
cancel before the deadline (`cancel-before-finalization-*`); branch B skips
that cancel, lets finalization run, and sends the late cancel
(`post-finalization-*`). A successful cancel removes the schedule it
references, so branch B cannot follow branch A.

## Standard World transfer

The existing `TransferCharacterWorld` intent requests standard transfer. The
session and portfolio fences cover the source World and revision check, the
eligibility decision, the root and progression revision advance, the offline
admission guard rebind, both projections, and the immutable receipt. The
committed change's timestamp begins a six-calendar-month cooldown in UTC.
Recovery verifies World continuity from the original creation World through
each immutable transfer to the current root. Creation audit bytes retain the
original World.
The destination must have a ready channel with a current assignment and a
published PvP policy. Retro Open and Retro Hardcore follow their respective
Open and Hardcore transfer rules. Optional and the Open types accept both
transfer directions by owner decision. Only the Hardcore types can send
characters to a Hardcore type.
[TibiaWiki Character World Transfer](https://www.tibiawiki.com.br/wiki/Character_World_Transfer)
World-bound item custody and unresolved source obligations defer eligibility
until their owners provide a safe disposition. Payment and express transfer
remain Platform concerns.

A pending Store character-service reservation requires its original World for
recovery. The shared eligibility check also covers forced admin World
placement. Game returns `ADM_PRECONDITION_FAILED` if a pending reservation
exists at preview or commit, preserving the reservation and source World.

### Its own route

The general v2 decision entry keeps refusing `TransferCharacterWorld`. Fresh
execution has a separate entry behind `platform.world_transfer_enabled`, which
is false by default and requires `platform.world_transfer_receipts_enabled`.
When it is on, the consumer first reconciles the listed operation. Only an
operation without a retained decision is executed, after a fresh account
security read. The decision and its receipt commit in one transaction, and the
existing v2 receipt route publishes them. A lost answer is recovered by the
reconciliation, which returns the original bytes and never moves twice.

A Character that has not chosen a vocation is refused with
`CHAR_CMD_CHARACTER_NOT_TRANSFERABLE`. Items, equipment, depot, inbox, stash,
guild membership, market offers and the other source obligations give the same
code. Housing gives `CHAR_CMD_HOUSING_NOT_PREPARED`.

After a Game restore, from recovery generation 2, this route decides nothing:
a fresh operation stays pending, as for the other v2 commands. An expired one
is closed by the recovery reconciliation when that is enabled.

The switch may be turned on only with the accepted activation tracked by
Oteryn/Oteryn-Platform#320.

## Commands outside this activation slice

`ChangeCharacterSex` remains unsupported and flag-off. Its presence in the
closed v2 vocabulary and its validation/refusal shape do not authorize serving
or enabling sex changes.

The shared v2 consumer switch (`OTERYN_CHARACTER_COMMANDS_V2_ENABLED` /
`platform.services_v2_enabled`) dispatches the closed v2 vocabulary, but fresh
execution through it is always limited by the durability allowlist to
`ScheduleCharacterDeletion` and `CancelCharacterDeletion`. World transfer has
[its own route](#its-own-route), which is off.
In generation 1, `RenameCharacter`, `ChangeCharacterSex` and
`TransferCharacterWorld` receive
`CHAR_CMD_UNSUPPORTED`. Before that gate, Game first returns conflict for a
readable command or operation-id contradiction or an operation id occupied by
another command profile. An existing receipt replays only when its command and
intent bytes match exactly and no applicable durable publication stop exists.

Fresh portal rename requires a trusted ADM5 purchase binding and qualified
commerce integration. The current v2 rename intent carries no purchase
binding or paid/free distinction. The in-game Store continues fulfilling
its bound purchases through the existing Store delivery flow.

[#3882](https://github.com/Oteryn/Oteryn-Game/pull/3882) landed the unbound
portal rename refusal and the admin World placement hold guard. Fresh
portal rename receives `CHAR_CMD_UNSUPPORTED` until a trusted ADM5 purchase
binding exists. Retained rename receipts still replay under the existing
receipt rules. See [rename v1](OTERYN_GAME_CHARACTER_RENAME_V1.md#reuse-the-adm5-reservation-and-name-namespace).

`TransferCharacterWorld` keeps the Game behaviour recorded under *Standard
World transfer* above, but its activation is a follow-up tracked by
Oteryn/Oteryn-Platform#320 only. It is outside G-3 and is not enabled or
authorized by this contract lock; payment, express transfer and rollout
require their own accepted contract and authority.

## Consumer and configuration

`OTERYN_CHARACTER_COMMANDS_V2_ENABLED` is false when absent. Only exact `true`
and `false` are accepted. It overrides the default-false Game setting
`platform.services_v2_enabled`; enabling requires the configured existing
character-command identity. Neither setting is enabled by this change.

The existing consumer alternates its v1 and v2 routes on one command source,
with independent cursors and the existing key retry, receipt quarantine,
short-page rescan, eight-page/30-second rescan and 1–10-second backoff rules.
V1 encoders and successful fixtures are unchanged. With v2 off, its source
performs only the original v1 requests. The existing command worker drives
the deciding entry and a bounded automatic-finalization pass. The worker sweeps
pending v2 commands from the first key before finalizing schedules that were
already due when that sweep began. An incomplete sweep or unreadable cancel
defers finalization. A matching, timely, unexpired cancel that is still
undecided defers its schedule under the finalizer's locks. Account security is
refreshed through the existing held-evidence path immediately before deciding.

Both profiles use the issuer-wide operation advisory lock. Legacy creation,
bootstrap, Bazaar and services detect an operation already decided by another
profile before attempting a mutation. The shared 40-operation issuance backlog
and 256 pending ceiling remain obligations of the one Platform issuer, not two
separate version-specific issuance capacities. Game issues no operations and
uses one serialized consumer/deciding writer; reading a key never authorizes it.
Receipts refused with 404/409 remain durable. Automatic publication stops
only after the receipt stop commits. A stop write failure leaves the key
retryable.

## Companion delivery and resync

`[platform.character_services]` supplies its dedicated certificate, private-key
file, source authority, and the **same** `epoch_fence_file` as LCFA. Enabling v2
requires both sections. Certificate public keys are compared against all other
configured internal purposes, including command, LCFA, runtime/evidence,
bootstrap, Store/Coins' existing identity, public/T94, journal, Premium and stream
identities. The gameplay identity is also refused. Paths alone are insufficient
for identity separation. No certificate, key or production setting is supplied.

The command worker owns a separate serialized services publisher. It shares
LCFA's transport, watermark/idle constants, transaction-slack computation and
bounded phase helper. The existing LCFA publisher remains the sole writer of
the shared external epoch witness. Services only publish when the DB epoch
matches that durable witness; they never raise an epoch or rewrite its file.
Every store pass checks recovery and current process authority. The receipt's
projection revision is the independent services counter.

A mutation stores a coalesced complete `(account_id,character_id)` snapshot.
Each account has an independent services counter; ACK matches exact epoch and
revision and cannot clear newer work or a quarantine. LCFA ACKs do not touch
services, and services ACKs do not touch LCFA. An unacknowledged coalesced row
keeps its oldest committed time, so replacing it cannot falsely advance
completeness. Lost ACKs retry the same assigned facts/bytes. Source time is
assignment time, not retry time.

A never-enabled authority does not capture ordinary v1 changes. Capture starts
atomically with its first service mutation or with the enabled publisher, and
continues durably across publication pauses. This preserves already-created
state for recovery. Initial enable and epoch raises queue bounded resync:
sixteen subjects per pass, roots followed by retained old-owner removals,
including DELETED tombstones. The watermark stays below resync start until
enumeration completes. Late rows from the previous epoch are repaired under the
same portfolio-before-root order. Resync does not change LCFA revisions.

`REMOVED_FROM_ACCOUNT` uses retained old-owner facts, never the new owner's
name, sex or subsequent revisions. Invalid snapshots and 400/401/409/413 replies
quarantine their scope durably; current-generation updates do not erase that
disposition. A watermark conflict quarantines the feed. Work remains pending and
holds completeness back. Repair requires operator investigation and an approved
shared epoch resync. Receipt publication stops are separately retained in 2830,
bound to immutable receipt bytes and recovery generation, including restart.

## Conservative readings and activation prerequisites

The activation rule and replay conditions are defined under *Commands outside
this activation slice* above and apply in every environment.

From recovery generation 2 onward, the Character Services consumer replays
surviving receipts under their existing publication fences. A
`CancelCharacterDeletion` without a retained receipt can commit against the
exact pending deletion operation and character revision if the intent was
submitted before the grace deadline and remains unexpired, under the existing
decision fences. The transaction consumes the
schedule and stores the committed receipt in the current recovery generation.
The generation gate defers other first decisions and cancels that fail eligibility
without mutation or receipt creation, including expired intents. The v2 intent
cannot prove freshness after restore, so keep fresh issuance for other commands
off in a restored scope until the peers qualify such proof. Automatic
finalization of due schedules and projection drain remain available.

The proposal says, verbatim:

> backoff on 429/503 at most 10 s

and:

> 429 = throttled with Retry-After in seconds

The publisher's own exponential backoff is bounded at ten seconds. A larger
server Retry-After is an independent embargo and is never shortened to satisfy
that local cap. It can suspend the nominal watermark cadence: the feed becomes
stale/unavailable, rather than ignoring the peer's embargo or fabricating
freshness. This operational conflict needs exact-peer confirmation before
activation.

The proposal also says:

> A missing authoritative dependency, unknown eligibility, unsafe clock, unreconciled restore, database deadlock/serialization failure or loss of process proof commits nothing and stores no receipt; Game retries the same operation.

An absent initialized progression baseline therefore keeps a service pending;
this path does not fabricate gameplay initialization metadata or an admitted
session to obtain it. Existing gameplay initialization must establish that
owning dependency first. Same-key contradictory heads remain conflicts even
when another malformed member prevents full decoding. In generation 1, a
canonical, unique and matching identity with an invalid payload is attributable
and settles deterministically as `CHAR_CMD_INTENT_INVALID`.

For retention the proposal says:

> Terminal detailed service payloads/old names/deletion timestamps are purged 90 days after finalization of the operation **and** resolution of associated financial/restore disputes, whichever is later.

It supplies no Game read or acknowledgement of financial-dispute resolution.
Unresolved bindings are consequently retained; no premature erasure or
anti-replay GC is inferred from elapsed time. The configured backup-retention
horizon must also be pinned before activation, as §8/Q7 require. Legal erasure
or a paused grace window requires operator recovery review. No deployment,
production enablement, PKI allocation or joint Platform E2E is implied.

## Resolved interpretation, confirmed by the pinned proposal

The proposal §6 says, verbatim:

> A change to service-state facts only (deletion operation id and times, sex, `character_revision`) must not advance LCFA v1 revisions.

The accepted Game LCFA contract §5 says, verbatim:

> **`projection_revision`** is per `AccountId`, monotonic, and advanced in the same Character Authority transaction as every mutation that changes the account's list or a listed field: create or bootstrap, rename, lifecycle change, world transfer, and ownership transfer (both the old and the new owner's accounts).

The accepted LCFA field table describes `name` as:

> current display name

It also says:

> Terminally deleted, retired or finalized Characters are omitted.

Coordinator decision, 2026-11-13: the accepted LCFA v1 contract wins because
this proposal says "LCFA v1 is unchanged". Only changes exclusively to services
facts (deletion operation/deadline, sex, CharacterRevision, unlisted lifecycle
detail) leave LCFA revisions unchanged. Every change to an LCFA-listed field
or its character set advances LCFA in the same transaction through the existing
outbox path. Rename advances both feeds; schedule/cancel/finalize change LCFA
availability or membership and also advance both. Services revisions remain an
independent per-account namespace under the shared epoch. Receipt
`projection_revision` always means the services revision. Each feed has its own
acknowledgement. A services-only change queues only services work. The pinned
proposal revision 2 confirms this rule (its revision-2 changes and Q1 answer,
and §6 `projection_epoch`/`projection_revision`): service-only changes leave
LCFA unchanged; a change to an LCFA-listed field or to membership advances
both feeds in one Character Authority transaction.

## Projection isolation and conservative lifecycle handling

Projection capture uses wall-clock seconds clamped to the account's previous
observation, independently of the strict service-decision clock. Ordinary
progression writes cannot fail on service clock unavailability or a backward
clock step. Initial migration and epoch changes queue bounded resync work;
they do not synchronously walk all roots. JSONB is internal facts storage:
the publisher reconstructs the specified member order through the production
canonical codec before sending any bytes. Capture represents Bazaar custody
(root lifecycle 2) with an internal sentinel. The publisher emits the
existing `REMOVED_FROM_ACCOUNT` shape for that private service subject, with
null sex and deletion facts. It suppresses service eligibility while Bazaar
holds the character and conveys no ownership transfer. Acknowledgement
releases that revision's delivery hold on the watermark. A newer eligible
snapshot can restore service eligibility. Previously quarantined delivery
still requires an approved epoch/resync repair.


## Review repairs

Terminal lifecycle-4 roots remain immutable history but do not occupy portfolio
slots or enter a new CloseAccount manifest. The existing account-wide closure
fence still covers their account; lifecycle 4 independently denies admission.
Bazaar capacity uses the same live-root view. Receipt replay checks the original
command, operation id, listed revision and intent-byte binding, process and
recovery fences before any account-security refresh. An oversized, non-JSON,
non-canonical, ambiguous or listed-key contradictory intent returns conflict
without execution or a terminal receipt; historical command-only oversized
markers are never replay bindings. Canonical JSON with a unique matching
identity but an invalid payload receives terminal `CHAR_CMD_INTENT_INVALID`.
Exact stored-receipt replay remains byte-bound and precedes fresh eligibility
checks only after the listed revision matches. A disabled command receives
`CHAR_CMD_UNSUPPORTED` only for a canonical matching intent. A pending page
containing two operations for one command variant and source revision is
rejected as a whole before either operation is decided.

Resync rereads ownership under the portfolio and root locks and preserves
same-epoch quarantine. Phase one pages by the existing CharacterId primary key,
then locks the bounded batch in account order: no new roots index is built.
Migration 2831 adds the widened lifecycle CHECK NOT VALID; migration 2832
validates it in a separate migration transaction after the ACCESS EXCLUSIVE
DDL lock is released. Validation uses SHARE UPDATE EXCLUSIVE and permits ordinary
row writers. This follows the repository's NOT VALID convention without holding
the addition lock throughout the validation scan. No concurrent-index operation
is attempted inside the migration transaction.

Finalization skips candidates with a session/presence/lease holder and rechecks
that state under its deciding locks. V1 and v2 retain one exchange in flight,
with separate retry counters and next-poll deadlines; a v2 backoff never sleeps
past a due v1 poll.
