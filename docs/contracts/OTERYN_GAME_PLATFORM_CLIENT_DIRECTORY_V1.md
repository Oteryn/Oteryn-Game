# Oteryn Platform → Game client directory v1

Coordination ID `OTERYN-GAME-PLATFORM-CLIENT-DIRECTORY-V1`. Platform issue #1473. Wire schema `1.0.0`. Production activation has its own gate.

## 1. Authority

Platform serves public World and Channel labels and the authenticated owner's directory character labels. Game consumes the directory for topology selection. Game uses the separate authenticated roster to select a playable Character. Gameplay remains on `protocol-oteryn` with distinct World, Channel and Character identities.

Producer references below are relative to [Platform's client directory contract revision](https://github.com/Oteryn/Oteryn-Platform/blob/944759d5c40bacf6a7710727ba7b3c1e444331b2/docs/contracts/OTERYN_V2_CLIENT_DIRECTORY_CONTRACT.md). Game runtime references are relative to [the #3873 staging base at `41f5be0f`](https://github.com/Oteryn/Oteryn-Game/tree/41f5be0f455e22e0fb81771bcf54dc4a52235837).

## 2. Directory and transport

Use `GET /v1/client/directory` at the configured Platform API origin with no body or query. Omit `Authorization` for the public view. Use the native OAuth bearer accepted by `native-characters-v1` for the owner view. The Game client sends the bearer only when supplied (`crates/platform-client/src/lib.rs:163`, `:172`, `:196`, `:212`). Platform sends `Cache-Control: no-store, private`, `Pragma: no-cache` and `Vary: Authorization` on directory responses. A 200 carries `Content-Type: application/json`. Responses omit `ETag` (`portal-rs/crates/player-api/src/directory.rs:69`, `:77`, `:101` and `portal-rs/crates/player-api/src/lib.rs:63`).

A 200 body is UTF-8 JSON up to 1,048,576 bytes. Every field in the table is required. Display strings and opaque references are 1–96 UTF-8 bytes without control characters. The region label has a 32-byte ceiling. The Game decoder checks these bounds through `BoundedText` and treats directory references as opaque text (`crates/foundation/src/lib.rs:104`, `crates/platform-contracts/src/lib.rs:5`, `:24`, `:63`). Platform serializes canonical lowercase UUIDv7 World, Channel and Character IDs from their registry and roster identities.

| Member | Wire rule and Game mapping | Platform producer |
|---|---|---|
| `epoch` | JSON unsigned 64-bit integer → `DirectorySnapshot.epoch` (`ClientDirectoryEpoch`). Platform returns the public revision anonymously and adds the account snapshot's directory revision for authenticated reads. A missing account snapshot contributes zero. Game stores the value from each read. `crates/platform-client/src/lib.rs:286`, `:305` | `portal-rs/crates/player-api/src/directory.rs:163`, `:199` |
| `worlds` | Array of up to 256 Worlds → `DirectorySnapshot.worlds`. An empty registry produces `[]`. `crates/platform-client/src/lib.rs:50`, `:290`, `:307` | `portal-rs/crates/player-api/src/directory.rs:45`, `:134`, `:225` |
| `worlds[].id` | World reference → `DirectoryWorld.world_ref`. `crates/platform-client/src/lib.rs:357` | `portal-rs/crates/player-api/src/directory.rs:227`, `:248` |
| `worlds[].name` | Display name → `DirectoryWorld.display_name`. `crates/platform-client/src/lib.rs:359` | `portal-rs/crates/player-api/src/directory.rs:138`, `:228`, `:250` |
| `worlds[].channels` | Array of up to 128 Channels per World → `DirectoryWorld.channels`. `crates/platform-client/src/lib.rs:51`, `:312`, `:320`, `:361` | `portal-rs/crates/player-api/src/directory.rs:53`, `:139`, `:230`, `:251` |
| `worlds[].channels[].id` | Channel reference → `DirectoryChannel.channel_ref`. `crates/platform-client/src/lib.rs:331` | `portal-rs/crates/player-api/src/directory.rs:58`, `:231` |
| `worlds[].channels[].name` | Display name → `DirectoryChannel.display_name`. `crates/platform-client/src/lib.rs:333` | `portal-rs/crates/player-api/src/directory.rs:59`, `:141`, `:231` |
| `worlds[].channels[].pvp_type` | `OPTIONAL_PVP` or `OPEN_PVP` → `DirectoryChannel.pvp_type`. `crates/platform-client/src/lib.rs:335`, `crates/platform-contracts/src/lib.rs:53` | `portal-rs/crates/player-api/src/directory.rs:60`, `:232` |
| `worlds[].channels[].region` | Region display label → `DirectoryChannel.region`. `crates/platform-client/src/lib.rs:337` | `portal-rs/crates/player-api/src/directory.rs:61`, `:141`, `:232` |
| `worlds[].characters` | Array of up to 256 Character labels per World → `DirectoryWorld.characters`. Always `[]` anonymously. With a valid bearer, it contains only labels belonging to that account in this World. `crates/platform-client/src/lib.rs:52`, `:316`, `:321`, `:362` | `portal-rs/crates/player-api/src/directory.rs:120`, `:148`, `:252` |
| `worlds[].characters[].id` | Character reference → `DirectoryCharacter.character_ref`. `crates/platform-client/src/lib.rs:350` | `portal-rs/crates/player-api/src/directory.rs:65`, `:156` |
| `worlds[].characters[].name` | Display name → `DirectoryCharacter.display_name`. `crates/platform-client/src/lib.rs:352` | `portal-rs/crates/player-api/src/directory.rs:66`, `:152`, `:157` |

Platform emits the listed keys. The Game decoder rejects missing, mistyped and out-of-bounds members or unknown PvP values as `InvalidPayload`. An oversized body yields `ResponseTooLarge` (`crates/platform-client/src/lib.rs:226`, `:274`, `:311`). Game ignores other members except for the forbidden keys `host`, `port`, `endpoint`, `endpoint_uri`, `protocol`, `protocol_profile`, `ticket`, `credential`, `game_session`, `admission`, `route` and `address` at any depth. Any such key yields `ForbiddenGameplayField` (`crates/platform-client/src/lib.rs:280`, `:376`). The accepted #1473 revision omits `state` and forbids `endpoint`. Platform's consumer note describes an older Game parser. The Game decoder requires both `pvp_type` and `region` (`crates/platform-client/src/lib.rs:335`).

### Epoch changes and ownership transfers

The public revision increments once per transaction that adds or removes a World, changes its ID or name, or changes published Channel membership, identity or display metadata. The account snapshot directory revision starts at 1 on insert and increments when an update changes the projection epoch, projection revision or content digest. These are the triggers in `portal-rs/migrations/20261128121500_gap_acct_b01_client_directory.sql:26`, `:36`, `:44` and `:67`.

Platform commits a `TransferCharacterOwnership` receipt by updating `character_commands` to `TERMINAL` (`portal-rs/crates/characters/src/commands/storage.rs:271`, `:292`). The directory reads the unique owner roster, where the committed receipt can hide the seller's row immediately and requires the buyer's snapshot to cover the receipt before showing the row (`portal-rs/crates/player-api/src/directory.rs:148`, `portal-rs/crates/player-api/src/lib.rs:214`, `portal-rs/crates/characters/src/lcfa/store.rs:333`). Receipt publication leaves the public and snapshot directory revisions unchanged. A subsequent owner response can therefore carry different labels under the same epoch. A later qualifying snapshot update advances that account's revision. Clients must treat the epoch as a revision hint for these inputs.

**Platform follow-up.** Advance affected owner directory revisions atomically with a newly committed ownership receipt, preserving the public revision and idempotency on receipt replay. Cover an owner read after the receipt and before snapshot republication.

## 3. Outcomes and entry

| Status | Result |
|---|---|
| 200 | Directory snapshot. Game decodes an empty registry and marks every owner roster row unavailable for entry. |
| 400 | Query or nonempty body. |
| 401 | Invalid or unauthorized bearer, with `{"error":"unauthenticated"}`. Game maps this status to `Unauthenticated`. |
| 404 | Directory disabled because tickets are unavailable. The HTTP client returns `HttpStatus(404)`. |
| 413 | Request body exceeds the router's 2,048-byte request limit. |
| 429 | Authenticated directory budget exceeded, with `Retry-After: 60`. |
| 503 | Registry read failure returns exactly `{"error":"directory_unavailable","retryable":true}` without a trailing newline, with `Content-Type: application/json` and `Retry-After: 60`. Snapshot bounds and projection freshness failures return an empty body. The HTTP client returns `HttpStatus(503)` for either body. |

Platform handles these statuses in `portal-rs/crates/player-api/src/directory.rs:69`, `:89`, `:134` and `portal-rs/crates/player-api/src/lib.rs:100`, `:206`. Game branches on the status before reading the body. In native entry a failed directory fetch ends the attempt through the generic retry-login path. The error JSON and retry hint remain producer guarantees (`crates/platform-client/src/lib.rs:220`, `apps/client/src/native_entry/authorize.rs:115`, `apps/client/src/native_entry.rs:57`).

`authorize` starts with the remembered-device attempt. Without an active remembered session it starts browser OAuth, even if the registry is empty. After acquiring the OAuth or device roster, it fetches the directory with the OAuth bearer or anonymously for the remembered-device path. If the device roster request fails, it falls back to browser OAuth before the bearer directory read (`apps/client/src/native_entry/authorize.rs:60`, `:85`, `:93`, `:115`). The join uses the separately loaded roster. A character row is available only if the roster marks it available and its World is in the directory, so an empty registry prevents a playable selection after authentication (`apps/client/src/features/local-character-selection/mod.rs:71`, `:79`).

A valid preselected character can produce a Play action with `channel_id: None`. Game verifies the selected character and checks Channel membership only when the action supplies a Channel ID. After that check it requests the OAuth or device ticket. Gateway login forwards the optional value and encodes an absent Channel ID as JSON `null` (`apps/client/src/features/local-character-selection/mod.rs:115`, `apps/client/src/native_entry/authorize.rs:185`, `:264`, `:318`, `apps/client/src/native_entry.rs:192`, `crates/platform-client/src/native_login/gateway_request.rs:8`, `:86`, `:130`). A browser retry for a refused device ticket repeats OAuth, roster and directory reads and selection validation before requesting a replacement ticket (`apps/client/src/native_entry/authorize.rs:275`, `:385`).

The Game decoder accepts up to 256 character labels per World. The current Platform producer applies the tighter roster limit of 64 per account across all Worlds (`portal-rs/crates/player-api/src/lib.rs:25`, `:218`). Platform enforces anonymous emptiness and owner filtering at the producer. The Game decoder reads the same character array shape in either view and entry derives playable characters from the separate roster.

## 4. Fixtures

Platform PRs [#2126](https://github.com/Oteryn/Oteryn-Platform/pull/2126) and [#2129](https://github.com/Oteryn/Oteryn-Platform/pull/2129) pin the same seven vectors. The [Game fixture path](fixtures/client-directory-v1/) mirrors [the #2126 head at `15fde655`](https://github.com/Oteryn/Oteryn-Platform/tree/15fde6555d7c2e8b5a272b4992652f7cc0cc74f3/docs/contracts/fixtures/client-directory-v1) byte for byte. The Platform cases are independent snapshots, including the empty registry at epoch 3. The separate Game test sequence moves from the populated snapshot at epoch 7 to the empty registry at epoch 8.

| Case | Game outcome |
|---|---|
| `directory-anonymous` | Accept, with empty character arrays. |
| `directory-owner` | Accept, with owner-only character labels. |
| `directory-three-channels` | Accept, with three Channels in one World. |
| `directory-empty` | Accept the snapshot. With an empty registry, no character is playable after the roster join. |
| `directory-rejected-route-key` | Reject as `ForbiddenGameplayField` because of `endpoint`. |
| `directory-unknown-pvp-type` | Reject as `InvalidPayload` because of `HARDCORE_PVP`. |
| `directory-unavailable` | `HttpStatus(503)`. Entry stops without issuing a ticket. |
