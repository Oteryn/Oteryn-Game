# Oteryn Platform → Game client directory v1

Coordination ID `OTERYN-GAME-PLATFORM-CLIENT-DIRECTORY-V1`. Platform issue #1473. Wire schema `1.0.0`. Production activation has its own gate.

## 1. Authority

Platform serves public World and Channel labels and the authenticated owner's directory character labels. Game consumes the directory for topology selection. Game uses the separate authenticated roster to select a playable Character. Gameplay remains on `protocol-oteryn` with distinct World, Channel and Character identities.

Producer references below are relative to [Platform's client directory contract revision](https://github.com/Oteryn/Oteryn-Platform/blob/944759d5c40bacf6a7710727ba7b3c1e444331b2/docs/contracts/OTERYN_V2_CLIENT_DIRECTORY_CONTRACT.md). Game references are relative to [Game PR #3862 at `697c8ea6`](https://github.com/Oteryn/Oteryn-Game/tree/697c8ea6bda4c5054c358bf2632950d871b97b5d).

## 2. Directory and transport

Use `GET /v1/client/directory` at the configured Platform API origin with no body or query. Omit `Authorization` for the public view. Use the native OAuth bearer accepted by `native-characters-v1` for the owner view. The Game client sends the bearer only when supplied (`crates/platform-client/src/lib.rs:163`, `:172`, `:196`, `:212`). Platform sends `Cache-Control: no-store, private`, `Pragma: no-cache` and `Vary: Authorization` on directory responses. A 200 carries `Content-Type: application/json`. Responses omit `ETag` (`portal-rs/crates/player-api/src/directory.rs:69`, `:77`, `:101` and `portal-rs/crates/player-api/src/lib.rs:63`).

A 200 body is UTF-8 JSON up to 1,048,576 bytes. Every field in the table is required. Display strings and opaque references are 1–96 UTF-8 bytes without control characters. The region label has a 32-byte ceiling. The Game decoder checks these bounds through `BoundedText` and treats directory references as opaque text (`crates/foundation/src/lib.rs:104`, `crates/platform-contracts/src/lib.rs:5`, `:24`, `:63`). Platform serializes canonical lowercase UUIDv7 World, Channel and Character IDs from their registry and roster identities.

| Member | Wire rule and Game mapping | Platform producer |
|---|---|---|
| `epoch` | JSON unsigned 64-bit integer → `DirectorySnapshot.epoch` (`ClientDirectoryEpoch`). Platform advances the revision when that view changes. It uses the public revision plus the owner revision when authenticated. Game stores the value from each read. `crates/platform-client/src/lib.rs:288`, `:307` | `portal-rs/crates/player-api/src/directory.rs:163`, `:199` |
| `worlds` | Array of up to 256 Worlds → `DirectorySnapshot.worlds`. An empty registry produces `[]`. `crates/platform-client/src/lib.rs:50`, `:292`, `:309` | `portal-rs/crates/player-api/src/directory.rs:45`, `:134`, `:225` |
| `worlds[].id` | World reference → `DirectoryWorld.world_ref`. `crates/platform-client/src/lib.rs:359` | `portal-rs/crates/player-api/src/directory.rs:227`, `:248` |
| `worlds[].name` | Display name → `DirectoryWorld.display_name`. `crates/platform-client/src/lib.rs:361` | `portal-rs/crates/player-api/src/directory.rs:138`, `:228`, `:250` |
| `worlds[].channels` | Array of up to 128 Channels per World → `DirectoryWorld.channels`. `crates/platform-client/src/lib.rs:51`, `:314`, `:322`, `:363` | `portal-rs/crates/player-api/src/directory.rs:53`, `:139`, `:230`, `:251` |
| `worlds[].channels[].id` | Channel reference → `DirectoryChannel.channel_ref`. `crates/platform-client/src/lib.rs:333` | `portal-rs/crates/player-api/src/directory.rs:58`, `:231` |
| `worlds[].channels[].name` | Display name → `DirectoryChannel.display_name`. `crates/platform-client/src/lib.rs:335` | `portal-rs/crates/player-api/src/directory.rs:59`, `:141`, `:231` |
| `worlds[].channels[].pvp_type` | `OPTIONAL_PVP` or `OPEN_PVP` → `DirectoryChannel.pvp_type`. `crates/platform-client/src/lib.rs:337`, `crates/platform-contracts/src/lib.rs:53` | `portal-rs/crates/player-api/src/directory.rs:60`, `:232` |
| `worlds[].channels[].region` | Region display label → `DirectoryChannel.region`. `crates/platform-client/src/lib.rs:339` | `portal-rs/crates/player-api/src/directory.rs:61`, `:141`, `:232` |
| `worlds[].characters` | Array of up to 256 Character labels per World → `DirectoryWorld.characters`. Always `[]` anonymously. With a valid bearer, it contains only labels belonging to that account in this World. `crates/platform-client/src/lib.rs:52`, `:318`, `:323`, `:364` | `portal-rs/crates/player-api/src/directory.rs:120`, `:148`, `:252` |
| `worlds[].characters[].id` | Character reference → `DirectoryCharacter.character_ref`. `crates/platform-client/src/lib.rs:352` | `portal-rs/crates/player-api/src/directory.rs:65`, `:156` |
| `worlds[].characters[].name` | Display name → `DirectoryCharacter.display_name`. `crates/platform-client/src/lib.rs:354` | `portal-rs/crates/player-api/src/directory.rs:66`, `:152`, `:157` |

Platform emits the listed keys. The Game decoder rejects missing, mistyped and out-of-bounds members or unknown PvP values as `InvalidPayload`. An oversized body yields `ResponseTooLarge` (`crates/platform-client/src/lib.rs:228`, `:276`, `:313`). Game ignores other members except for the forbidden keys `host`, `port`, `endpoint`, `endpoint_uri`, `protocol`, `protocol_profile`, `ticket`, `credential`, `game_session`, `admission`, `route` and `address` at any depth. Any such key yields `ForbiddenGameplayField` (`crates/platform-client/src/lib.rs:282`, `:378`). The accepted #1473 revision omits `state` and forbids `endpoint`. Platform's consumer note describes an older Game parser. The #3862 decoder requires both `pvp_type` and `region` (`crates/platform-client/src/lib.rs:337`).

## 3. Outcomes and entry

| Status | Result |
|---|---|
| 200 | Directory snapshot, including an empty registry. Game accepts an empty snapshot and stops entry when no selectable World and Channel exist. |
| 400 | Query or nonempty body. |
| 401 | Invalid or unauthorized bearer, with `{"error":"unauthenticated"}`. Game maps this status to `Unauthenticated`. |
| 404 | Directory disabled because tickets are unavailable. Game maps this status to `DirectoryDisabled`. |
| 413 | Request body exceeds the router's 2,048-byte request limit. |
| 429 | Authenticated directory budget exceeded, with `Retry-After: 60`. |
| 503 | Registry read failure returns exactly `{"error":"directory_unavailable","retryable":true}` without a trailing newline, with `Content-Type: application/json` and `Retry-After: 60`. Snapshot bounds and projection freshness failures return an empty body. Game maps either form to `DirectoryUnavailable`. |

Platform handles these statuses in `portal-rs/crates/player-api/src/directory.rs:69`, `:89`, `:134` and `portal-rs/crates/player-api/src/lib.rs:100`, `:206`. Game branches on status before reading the body. A 503 becomes `HttpStatus(503)` at the HTTP client and requires a manual retry in native entry. The error JSON and retry hint remain producer guarantees (`crates/platform-client/src/lib.rs:220`, `apps/client/src/native_entry/topology.rs:12`, `:81`).

Before authentication, Game fetches the anonymous directory and selects an explicit World and Channel pair. After loading the separate owner roster, it revalidates the pair using the OAuth bearer directory or the anonymous directory for remembered-device authentication. A directory failure stops the attempt before ticket issuance. Gateway login sends the confirmed Channel ID (`apps/client/src/native_entry/authorize.rs:124`, `:183`, `:203`, `:288`, `apps/client/src/native_entry.rs:214`).

The Game decoder accepts up to 256 character labels per World. The current Platform producer applies the tighter roster limit of 64 per account across all Worlds (`portal-rs/crates/player-api/src/lib.rs:25`, `:218`). Platform enforces anonymous emptiness and owner filtering at the producer. The Game decoder reads the same character array shape in either view and entry derives playable characters from the separate roster.

## 4. Fixtures

Platform PRs [#2126](https://github.com/Oteryn/Oteryn-Platform/pull/2126) and [#2129](https://github.com/Oteryn/Oteryn-Platform/pull/2129) pin the same seven [vectors](https://github.com/Oteryn/Oteryn-Platform/tree/944759d5c40bacf6a7710727ba7b3c1e444331b2/docs/contracts/fixtures/client-directory-v1). The positive cases are independent snapshots.

| Case | Game outcome |
|---|---|
| `directory-anonymous` | Accept, with empty character arrays. |
| `directory-owner` | Accept, with owner-only character labels. |
| `directory-three-channels` | Accept, with three Channels in one World. |
| `directory-empty` | Accept the snapshot. Entry stops before authentication. |
| `directory-rejected-route-key` | Reject as `ForbiddenGameplayField` because of `endpoint`. |
| `directory-unknown-pvp-type` | Reject as `InvalidPayload` because of `HARDCORE_PVP`. |
| `directory-unavailable` | `HttpStatus(503)`. Entry stops without issuing a ticket. |
