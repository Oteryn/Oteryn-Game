# OTERYN_GAME_PLATFORM_CATALOG_EXPORT_V1 acceptance — 2026-12-06

## Decision

Game accepts the `OTERYN-GAME-PLATFORM-CATALOG-V1` testing/pre-production catalogue exchange at Game revision `7c90fee452ee8fede4bb2075c5f8d7c9e7de340c`, together with the authenticated publication profile added by this change. The profile reuses, rather than replaces, `GAME-CHAR-CMD-0` internal mutual-TLS authentication from `OTERYN_GAME_CHARACTER_AUTHORITY_COMMANDS_V1.md` §3.

This acceptance is limited to testing and pre-production compatibility. It does not authorize production publication, production credentials, deployment, activation or traffic. Each requires separate production authority and the remaining publication wire named in the catalogue contract §12.

The fixture manifest's `game_consumer` pin (`e2152d050038cecdb3728c222af2ac184e1cac5a`) is the consumer revision Platform recorded with the original vectors; it predates the `pvp_type`/`region` parser. The parser this record checks is the one at staging `4e62e5f176276bd62a5dd43b5dbc1f07f7ef85b3`: its `crates/platform-client/src/lib.rs` consumer (channel members at lines 330-341, the forbidden-field list with `endpoint` at line 377) requests `GET /v1/client/directory`, parses root members `epoch` and `worlds`, and parses each channel as `id`, `name`, `pvp_type`, and `region`; each world must also contain a `characters` array whose entries are `id` and `name`. It rejects an `endpoint` member as a forbidden gameplay field. The fixture test `crates/platform-client/src/native_login/directory_fixture_tests.rs::directory_anonymous_is_accepted_without_a_bearer` feeds a manifest-pinned fixture through the real request path and proves that the request is followed by successful directory parsing. The new positive fixtures are pinned to staging consumer `4e62e5f176276bd62a5dd43b5dbc1f07f7ef85b3` in the manifest and exercised through the real request path.

Native entry has two distinct starts. The browser-token path obtains OAuth authority, optionally enrolls a device, reads the bearer-authorized owner roster, and then fetches the directory (`apps/client/src/native_entry/authorize.rs:71-89,115-119`). The remembered-device path begins without a bearer, reads the roster through the device attempt, falls back to fresh browser authorization if that attempt fails, and then fetches the directory (`authorize.rs:71-74,90-118`). After either path completes selection, ticket issuance uses the bearer at `authorize.rs:264-268` or the device attempt at `authorize.rs:269-273`. Platform #1473 sequencing and whether directory access must be public before OAuth remain an open sign-off question; this record does not invent the unavailable Platform text. The test `directory_status_only_503_is_an_http_status_error` proves only transport-level conversion of a status-only `503` to `PlatformClientError::HttpStatus(503)`. It is distinct from app-level evidence that either entry path issues no ticket after directory failure, which is not supplied by that test.

## Accepted directory behavior

- The operation is GET-only at `/v1/client/directory`; GET idempotency and the existing `epoch` value are sufficient version/cache identity for this testing profile.
- An available registry returns `200` with the pinned Game parser schema recorded in `CROSS_REPOSITORY_CONTRACT_LOCK.json`.
- Accepted v1 (Platform `OTERYN_V2_CLIENT_DIRECTORY_CONTRACT.md` at `13bc306f`): an unknown, expired or revoked bearer returns `401` with body `{"error":"unauthenticated"}`, and every directory response carries `Cache-Control: no-store, private`, `Pragma: no-cache` and `Vary: Authorization`.
- `404` is the disabled-route result (Platform `portal-rs/crates/player-api/tests/directory.rs:81` at `13bc306f`); it is never a directory body and never means an empty registry.
- Proposed by Platform #1473, not accepted v1: an unavailable registry returns `503` and fails closed, never falling back to an empty `200`, cached authority or another registry. The Game client already treats any non-success status as an error before parsing.
- Owner character data is permitted only for the authenticated signed-in owner and only when LCFA permits its release. Anonymous/non-permitted publication uses an empty `characters` array because the pinned parser does not accept omission. No other account's characters may appear.
- The new positive fixtures cover one world with Antica, Obscura and Pythera, and an available empty registry. They use `OPTIONAL_PVP` and `OPEN_PVP`, the closed values parsed by the native client. These are directory presentation values and do not claim runtime readiness; runtime route/readiness authority remains with `OTERYN_GAME_NATIVE_RUNTIME_STATUS_PRODUCER_V1.md` §2.

## Evidence classification

- **PROVEN:** the Game parser and existing fixture test define and consume `epoch`, `worlds`, channel `id/name/pvp_type/region`, and character `id/name`.
- **PROVEN:** the Game parser rejects `endpoint` anywhere in the response.
- **PROVEN:** HTTP non-success status is handled before the directory parser, so `503` cannot be mistaken for an empty directory.
- **PROVEN:** native entry has separate bearer and remembered-device roster paths, both of which fetch the directory before their respective ticket calls (`apps/client/src/native_entry/authorize.rs:71-119,264-273`). The status-only `503` fixture proves transport error handling, not by itself the app-level absence of a ticket request.
- **PROVEN:** the directory decoder enforces at most 256 worlds, 128 channels per world, and 256 characters per world; World, Channel, and Character names are at most 96 UTF-8 bytes, regions are at most 32 UTF-8 bytes, and directory IDs are bounded text accepted by the `Directory*Ref` constructors (`crates/platform-client/src/lib.rs:274-363`). It does not validate those directory IDs as UUIDv7. Separately, the authenticated roster validates its character and World IDs as canonical UUIDv7 (`crates/platform-client/src/native_login/owner_characters.rs:33-43`), and Gateway login validates the selected character and optional channel IDs as canonical UUIDv7 before encoding (`crates/platform-client/src/native_login/gateway_request.rs:72-93`). The producer remains required to emit UUIDv7 identities; that producer requirement is not misstated as a directory-decoder guarantee.

## Decided fields and open gaps

1. The v1 fields are decided, not open: Platform `OTERYN_V2_CLIENT_DIRECTORY_CONTRACT.md` at `13bc306f` (ACCEPTED 2026-11-17) forbids `endpoint` and every other route key, requires channel `pvp_type` and `region`, names the character wire members `{id, name}` and requires anonymous `characters: []`. The pinned Game parser matches it.
2. Platform #1473 is the only open item. Its request for channel `state`/`endpoint`, `DirectoryCharacter{character_ref, display_name}` with omission, a `503` body without defined members, and pre-OAuth/public access diverges from the accepted v1 contract; it needs Platform sign-off as a new contract version or withdrawal. No unavailable JSON fixture is created because inventing wire is forbidden.
3. The two Game-side positive vectors live in `docs/contracts/fixtures/client-directory-v1-channels/` with their own manifest, so the Platform-pinned base set `client-directory-v1` keeps exactly four cases and no vector ends in a newline (Platform `oauth_fixture_tests.rs:65,161` at `13bc306f`). `directory_vector_sets_keep_the_platform_pin_predicates` checks both on the Game side.
4. The compatible positive fixtures and authentication reuse are accepted now; production stays disabled and the lock entry remains `PENDING_CANONICAL_MERGE` under pending pull request 3832.
5. Platform #1473 sequencing and its requested pre-OAuth/public directory access require Platform sign-off. The two native entry starts above do not establish that unresolved producer-access policy.

## Revision and authority

This record is authored from base `7c90fee452ee8fede4bb2075c5f8d7c9e7de340c`. Its eventual canonical revision is the protected merge commit, not this mutable branch head. Production remains disabled and `accepted_for_fnd02` remains false in the lock.
