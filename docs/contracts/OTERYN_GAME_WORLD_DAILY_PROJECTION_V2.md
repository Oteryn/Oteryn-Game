# Game World daily projection V2

Status: Game producer side of the Platform contract
`OTERYN_V2_WORLD_DAILY_FAMILY_CONTRACT_PROPOSAL.md`, revision 3, **ACCEPTED**
2026-11-07 (G-12). The Platform text owns the wire. This file records how Game
produces it. Consumer qualification and environment activation are separate gates.

Profile `oteryn-game-public-projections-v2`, family `world_daily`, operation
`PublishWorldDailyV2`, POST `/internal/v2/game-public/world-daily`. The family is
delivered only when `[platform.public_projections]` has both `enabled` and
`world_daily_enabled`. Both default to false. The V1 routes and the closed V1
watermark enum are unchanged, and there is no Platform-to-Game command.

## Calendar

Migration 4106 moved the server save from 06:00 to **10:00 Europe/Berlin** and
kept the persisted identifier `TIBIA_SERVER_SAVE_BERLIN_06`; epochs activated
under the 06:00 save carry `legacy_six_am`. The accepted Platform text still names
06:00. The producer does not hold an hour of its own. `effective_until` is the next
save after the epoch's `activated_at`, computed by the helpers that the reset
scheduler uses (`game_server_save_next`, `game_server_save_at`):

- a 10:00 epoch ends at the next 10:00; it lasts 23 or 25 hours over a DST change;
- a 06:00 epoch followed by another 06:00 epoch ended at the next 06:00;
- the 06:00 epoch during which the 10:00 save took effect ended at that 10:00.

Another calendar name or a missing revision withholds the World. The end is never
taken from the next observed epoch.

## Wire

Envelope, transport, mTLS identity, `F_pub` fence, retries and acknowledgement are
those of `OTERYN_GAME_PUBLIC_PROJECTIONS_V2.md`. Snapshot at most 131072 bytes,
watermark 512, response 256.

`daily` holds 0 or 1 records, members in order: `reset_epoch`, `effective_from`,
`effective_until`, `creature_key`, `boss_key`, `history_complete_from`, `history`,
`raids`. Boost keys have 1 to 255 bytes of `[A-Za-z0-9:._/-]`.

`history` holds at most 32 completed intervals, newest first, with `reset_epoch`,
`effective_from`, `effective_until`, `creature_key`, `boss_key`. The floor
`history_complete_from` is at most 30 days before the current start. It rises to
the oldest interval that is known without doubt: a missing boost row, an interval
that overlaps its successor (a manual reset inside one save day) or a bound ends
the coverage there.

`raids` holds at most 256 records, ascending and unique by (`started_at`,
`raid_key`), keys in byte order. Members in order:

- `raid_key`, 1 to 128 bytes;
- `started_at`, the committed firing time floored to seconds;
- `scheduled_at`, the exact slot that the firing committed, in seconds, or the
  literal `unavailable`. A subsecond slot is `unavailable`, never rounded;
- `state`: `running`, `done` or `cancelled`.

## Raid classification

The writer of a firing records its class in `public_daily_policy`:

| Value | Class | Effect |
|---|---|---|
| 0 | not recorded (rows older than migration 5240, or a writer without a class) | withholds the World |
| 1 | not a fixed calendar raid | never published |
| 2 | fixed calendar raid of the verified catalogue | published from `running` onward |

Class 2 is a catalogue raid with a `Calendar` or `PostSave` schedule. Chance-based
and Lua raids, operator triggers and claustrophobic raids are class 1. The class
and the slot are immutable and are never inferred from a key, from `source_kind` or
from schedule metadata. The catalogue scheduler commits no exact slot for its
firings today, so `scheduled_at` is `unavailable` for them.

## Publication, withholding and withdrawal

Migration 5240 captures the World in the transaction of each source change: a daily
boost row, the active reset pointer, and a class 2 or class 0 firing or its state
change. The World revision and the outbox row commit with that change. The
migration also captures every World that has an active epoch when it is applied.

A World is withheld, and the family watermark stays before the pending time, when a
boost key is missing, the calendar is unsupported, the interval has ended without
its reset, a firing has no class or lies outside the interval, two firings share
(`started_at`, `raid_key`), or there are more than 256 raids. The head then holds
an internal unavailable value. It is never sent, and it is never `daily: []`.

`daily: []` is sent only when the World leaves `game_world_reset_active`, which is
the exported-World inventory of this family.

`oteryn-game-ops public-projection resync --family world_daily --raise-epoch false`
derives every current and formerly exported World again and enqueues it. Only
`--family all` may raise the epoch.

## Migration number

The contract reserves 1410 to 1419. The producer replaces the closed family list and
the function wrappers of migration 2834 and uses the save helpers of 4106. On a new
database a 14xx file would run before both, so the migration is 5240.
