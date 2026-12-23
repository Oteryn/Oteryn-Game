# Shard ROWS=100:110 — run report

**Result: the run never started the tests.** It stopped in the Node boot artifact step, before PostgreSQL, the server and the client were launched. No `summary.txt` and no `result.json` were produced.

| Field | Value |
|---|---|
| Rows | 100:110 |
| Pinned commit | 48d60a146a405de22bb5324ab835cb04cc4bd5c8 (detached for the run) |
| Start / end time | not recorded by the script; run ended about 2026-12-23 12:09 UTC |
| Seconds | not measured |
| Exit code | 15 (from `tools/qualification/node_boot/prebuilt.py unpack`) |
| `nproc` | 4 |
| Memory | 16087 MiB total, about 15421 MiB available at check time |

## Last error lines (from run.log)

```
main_variant=qualification-clock
needs_default=false
default_variant=qualification-spawn
needs_world=true
Node boot prebuilt unpack: Node boot artifact does not match this checkout and build variant
EXIT=15
```

The error is raised at `tools/qualification/node_boot/prebuilt.py:178` in `verify_manifest`. The manifest of the downloaded GitHub-built `node-boot-build` artifact does not match the identity of this checkout and build variant. The step ran after the artifact download succeeded, so the failure is not caused by this container (no missing tool, Docker, permission, disk or proxy problem was seen).

## Container problems and fixes

None. No container cause was found, so nothing was changed. Per the instructions I did not edit the tests, the server, or anything under `tools/`, and I did not retry. Retries would only repeat the same identity check against the same artifact.

## What is needed to continue

The artifact built on GitHub must be built from the same checkout and build variant (`qualification-clock` as the main variant, `qualification-spawn` as the default variant). Rebuilding or re-selecting the artifact for commit 48d60a14 is a repository/CI step, not a container fix.

## Files

- Shard script staged at `/srv/oteryn-shard-tool/shard.sh`
- Full run log (redacted) at `/srv/oteryn-shard-tool/run.log`
