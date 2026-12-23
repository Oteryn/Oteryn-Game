# Shard 230:240 — run report

**Status: the run never started its tests.** It stopped in the prebuilt-unpack step, before PostgreSQL, the server and the client were launched. No `result.json` was produced and `summary.txt` does not exist.

- Rows: 230:240
- Pinned commit: 48d60a146a405de22bb5324ab835cb04cc4bd5c8 (detached checkout, then switched back to the task branch)
- Start: 2026-12-23 ~12:08 UTC (`/srv/oteryn-shard/tmp/dl` created 12:08)
- End: 2026-12-23 ~12:09 UTC
- Seconds: about 60 (wall clock, not measured by the script)
- Exit code: 0 for the background wrapper, but the script itself failed; the script's own exit status was 15 (`prebuilt.py unpack` failed), per its `|| exit 15` branch.
- `nproc`: 4
- Memory: 15 GiB total, 7.3 GiB free at the time of the check

## Last error lines (run.log)

```
main_variant=qualification-clock
needs_default=false
default_variant=qualification-spawn
needs_world=true
Node boot prebuilt unpack: Node boot artifact does not match this checkout and build variant
```

## Diagnosis

- The artifact for `node-boot-build-qualification-clock` was downloaded from run 51324469013 and unpacked. `verify_manifest` in `tools/qualification/node_boot/prebuilt.py` (line 178) rejected it because the manifest identity does not match this checkout and the build variant. The platform source fetched from `platform_ref` is the likely difference, but this was not confirmed.
- This is not a container problem (no missing tool, Docker, permission, disk or proxy error). Per the instructions, the fix is limited to container causes, so I did not retry or change anything. Retrying the same script would hit the same check.
- Container checks at failure: Docker was reachable (the script starts `dockerd` only if needed), disk and memory were fine.

## Needed to proceed

The Node boot build artifact on run 51324469013 must match the checkout and platform ref in the shard plan. That means either a build of this commit and platform ref, or a plan whose `platform_ref` matches the artifact. This needs an owner decision, not a container fix.

No tests were changed, nothing under `tools/` was edited, and no credentials or database URLs were printed.
