# Release versioning contract

Status: DRAFT. Owner consent 2026-12-23. Takes effect after the staging to main promotion.

## 1. What gets a version

One version per artifact that ships on its own:

| Artifact | Version source | Carries |
|---|---|---|
| Client (`oteryn-client`, launcher, installer) | own `version` in `apps/client/Cargo.toml` | release id |
| Game server (`oteryn-game-server` and its tools) | own `version` in `apps/game-server/Cargo.toml` | release id |
| Platform (`oteryn-portal`: website, admin panel, login, internal API, worker, gateway) | `portal-rs` workspace `version` | release id |
| Edge (`oteryn-edge`) | its existing image tag | image tag |

The Platform roles are one binary and one image, so they share one version. Content has no version
of its own: the server commit and the World digest identify it. Library crates stay at `0.1.0`.

## 2. Format

`<x.y.z>+<channel>.<route>.g<first 12 hex of the commit>`, the grammar that the client already
validates in `apps/client/src/build_info.rs`: at most 50 bytes, channel `dev`, `preproduction` or
`stable`, route `ci`, `rel` or `local` (`local` only with twelve zeros). Machine-readable places also carry the full 40-character
commit.

- `x`: a break that players or operators must act on. It stays `0` until the public opening.
- `y`: every promotion to `main` that changes the artifact.
- `z`: a repair released between promotions.

## 3. Who changes it

Only the coordinator raises a number, in the promotion or directly after it. Lanes never do so in
their own PRs. A released number is never reused for another commit.

## 4. Compatibility is separate

No component accepts or refuses another one by comparing `x.y.z`. Separate compatibility checks
decide. These exist: capability negotiation between client and server, the `/internal/v1` contract
versions, and the World file against the node configuration (`world_bundle_gate`). These are missing
and belong to the work in section 7: the node does not check the highest migration of its database,
does not compare the World file with the active epoch in the database, only skips on a different NPC
catalogue digest, and does not compare a protocol version in the game handshake.

A too old client is refused by its Downloads **release sequence** for its channel, never by the
version text, and it must show the existing "Update required" message with the download address.
The portal finds the sequence itself: it looks up the release id from `client_build` in its verified
Downloads history for the channel. The client's own claim of a sequence decides nothing. A release
id that is not in the history (`dev`, `local`, `ci`) is admitted on the test environment and refused
in production. `client_build` is reported by the client, so this is a compatibility check and not a
security control.

The minimum sequence never goes down and is never above the current sequence. A client rollback
below the minimum is refused even with explicit rollback authorization, so the minimum is raised
only when no such rollback is wanted.

Downloads channels map to release channels: `stable` to `stable`, `beta` to `preproduction`. `dev`
builds have no Downloads release and no sequence.
The client derives its Downloads channel and Downloads release id from its release id at compile
time; no other release value is a build input, except the pinned update root.

The Downloads release id is `<x.y.z>-<stable|beta>.g<12 hex>`, at most 64 bytes including a `~n`
suffix, because the updater also names the installed directory after it. The signed policy keeps its
schema, since existing clients reject unknown fields: `current_version_display` holds the client
release id. The client never compares the two ids with each other.

The `~n` suffix exists only in the updater's local directory name, never in the signed policy or a
target path.

The client does not carry its own sequence and needs none. A refusal therefore always contains the
update pointer (channel, download address, minimum sequence), also for a client that sends no
`offer.release`. If the release id cannot be parsed, the pointer names `stable`. The download address
is fixed in the client, so that a server cannot send players to another page. The check stays off
until a client that handles this refusal without `offer.release` has been released; earlier builds
show a generic connection error.

The coordinator picks the sequence together with the version and records it in the release record: per
channel, the next number above the highest one published or already picked. Gaps are allowed. Releases of a channel are published in number order; an unpublished lower number can
never be published later and gets a new one. A published release id keeps its
sequence, display text and files, except files that are later revoked.

## 5. Release manifest

Each environment has one manifest that states what runs there, with its schema version and the time
it was written:

- Game: release id, full commit, image digest, highest migration, World digest;
- public catalogue: digest and schema version;
- Platform: release id, full commit, image digest; Edge: image digest;
- client: release id, Downloads channel and sequence, minimum accepted sequence.

The installer writes it from what it verified and started; the portal never declares a Game
version itself and shows "no data" when the manifest is missing or invalid. A server or Platform
rollback selects an earlier manifest and never rebuilds. It is allowed only when
the earlier server accepts the database at its current migration.

## 6. Where it is visible

- client: About dialog (exists), and the server version once the server sends it;
- server: `--version` (exists), boot report, log, and the full build id in `server_build_id`;
- Platform: `--version`, admin system page, `portal_build_info` with the commit;
- images: `org.opencontainers.image.version` beside the existing `revision` label.

## 7. Work after the promotion

1. Server lane: own server version, release id in the server, one full build id in all audit rows
   (`npc_command.rs`, `admin_action_audit.rs`, `cast_audit.rs`, and `character_authority.rs`, which
   has its own form today); a named refusal at boot when the database migration, the active World
   epoch or the NPC catalogue does not match; a supported World change on an existing database.
2. Client lane: own client version; Downloads id and channel derived from the release id; the
   updater compares Downloads ids in its own channel; the launcher's package
   check accepts the Downloads directory name; update and maintenance refusals are shown without a
   sent release.
3. Platform lane: Platform release id, minimum client sequence per channel, manifest on the admin page.
4. Content lane: read-only list of content changes between two commits, for release notes.
5. Coordinator: image labels and client number in `full-stack-e2e.yml` and `merge-group-gate.yml`
   (owner consent 2026-12-23), manifest in the installer, git tags `client-v…` and `server-v…`.
6. One end-to-end test in which a too old client is refused with the update message.
