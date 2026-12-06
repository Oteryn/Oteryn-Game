# OTERYN_GAME_PLATFORM_CATALOG_EXPORT_V1 acceptance — 2026-12-06

## Decision

Game accepts the `OTERYN-GAME-PLATFORM-CATALOG-V1` testing/pre-production catalogue exchange at Game revision `7c90fee452ee8fede4bb2075c5f8d7c9e7de340c`, together with the authenticated publication profile added by this change. The profile reuses, rather than replaces, `GAME-CHAR-CMD-0` internal mutual-TLS authentication from `OTERYN_GAME_CHARACTER_AUTHORITY_COMMANDS_V1.md` §3.

This acceptance is limited to testing and pre-production compatibility. It does not authorize production publication, production credentials, deployment, activation or traffic. Each requires separate production authority and the remaining publication wire named in the catalogue contract §12.

The fixture manifest's `game_consumer` pin (`e2152d050038cecdb3728c222af2ac184e1cac5a`) is the consumer revision Platform recorded with the original vectors; it predates the `pvp_type`/`region` parser. The parser this record checks is the one at staging `4e62e5f176276bd62a5dd43b5dbc1f07f7ef85b3`: its `crates/platform-client/src/lib.rs` consumer (channel members at lines 335-338, the forbidden-field list with `endpoint` at line 377) requests `GET /v1/client/directory`, parses root members `epoch` and `worlds`, and parses each channel as `id`, `name`, `pvp_type`, and `region`; each world must also contain a `characters` array whose entries are `id` and `name`. It rejects an `endpoint` member as a forbidden gameplay field. The fixture test `crates/platform-client/src/native_login/directory_fixture_tests.rs::directory_anonymous_is_accepted_without_a_bearer` feeds a manifest-pinned fixture through the real request path and proves that the request is followed by successful directory parsing. The new positive fixtures are pinned to staging consumer `4e62e5f176276bd62a5dd43b5dbc1f07f7ef85b3` in the manifest and exercised through the real request path. Native entry obtains OAuth authority first (`apps/client/src/native_entry/authorize.rs:71-80`), then reads the owner roster and directory (`authorize.rs:85-119`), and only after a selection issues the native ticket (`authorize.rs:264-268`). A status-only directory `503` returns `PlatformClientError::HttpStatus(503)` and stops this path before ticket issuance.

## Accepted directory behavior

- The operation is GET-only at `/v1/client/directory`; GET idempotency and the existing `epoch` value are sufficient version/cache identity for this testing profile.
- An available registry returns `200` with the pinned Game parser schema recorded in `CROSS_REPOSITORY_CONTRACT_LOCK.json`.
- An unavailable registry returns `503` and fails closed. It must not fall back to `404`, an empty `200`, cached authority, or another registry.
- `404` is not a directory result.
- Owner character data is permitted only for the authenticated signed-in owner and only when LCFA permits its release. Anonymous/non-permitted publication uses an empty `characters` array because the pinned parser does not accept omission. No other account's characters may appear.
- The new positive fixtures cover one world with Antica, Obscura and Pythera, and an available empty registry. They use `OPTIONAL_PVP` and `OPEN_PVP`, the closed values parsed by the native client. These are directory presentation values and do not claim runtime readiness; runtime route/readiness authority remains with `OTERYN_GAME_NATIVE_RUNTIME_STATUS_PRODUCER_V1.md` §2.

## Evidence classification

- **PROVEN:** the Game parser and existing fixture test define and consume `epoch`, `worlds`, channel `id/name/pvp_type/region`, and character `id/name`.
- **PROVEN:** the Game parser rejects `endpoint` anywhere in the response.
- **PROVEN:** HTTP non-success status is handled before the directory parser, so `503` cannot be mistaken for an empty directory.
- **PROVEN:** native entry obtains OAuth authority before fetching the directory and issues a ticket only after directory-backed selection (`apps/client/src/native_entry/authorize.rs:71-119,264-268`); therefore a directory `503` stops entry before ticket issuance.
- **PROVEN:** the parser enforces at most 256 worlds, 128 channels per world, and 256 characters per world; World, Channel, and Character names are at most 96 UTF-8 bytes, regions are at most 32 UTF-8 bytes, and their IDs are canonical lowercase UUIDv7 values (`crates/platform-client/src/lib.rs:50-52,294-359`; ID constructors in `crates/platform-contracts/src/lib.rs`).

## Open gaps

1. Platform #1473 requests channel members `id`, `name`, `state`, and `endpoint`. The pinned Game parser instead requires `id`, `name`, `pvp_type`, and `region`, and explicitly rejects `endpoint`. No compatible `state` vocabulary or safe endpoint representation is supplied by the packet or Game contracts. A canonical merge must reconcile this before the requested Platform schema can be accepted.
2. Platform #1473 requests `DirectoryCharacter{character_ref, display_name}` and omission when LCFA disallows release. The pinned parser requires `characters` and reads `{id, name}`. A canonical merge must choose compatible member and omission semantics.
3. Platform #1473 requires a body with the `503` unavailable result but supplies no body members or result code. No unavailable JSON fixture is created because inventing wire is forbidden. The lock records the HTTP behavior while leaving the body schema pending.
4. Because gaps 1–3 are wire incompatibilities, the Platform-requested schema is not accepted for production or canonical merge by this record. The compatible positive fixtures and authentication reuse are accepted now; the unresolved parts remain `PENDING_CANONICAL_MERGE` under pending pull request 3832.

## Revision and authority

This record is authored from base `7c90fee452ee8fede4bb2075c5f8d7c9e7de340c`. Its eventual canonical revision is the protected merge commit, not this mutable branch head. Production remains disabled and `accepted_for_fnd02` remains false in the lock.
