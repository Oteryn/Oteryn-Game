# S12-GM-CONTRACT v1 — wspólny projekt Game / Platform

## Pytania do właściciela
1. Czy zatwierdzamy wspólnie profil `staff.*`? Zalecenie: tak, po akceptacji obu zespołów i dodaniu operacji do katalogu ADM.
2. Czy etykiety tutor/gm/god wymagają migracji rosteru? Zalecenie: jawna migracja bez automatycznego podnoszenia uprawnień.
3. Czy wymagamy osobnych kluczy dla środowisk? Zalecenie: tak; zablokować wdrożenie bez rozłącznych list zaufania.

Zaakceptowane: 10 akcji/minutę/aktor, 100/minutę/środowisko oraz 30 sekund
dopuszczalnej nieaktualności danych przy niedostępności Platform.

## Game activation on 2026-12-07

The owner decision and Game implementation apply to the existing ADM
command profile. The Game agent and Platform peer enable these commands
through authenticated hello when both support ADM result revision 2.
Platform deployment must opt in. [Game authority, snapshot and replay](GAME_ENFORCEMENT_PATHS.md)
[ADM result revision 2](../../admin-control/v1/revisions/2/result.schema.json)

## Authority and binding

The command uses the existing signed ADM request and result transports.
[ADR-0023](../../../architecture/ADR-0023-admin-control-plane-and-analytics-console.md)
[ADM-01](../../../architecture/ADM-01_ADMIN_CONTROL_PLANE_CONTRACT.md)
[ADM wire contract](../../admin-control/v1/README.md)

One staff action is one ADM request: `kind=command`, `operation_version=1`,
operation `staff.ban`, `staff.unban`, `staff.namelock`, `staff.warning` or
`staff.notation`. `action.schema.json` composes the ADM request schema with
this profile. The closed `params` contains only `sanction_id`, `expires_at`,
`sanction_revision`, `evidence_refs`, plus the ADM R4 control `preview_digest` (only for R4 with `dry_run` false).
The latter is required for executing R4, as required by ADM-01 §5; it is not
another staff identity or audit field. No duplicate actor, target, reason,
operation ID, timestamp or environment appears in params.

| Meaning | Single signed source |
| --- | --- |
| Command identity/idempotency | `admin_operation_id` |
| Request identity and replay | `request_id`, `nonce`, ADM 24-hour nonce protection |
| Actor and authorization | `actor.admin_id`, `roles`, `permission`, `mfa_at`, `step_up_at` |
| Second administrator | `approvals[]` |
| Request lifetime | envelope `issued_at` / `expires_at` |
| Target | `target.account_ref` (Platform account UUID string), `target.character_id` |
| Reason | `reason.code`, `reason.text`, `reason.ticket_ref` |

ADM-01 §3 binds command idempotency to `admin_operation_id` and immutable
canonical intent. Platform dispatches each operation ID once. Game retries
its durable result under the original request identity. Conflicting reuse
returns `ADM_IDEMPOTENCY_CONFLICT`. ADM signature verification and trust
lists bind the Platform signer, Game result key and serving route to the
deployment environment.

## Ownership, permissions and controls

Platform owns account bans, appeals, sanction revisions and Platform audit.
Game owns character ban, namelock, mute and jail enforcement. Game's
Enforcement store holds restrictions and pending account requests. The ADM
ledger retains Game effect, idempotency and approval evidence.

| Operation | actor.permission | Minimum risk |
| --- | --- | --- |
| staff.warning / staff.notation | game.sanction.write | R3 |
| staff.namelock | game.sanction.ban | R3 |
| staff.ban temporary / staff.unban | game.sanction.ban | R3 |
| staff.ban permanent | game.sanction.ban | R4 |
| World actions (existing separate operations) | game.player.moderate | ADM operation policy |

Reuse `game.sanction.read` for sanction inspection. Add no scopes.
Tutor, gm and god are roster product labels only: no automatic uplift and no
tier field in params. Enforce permission server-side, including revocation.
R3/R4 require step-up within five minutes of issuance; R4 requires prior dry run
and matching canonical preview digest. ADM-P2B enforces a second admin approval
of identical canonical intent, never self-approval; requester plus second admin
satisfy the two-person permanent-ban rule. Game independently checks ADM evidence,
approval freshness and preview match. Schemas cannot verify identity, approval
intent, signature validity, time freshness or semantic target ownership.

## Params and enforcement
`sanction_id` identifies the sanction being set or lifted. Ban/namelock require
params `expires_at`: UTC RFC3339 for temporary, null for permanent. This is
sanction expiry, separate from envelope request expiry. Other actions omit it.
Temporary expiry must follow decision time. `sanction_revision` is a monotonic
per-account Platform revision, within ADM safe-integer bounds, never session
generation. Platform allocates revisions transactionally. `evidence_refs` is a
bounded list of opaque Platform evidence references, never private player text.
Namelock targets a character (`target.character_id` required); notation may target account or character. Warning
is player-visible; notation is staff-only. Platform approves replacement names.

Platform commits decision, audit and delivery evidence atomically before dispatch.
The Game effect owner checks current authority against the resolved
World and account or character. Character ban and namelock capture the
affected session generations and block admission until lift or expiry.
Platform applies account ban through its access guard and existing
security-revocation stream. See the [Game replay and freshness cut](GAME_ENFORCEMENT_PATHS.md).

A warning uses the signed reason text as the private player message.
The text may contain up to 255 UTF-8 bytes and excludes control
characters. Game delivers the warning via server modal on the current
session or a later admission and records its acknowledgement. Notation
stays staff-only. World and Channel identities remain distinct.

## Results, audit and abuse prevention

`result.schema.json` references the closed revision 2 operation payload.
A successful Game decision carries the typed `staff_result`, sanction
ID, revision, `enforcement: applied` and `evidence_refs`. A successful
warning means Game recorded it for delivery. The player can acknowledge
that warning on a subsequent admission. Account ban and lift return a
signed `in_progress` receipt with the Platform account-enforcement code
and a null result. Dry runs carry a typed preview digest and null result.
Errors use the existing ADM status and error fields.

Platform owns admission rate limits of 10 actions per minute per actor
and 100 per minute per environment. Platform records actor, approval,
reason, target, canonical request and signed Game result evidence using
the existing audit retention and access rules. Game's authorization,
decision, retained signed result and effect-ledger receipt commit in one
transaction. Revision 1 result envelopes and payloads remain frozen.

## Phased implementation and tests
1. Contract: negotiate the result revision, register the staff operation pairs
   and cover signatures, replay, conflicting idempotency and approval evidence.
2. Platform: `portal-rs/crates/admin/src/control/` (store, signer, canonical,
   controls, http), `portal-rs/crates/admin/src/console/{approvals,audit}.rs`,
   `portal-rs/crates/support/src/sanctions/`,
   `portal-rs/crates/admin/src/rbac/catalog.rs`. Implement revision allocation,
   audit/outbox, approvals/appeals, reconciliation and limits. Test transactional
   rollback, expiry, permission revocation, identical-intent approval and replay.
3. Game server: `crates/gameplay/social-rules/src/staff.rs`,
   `crates/admin/{contracts,agent}/`, `apps/game-server/` admission/control paths.
   Test concurrent admission/ban, multi-node pending, restart after effect before
   acknowledgement, offline ban, revision reordering, snapshot gap and 30-second
   staleness; preserve existing session-generation fences.
4. Native panel: `crates/client-ui/src/features/0051-staff/`. Replace unsupported
   handlers with capability-gated inspect/reports and typed actions, reason,
   duration, approval/pending/error display. Test revoked permissions, duplicate
   submit, old clients and evidence privacy. Enable after shared server acceptance.

## Golden vectors and validation
Five golden files are full ADM structural request fixtures, not valid signed
commands: signature and R4 preview digest are explicit test placeholders. Validate
each against action.schema.json and admin-control/v1/request.schema.json with
Draft 2020-12 and format checks. Cryptographic executable vectors belong to the
ADM agent suite when implementations land; schema acceptance is not authorization.
Validate result.schema.json against the revision 2 result definition.
