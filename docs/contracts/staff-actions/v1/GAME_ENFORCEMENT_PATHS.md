# GPO-15 Game enforcement paths

## Paths at the ADM-G4 base

| Entry point | Durable decision and admission |
| --- | --- |
| `staff.ban` / `staff.unban` | Platform catalogs and validates the signed profile structurally. Game has no ADM executor or result variant at the pinned base. |
| `sanction.ban.account` / `sanction.ban.character` / `sanction.revoke` | The agent calls `decide_admin_enforcement` in the transaction that journals the signed result. Migration 3624 adds account and character profiles to `game_platform_enforcement_streams`, checks both at durable session insertion, and marks captured sessions security-revoked. Platform disables dispatch of the ADM account-ban form and its account lift. |
| Platform Game Enforcement command stream | Migration 2835 and the deciding owner share stream rows and immutable receipts. The frozen Platform command decoder carries MUTE and JAIL. Platform also issues native security revocations on a separate stream, which fences captured sessions and old security generations. The account sanction projection from migration 2800 is a player-facing history feed. |
| In-game signed GM `Action::Ban` / `Action::Unban` | The staff transaction writes `game_staff_bans` and captures sessions in `game_staff_disconnects`. The original target is a Character, but the restriction and disconnect query use its entire account. |

Before this change, composed fresh admission and resume use
`staff_account_banned`, which checks both the account enforcement profile and
the legacy staff table. The fresh-session INSERT trigger also checks character
enforcement. Live status reads both ban stores. The account sanction projection
has no admission reader.

## Native staff decision and admission

The signed native ban and unban continue to commit their operation, receipt
evidence and session captures under the current issuer generation and admission
relation locks. Migration 3671 installs the actual restriction in the existing
enforcement store in that transaction. The subject is the signed Character in
its existing World. The native environment and operation ID identify its
enforcement stream. The backfill scopes each legacy ban to its original signed
Character and retains its expiry and lift history. Previously captured sessions
retain their disconnect evidence. Admission assumes one Game database per
deployment environment. Native unban lifts matching native decisions, while
other sanctions retain their own decision revisions.

Fresh admission, resume and live status check the same account/Character
enforcement predicate. Migration 3624's INSERT guard remains the durable
backstop. Unban advances the native stream to revoked without releasing
captured sessions. A repeated signed request uses its historical result and
cannot reapply the effect. Changing the signed request under the same operation
ID cannot reuse the effect.

## Native mute and unmute

Migration 3671 also backfills native mutes into the Enforcement store and writes
the current restriction under the signed native transaction. The native mute
profile preserves its chat and spell restrictions and its staff environment
binding. Platform MUTE keeps its existing wire profile and chat semantics.
Native inspect, the chat and spell gates, and unmute read the Enforcement
decision. The signed operation and historical replay still use the retained
native evidence.

## Staff decisions and warning delivery

The durable staff executor resolves the current account and Character under the
Enforcement and admission locks. It maintains the Platform-issued account
revision in the existing Enforcement rows. Character bans and namelocks fence
the captured session generations. A pending account request records the intent
without adding an admission restriction.

The native server modal query offers pending warnings only to the fenced
account or Character. A matching modal answer acknowledges the durable
warning. A lost connection before acknowledgement leaves the warning available
on the next admission. Private notations stay outside the player surface.

## Negotiated Game result and account authority

The 2026-12-07 decision sets R3 for warning, notation, namelock, temporary
ban and unban, and R4 for permanent ban. ADM hello advertises staff version 1
only to a configured peer with an environment-pinned signer policy and
result key. The peer selects result revision 2. Each request takes the
existing attempt and commit-time authority fences. Permanent ban also
reproduces the approved Game preview from the current locked impact.
Dry runs persist preview evidence and return a null operation result.

Revision 2 publishes typed warning, notation, namelock, temporary ban,
permanent ban and unban results. A warning receipt means the private modal
was recorded. Its acknowledgement remains a separate gameplay event.
`staff.ban` and `staff.unban` of an account record a handoff in the
same Enforcement relation and return a signed in-progress receipt.
`progress` carries `step=1`, `of=2` and the closed
`Platform account enforcement applies` code. `result`, `error`,
`dry_run_preview` and `completed_at` are null. The signed
`game_ledger_id` is a UUIDv7 and supplies the pending receipt's result-key
validity time. Platform owns the terminal account decision and issues the
security-revocation event on ban. The
ADM-01 `sanction.ban.account` and `sanction.revoke` forms keep their
existing Game-owned account decision, preview and revision 1 results.
Migration 4133 keeps checking those restrictions at admission. Migration
4223 adds the unseen-account handoff lookup and the account-ban index for
the security-revocation admission check.

## Snapshot and replay framing

The negotiated ADM hello selects the version. Game commits the exact signed
revision 2 frame in the existing result journal and effect ledger with
its request ID and owner epoch. Game
retries that frame byte for byte until Platform returns
`{"status":"recorded"}`. Platform dispatches each operation ID once and
reconciles lost replies from the authenticated Game effect ledger. The
authority snapshot is the closed, monotonic GPO-0 grant replacement.
A conflicting reuse is a durable no-effect receipt. A failed ledger read
leaves the attempt unresolved.

The account security cut is Platform's existing, ordered mTLS revocation
journal. Game resumes `oteryn.security_revocation_stream_page.v1` from the
durable `v1:<position>` cursor. The cursor is independent of the signed
staff sanction revision and of the native security generation. Receipt,
generation floor and cursor advance in one transaction. A page whose
cursor skips a committed position leaves the previous cut in place. For an account
ban, admission compares the signed grant's issuance time with the
Platform event time. This covers pre-ban credentials whose security
generation stayed the same and permits fresh grants issued after lift. After losing a
cursor, Game can replay the retained journal from the null origin. Event
identity and the committed payload make replay safe. A missing authoritative
read makes new admission and resume unavailable under the existing 30-second
freshness gate. Platform's access check refuses new grants during the ban
and permits fresh grants after the lift. Existing session fences remain
terminal. The Game MUTE/JAIL command stream retains its own unchanged
cursor, receipts and wire profile.

An expired or truncated Platform security journal requires a consistent
Platform snapshot and a resume cursor before restoring new admission.
The current Platform reader offers the retained journal and has no
expired-cursor snapshot frame. The Game implementation adds no endpoint or
local account-ban authority for that case. Deployment of the negotiated
results depends on the Platform consumer accepting revision 2 and the
pending code.

The current Game deciding owner refuses JAIL with `UNSUPPORTED`. The fresh
stream regression checks that refusal, immutable replay, and the absence of a
restriction. The `adm-mj` lane owns the Game-defined confinement area and its
runtime enforcement.
