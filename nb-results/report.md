# Shard 230:240 report

- Shard: rows-230-240 (entry node_boot), pinned commit 48d60a146a
- Start: 2026-12-23T13:03:06Z (before the script ran)
- End: at or before 2026-12-23T13:18:47Z (script's FINISHED line seen at that check; exact end not recorded)
- Seconds (qualification run, from summary): 785
- Exit code: 1 (NODE_BOOT_FAIL, tests failed; not incomplete)
- nproc: 4
- Memory: 15 GiB total, about 15 GiB available at check time
- Disk (`df -h /`): 252G size, 24G used, 45G avail, 35% used

## summary.txt
```
exit=1 seconds=785 cpus=4
NODE_BOOT_RESULT=NODE_BOOT_FAIL
```

## Scenarios
- scenarios: 0 (none reported; result.json has an empty scenarios list)

## Failure cause
- Stage `seam_stages` failed with exit 101. All other stages passed: operator_setup, configuration_negatives, node_assigned_ready, control_socket_peer, character_bootstrap, graceful_shutdown, restart_without_supersession, superseding_replacement, signal_before_ready.
- Test `qualification::node_boot_seam_against_running_node` FAILED after 118.12 s with:
  `Error: Session(NotAdmitted(ProtocolError))`
- Last runtime event before it: `fresh_admission_pending phase=spell_facts`, then `listener_poll_slow ready=false ms=558`.
- Server logs during the run show `holder_busy`, `game durability root is not ready` and `SCHEDULER_JOB_FAILED` retries. These look like a consequence of the world not being ready, not the root cause. Not investigated further.
- The character command logs show `OPS_REJECTED` (E6005) "interpretation refused until generation 1 is admitted". Recorded only; not investigated.

Not fixed, not re-run, per instructions.
