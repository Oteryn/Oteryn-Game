# Delivery completeness and closeout

## Completion principle

A task is complete only when the requested observable outcome is delivered, not merely when code or documentation exists.

Classify every task as one or more of:

- architecture/contract;
- implementation;
- audit;
- repair;
- migration;
- operational/release;
- research/discovery.

Apply only relevant layers, but do not omit a required layer to reduce effort.

## Completeness layers

Where applicable verify:

- durable model/persistence;
- authoritative server/domain behavior;
- protocol/API contract;
- client/UI observable behavior;
- integration and failure behavior;
- tests and exact-head CI;
- E2E/user-observable acceptance;
- security/limits/privacy;
- documentation, migration and rollback;
- operational readiness and diagnostics.

For docs-only governance/architecture tasks, runtime layers may be `NOT_APPLICABLE` only with a concrete reason.

## Mechanic cards

Before starting a mechanic, check [MECHANICS_STATUS.md](tasks/MECHANICS_STATUS.md) and the [task archive](tasks/archive/) so existing work is not reimplemented. Every mechanic card must declare `type: mechanic` and include the `Reference parity` table required by [TASK_TEMPLATE.md](tasks/TASK_TEMPLATE.md): `Behaviour | Reference value/source (Tibia wiki, TibiaData, Canary/Crystal path) | Oteryn | Test`. Each behaviour row must be backed by a table-driven test with a cited reference value/source. Before claiming DONE (`status: completed` in lifecycle metadata), complete that evidence and leave the progress ledger that `tasks/MECHANICS_STATUS.md` points to untouched: mechanic PRs do not edit it, and one docs PR per wave updates its rows with file:line evidence.

## Required outcome evidence

Before readiness:

1. inspect the full changed-file list and diff;
2. map each acceptance criterion to evidence;
3. run focused/component checks;
4. run required real or synthetic E2E with truthful classification;
5. prepare all known task and PR closeout metadata;
6. freeze and record the exact final head in immutable PR/task-tracker evidence;
7. run mandatory full-diff self-review against that exact final head;
8. run an independent review/audit on the same exact head when required by the risk policy, owner or governing contract (the per-PR Codex review is not repeated per head; see `OWNER_FUNDED_AI_POLICY.md`);
9. run required checks on the same unchanged head;
10. verify no unresolved review threads/requested changes;
11. reconcile related/superseded PRs;
12. verify rollback or safe failure path where relevant.

## Final-head freeze and evidence placement

The delivery head is frozen only after implementation, task metadata, PR title/body and known scope declarations are complete.

After the freeze:

- do not add a task/checkpoint/timestamp commit merely to record a review/audit verdict, run ID, CI state or merge readiness;
- record review/audit and CI evidence in PR reviews, workflow runs, artifacts or another immutable evidence channel;
- do not close/reopen, rewind, amend, force-push or replace the PR merely to regenerate a required check;
- move the head only for a material repair, then repeat final diff self-review, applicable independent review (for the per-PR Codex review: a delta review of a P0/P1 repair, until clean) and exact-head CI;
- treat absent events and unassigned runners as classified infrastructure states, not as justification for content churn.

A commit cannot contain its own SHA. Do not create a self-referential follow-up commit merely to populate an exact-head field in the repository task record.

Post-merge archive movement may use a separate bounded closeout change when the merge commit was unknowable before the delivery PR merged.

## Review and audit policy

### Self-review

Self-review is mandatory for every delivery. It must challenge, not merely summarize, the implementer's result. Review at minimum:

- omitted paths/layers;
- architecture and ownership violations;
- security, concurrency and failure paths;
- unsupported claims;
- stale validation after head changes;
- cross-repository/current-vs-target mismatches;
- dead temporary workflows/instrumentation;
- unresolved compatibility/rollout holds.

Record reviewer identity/method, exact head and material findings. `PASS` requires zero open material findings.

### Independent review

A second genuinely independent reviewer is required when the trusted-base risk policy, owner or owning contract requires it. This includes high-risk authority/security/protocol/durable-data/production changes, safety-reducing governance changes and cases where material uncertainty/complexity makes self-review insufficient.

Independent review may be performed by a qualified human, a separate non-authoring agent/session, Codex or a dedicated independent audit workflow. For Game PRs the owner's rule of 2026-11-09 (`OWNER_FUNDED_AI_POLICY.md`, *Owner review rule for every PR*) requires one Codex review of every PR, then delta reviews of its P0/P1 repairs until clean (owner 2026-12-02); outside that rule Codex is not mandatory by name.

A review by the same agent/session that implemented or materially authored the change is self-review, not independent review. If independence is required and no genuine independent mechanism is available, the task is blocked rather than silently downgraded.

## E2E classification

- `PASS` — named scenario executed against named build/environment and observed required result.
- `NOT_APPLICABLE` — concrete explanation why task has no executable user/runtime outcome.
- `BLOCKED` — exact unavailable dependency/environment and nearest safe evidence recorded.
- `FAIL` — scenario executed and acceptance not met.

Do not call synthetic unit/integration tests real E2E.

## Merge gate

Integration may proceed only when the exact final head is unchanged and all applicable repository gates pass. A later build-affecting commit invalidates prior build/E2E evidence. A later docs-only commit still requires applicable governance/document validation on the new head.

A required check cannot be replaced by a local command, PR comment or manually asserted success. Trusted manual dispatch is acceptable only when it validates the open PR and exact frozen head and produces the repository-required context on that SHA.

Mandatory self-review must be clean. When independent review is required by the risk policy, that review must also be clean on the exact final head.

## Closeout

Do not close the lifecycle from a merge request/submission or an unverified merge result. Closeout begins only after the squash merge succeeds, the post-merge full gate is green and protected-main readback confirms the accepted candidate is integrated.

After that protected-main readback:

- record the integration commit/resulting state;
- archive task (or confirm the archive move that rode in the merged candidate, per `tasks/archive/README.md`) and release owned paths/leases;
- close/update linked Issue/programme barriers;
- mark superseded PRs intentionally terminal;
- preserve evidence and one next programme action, if any;
- do not leave an active task merely because the implementation PR integrated.
