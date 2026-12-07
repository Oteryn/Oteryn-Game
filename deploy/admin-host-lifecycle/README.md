# ADM-03 direct host start and status

Owner decision 2026-12-07 (#3841) accepts ADM-03 for test/staging. Both use
the signed `test` value in ADM-03 v1. The executor refuses every lifecycle verb
in the installed production environment with `ADM_FORBIDDEN`.

`HostExecutor` is the agent entry point for direct signed `start` and `status`.
The caller must supply authenticated local host inventory and an in-window,
unrevoked, purpose-bound ops key. ADM-01 cannot send requests to this entry
point. Direct start and status retain their R2 contract validation. The ADM-03
dry-run receipt carries the signed impact. The ADM-01 result envelope is
unchanged.

The native systemd unit is `oteryn-game-server.service`. The sudoers fragment
grants the dedicated local executor account exactly the command embedded in
the systemd adapter. The transport relay needs no sudoers entry. The fragment
is for test/staging only and requires a preinstalled, root-owned native unit
and launch configuration. Validate the fragment with `visudo -cf FILE` before
installing it mode 0440. Keep unit, drop-ins, and all executable and configuration
inputs out of the executor account's write access.

The unit's one-use launch binding must match the executor's installed binding.
The World and Channel are separate IDs. Migration 3672 grants the existing
read role a bounded lookup of exactly that launch and Channel. Start requires
an unused, unrevoked bootstrap authorization. The running receipt requires
the exact incarnation's committed Runtime readiness guard for its current
Channel ownership generation and the same systemd invocation on both sides
of the readiness read. An existing running unit with that proof is a no-op.

The local supervisor must supply a private, durable journal directory and a
dedicated host receipt key. The journal serializes callers with a file lock,
persists accepted, in-progress and final receipts, and binds each command ID
to its unsigned request digest and sequence. Lost or ambiguous issuance is
reconciled to a failed receipt at the last safe point, blocks a fresh start,
and never automatically repeats the systemd call. The current journal
retains up to 1,024 command records and refuses fresh admission at capacity.

## Integration remaining

- Install the credential-checked host socket and service, trust pin and
  inventory loader, and the ADM-03 transport. Wire the executor into them
  before enabling or advertising it.
- ADM-G4R at `0ec9c91d46cdfb87b8881492ee904810b899fba4` owns the fenced World
  admission effect. The fetched head has no drain effect or save receipt issuer.
- GPO-1 at `d9cf99bceafd9b0a83289315b4b060276e81ea84` provides a read-only
  Channel impact function and fenced maintenance windows. Its effects still
  depend on ADM-G4R.
  Stop, restart and deploy need the current fenced drain and save receipts
  before a unit stop. Deploy also needs release and staged directory
  verification plus an atomic build switch. This slice refuses all three.
- GPO-0 at `30c36bfd9f0740c61d6abbc753fbf697d6fff9d3` owns the shared ADM
  trust, effect authorization, preview digests and ledger integration.
  Delegated host operations, reconciliation clearance, host audit export
  and the other closed verbs remain unavailable. Real provisioning is out
  of scope under ADM-03.
