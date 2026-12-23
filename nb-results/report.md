# Shard run report: ROWS=0:10

**Result: the run did not start the tests.** The shard script stopped at the binary-unpack step with an artifact mismatch, so there is no `summary.txt` and no `result.json`.

| Field | Value |
|---|---|
| Rows | 0:10 |
| Checkout commit | 48d60a146a405de22bb5324ab835cb04cc4bd5c8 (detached) |
| Start (UTC) | 2026-12-23 ~12:08 |
| End (UTC) | ~12:08 (ended in under a minute) |
| Seconds | < 60 |
| Exit code | 0 reported by the background task, although no test ran |
| `nproc` | 4 |
| Memory | 16087 MiB total, 7450 MiB free at check time |
| Output dir | /srv/oteryn-shard/tmp/out (empty) |

## Last lines of run.log (verbatim)

```
main_variant=qualification-clock
needs_default=false
default_variant=qualification-spawn
needs_world=true
Node boot prebuilt unpack: Node boot artifact does not match this checkout and build variant
```

## summary.txt

Not produced (file does not exist).

## result.json

Not produced (file does not exist).

## Container problem and fix

- The failure is not a container problem. It is not a missing tool, Docker, permission, disk or proxy failure. The script reports that the prebuilt Node boot artifact from GitHub does not match this checkout and build variant (`qualification-clock`).
- I did not change the tests, the server, `tools/`, or TLS settings, and I did not retry, because a retry would hit the same mismatch.
- Likely cause, to be confirmed by the owner: the shard script was taken from `HEAD` of `claude/happy-davinci-ijz3wy-sub1`, while the checkout is pinned to `48d60a14`. The binary artifact is probably built for a different commit or variant.
- Next step for the owner: publish or select a Node boot artifact built for `48d60a14` and the `qualification-clock` variant, then rerun.
