# Shard ROWS=100:110 — run report

**Result: the tests ran and failed. `NODE_BOOT_FAIL`, exit 1, 0 scenarios.** The `seam_stages` stage failed with `Error: Session(NotAdmitted(ProtocolError))` on `qualification::node_boot_seam_against_running_node`. This is a test/product failure, not a container problem.

| Field | Value |
|---|---|
| Rows | 100:110 |
| Pinned commit | 48d60a146a405de22bb5324ab835cb04cc4bd5c8 |
| Start / end time | run4 ended about 2026-12-23 12:40 UTC; start time not logged by the script |
| Seconds | 493 (script-measured client time) |
| Exit code | 1 (`NODE_BOOT_FAIL`) |
| `nproc` | 4 |
| Memory | 16087 MiB total, about 15 GB available |

## summary.txt (full)

```
exit=1 seconds=493 cpus=4
NODE_BOOT_RESULT=NODE_BOOT_FAIL
```

## result.json

`nb-results/result.json`: `entry: node_boot`, `exit_code: 1`, `seconds: 493`, `result: NODE_BOOT_FAIL`, `incomplete: false`, no scenarios, captures or replays.

## Stages (from the redacted client log)

configuration_negatives PASS, node_assigned_ready PASS, control_socket_peer PASS, character_bootstrap PASS, **seam_stages FAIL (exit 101)**, graceful_shutdown PASS, restart_without_supersession PASS, superseding_replacement PASS, signal_before_ready PASS. Cleanup complete.

Failing detail: the seam test admits the character, then `join_prepare_failed phase=activity_scope` and `serve_end reason=disconnected` in `crates/gameplay/dispatch/src/gameplay_transport/connection/serve/mod.rs:838`. The test reports `Session(NotAdmitted(ProtocolError))`. Earlier in the log, the ops commands `character`, `assignment` and `content` were refused with `OPS_REJECTED` (`interpretation refused until generation 1 is admitted`). Those ops rejections may be expected negative checks, so they are not confirmed as the cause.

## Run history

1. **Run 1**: exit 15 at the qualification-clock prebuilt unpack. The artifact's embedded workspace path is `/home/runner/work/Oteryn-Game/Oteryn-Game`, which differs from this container's checkout.
2. **Run 2**: fixed by cloning the pinned commit at that builder path. qualification-clock unpack passed; failed at the platform unpack (`_platform` missing).
3. **Run 3**: fixed by a real clone of the pinned platform `08a8b857` at `_platform`. Platform unpack passed; the tests started; preflight failed with `invalid_prebuilt_platform` because `PLATFORM_SOURCE` pointed at `/srv/oteryn-shard/platform`.
4. **Run 4**: fixed by setting `PLATFORM_SOURCE` to the builder path `/home/runner/work/Oteryn-Game/Oteryn-Game/_platform` in the staged script (`/srv/oteryn-shard-tool/shard.sh`). Preflight passed; the test ran 493 s and failed at `seam_stages`.

Fixes 1 to 3 were path/setup changes in this container. The staged script change is local, under `/srv/oteryn-shard-tool`, not in the repo or `tools/`. No test, server or tool was changed.

## Files

- `nb-results/result.json` (committed)
- Redacted logs kept on disk: `/srv/oteryn-shard/tmp/out/qualification-client.log` and `/srv/oteryn-shard/tmp/out/node.log` (not committed)
- Full run log: `/srv/oteryn-shard-tool/run4.log`
