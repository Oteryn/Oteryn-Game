# Oteryn Game → Platform Game Catalog Export v1

- Contract ID: `oteryn.game-platform-catalog`
- Schema version: `1.0.0`
- Native authority ID: `oteryn-native`
- Producer owner: `Oteryn/Oteryn-Game`
- Consumer owner: `Oteryn/Oteryn-Platform`
- Coordination ID: `OTERYN-GAME-PLATFORM-CATALOG-V1`
- Status: **PROPOSED until this exact contract is merged to protected `main`**
- Production publication: **NOT ENABLED**

## 1. Purpose

This contract freezes the first deterministic Game-owned physical snapshot profile that Platform may implement as an inactive native Game Catalog consumer.

It implements the producer-side choices intentionally deferred by Platform's accepted native semantic boundary at `Oteryn/Oteryn-Platform@20f8aac95ae1b890ec6ebe8a705dda7dfb6674d4`, `docs/contracts/OTERYN_V2_GAME_CATALOG_CONTENT_CONTRACT.md`.

This contract does not make Platform authoritative for gameplay content and does not make Atlas, Canary, CrystalServer, Wiki, migration evidence or display names native content truth.

## 2. Decision timing

**Must decide now:** yes. Platform cannot implement an exact native consumer while producer bytes, capability vocabulary, identity form and failure semantics remain unspecified.

**Not decided here:** final Oteryn World Project/Bundle encoding, production signing/auth transport, deployment, retention service, broad content population, or production activation.

A successor version is justified by measured scale, new native content families, authenticated transport requirements, or a proven semantic incompatibility.
## 3. Authority and source boundary

Only canonical native Oteryn content may populate authoritative records.

For schema `1.0.0`, `source_revision` is an exact lowercase 40-hex commit SHA from `Oteryn/Oteryn-Game`. It pins the Game source state from which the normalized native catalogue input was derived.

`authority_epoch` is a Game-issued opaque stable token. It is not inferred from a branch, timestamp or release label. The committed fixture value `preproduction-unallocated` is deliberately non-production and grants no activation authority: it serves offline checks and inactive import.

`testing-1` is the Game-issued authority epoch for testing. Only the public view profile `oteryn:profile.public-content-view-v1` may carry it, and only when the build is started with the testing option. A consumer may activate a snapshot with this epoch only in an environment that is configured as non-production; a production consumer must refuse it, whatever its other fields say. An environment that does not state that it is non-production counts as production. Activation makes the public catalogue readable there. It grants no production, player admission, World or Channel authority. The epoch is part of the activation fence and is not ordered: two snapshots with the same epoch are told apart by `source_revision` and `snapshot_id`.

Which World runs a snapshot, and in what order snapshots were deployed, is stated outside this artifact by the running node or its installer. A consumer must not infer it from `source_revision`, `generated_at` or the epoch. Deploying an older snapshot again is a new deployment and is allowed.

`ruleset_id` and `content_profile_id` are stable namespaced Game identifiers. A consumer must not replace either with protocol version, display version or legacy datapack identity.

The v1 producer input boundary is normalized `NativeCatalogInput` derived from the canonical native semantic graph/registries. The public view profile uses the validated WorldProject loaded by Game's shared CONTENT loader.

## 4. Stable identity

Entity and relation identity uses native namespaced keys compatible with accepted `ContentKey` semantics, for example:

```text
oteryn:item.currency.crystal_coin
oteryn:creature.dragon
oteryn:relation.dragon_loot_crystal_coin
```

Legacy numeric IDs, Canary/TFS IDs, client IDs, file paths and display names are never canonical native identity. They may appear only inside explicitly provenance-scoped data fields in a later reviewed capability contract.

Schema v1 rejects non-namespaced canonical keys.
## 5. Capability taxonomy

Schema v1 has this closed capability vocabulary:

- `item`
- `creature`
- `creature_loot`
- `npc`
- `npc_shop`
- `spell`
- `quest`
- `achievement`

One further capability, `town`, is written but switched off. It is not part of the closed
vocabulary: no build emits it unless the operator asks for it (§16, *Optional `town` capability*),
and a consumer without a `town` reader keeps rejecting it as unknown.

Each capability has separate `support` and `completeness` state.

`support` is one of `supported | unsupported`. `completeness` is one of `complete | partial | unknown`.

An unsupported capability MUST have `unknown` completeness. A required capability MUST be declared `supported` or production fails closed.

`partial` and `unknown` never prove authoritative absence. Only a `supported + complete` capability may carry authoritative tombstones for that capability.

An empty array under `partial`, `unknown` or `unsupported` means only that no records are present in this snapshot; it does not mean the native game has none.
## 6. Snapshot envelope

Canonical JSON contains exactly these top-level fields:

```text
contract_id
schema_version
snapshot_id
content_authority_id
authority_epoch
source_revision
generated_at
ruleset_id
content_profile_id
required_capabilities
capability_manifest
completeness_manifest
entities
relations
tombstones
payload_digest
```

`generated_at` is caller-supplied RFC3339 UTC to whole seconds. The producer never reads wall clock implicitly.

`payload_digest` is `sha256:<64 lowercase hex>` over canonical JSON of every field above except `snapshot_id` and `payload_digest`. Therefore provenance, including `generated_at`, is integrity-protected.

`snapshot_id` equals `payload_digest` in v1 and is content-addressed identity for the exact immutable snapshot semantics.
## 7. Record shapes

Entity records contain exactly:

```text
type
content_key
capability_id
data
```

Relation records contain exactly:

```text
type
relation_key
capability_id
source
target nullable
data
```

Tombstones contain exactly `content_key`, `capability_id`, and a bounded `reason`.

Entity keys are unique across one snapshot. Relation keys are unique. Every relation source and non-null target must resolve to an entity in the same snapshot.

An entity and tombstone for the same `content_key` is contradictory and rejected. Duplicate tombstones are rejected.
## 8. Canonical serialization

The physical v1 profile is UTF-8 JSON with:

- object keys sorted lexicographically;
- arrays canonicalized by semantic identity before serialization;
- compact separators `,` and `:`;
- Unicode emitted directly rather than ASCII escaping;
- no NaN/Infinity;
- no floating-point values in schema-v1 record data;
- signed 64-bit integer range only;
- exactly one LF after the serialized document when written as an artifact.

Equivalent unordered source collections must produce byte-identical snapshot bytes when all declared inputs, including `generated_at`, are equal.

Duplicate JSON object keys are invalid at the file-input boundary and fail before semantic processing.

## 9. Hard bounds

Producer v1 enforces these absolute maxima:

- input or output snapshot file: `268,435,456` bytes;
- capabilities: `256`;
- entities: `200,000`;
- relations: `1,000,000`;
- tombstones: `200,000`;
- one UTF-8 string: `2,048` bytes;
- nested record-data depth: `16` levels;
- one record-data object: `4,096` members;
- one nested record-data array: `200,000` entries.

A successor schema is required to increase an incompatible limit.
## 10. Fail-closed rules

Producer v1 rejects at least:

- missing or unknown top-level fields;
- unsupported contract/schema/authority identifiers;
- malformed source revision, timestamp or namespaced identity;
- unknown v1 capability IDs;
- duplicate required capabilities or manifest entries;
- mismatched capability/completeness manifest coverage;
- unsupported required capabilities;
- records assigned to unsupported/undeclared capabilities;
- duplicate entity/relation/tombstone identity;
- dangling relation endpoints;
- contradictory entity/tombstone identity;
- tombstones for incomplete capability coverage;
- floats, oversized strings/integers/collections/depth;
- malformed UTF-8/JSON and duplicate JSON object keys;
- digest or snapshot-ID mismatch.

No validator may repair or infer missing authoritative facts.

## 11. Transport and integrity

The first supported transport is an offline/local build artifact:

```text
game-platform-catalog.json
game-platform-catalog.json.sha256
```

The sidecar is lowercase SHA-256 over the exact JSON artifact bytes including final LF. It protects transport bytes independently of the in-document semantic payload digest.

This profile is suitable for repository/CI compatibility work and inactive Platform import. It is **not** an authenticated production publication channel.
## 12. Authenticated publication profile

**Provenance status:** pending. This profile is proposed by PR #3832 and is not yet canonical.

Testing and pre-production publication reuses the `GAME-CHAR-CMD-0` internal mutual-TLS profile defined by `OTERYN_GAME_CHARACTER_AUTHORITY_COMMANDS_V1.md` §3, **Transport and identity**: HTTP/1.1 over TLS 1.3, a purpose-specific client certificate, configured issuer trust, and routing behind `internal-mtls`. This profile introduces no bearer, signature, API-key or other authentication scheme. The catalogue publisher identity is purpose-specific and MUST be refused on character-command and all other internal routes; character-command identities MUST likewise be refused on catalogue-publication routes.

This acceptance fixes authentication reuse only. The publication operation, compiled internal path, request and response wire, bounds, retry behavior, atomicity, retention and rollback evidence remain open and therefore no network publication endpoint is enabled by this revision. Production credentials and publication still require the separate authority in §13.

## 13. Production gate

Schema support does not authorize production activation.

Production publication remains blocked until a separately reviewed Game transport/publication profile defines producer authentication, artifact origin trust, retention, publication atomicity and rollback evidence, and Platform separately authorizes the exact inactive candidate.

An authenticated transport profile may wrap these exact snapshot bytes. It must not rewrite their semantic identity or silently substitute another authority.

## 14. Current implementation and fixture status

Reference implementation:

`tools/game-platform-catalog/producer.py`

The committed `fixtures/unsupported-native-input.json` intentionally declares every v1 capability `unsupported/unknown` against Game main `a2a5da955dd8f580c9e768c8ac6a741db388cb22`.

That fixture proves the negative semantics: current absence of a broad native catalogue is represented as unsupported/unknown, never as authoritative empty.

Unit tests may use synthetic supported records solely to exercise validation and determinism. Synthetic fixtures grant no native availability/completeness claim.

`fixtures/supported-native-input.json` contains a sample of admitted public records. It declares partial coverage for the sampled capabilities and exercises the Game payload revision below. Platform can use it to test wiki lists, search and version switching (F21). The opt-in `build.py --preproduction` path exports the WorldProject from the selected checkout’s committed HEAD.

## 15. Consumer obligations

A Platform consumer for schema `1.0.0` must verify contract/schema/authority identity, exact payload digest, capability/completeness manifests, stable keys, endpoint integrity and its own resource limits before persisting an inactive candidate.

Unknown required capabilities fail closed. Unsupported, partial or unknown capabilities must remain visibly non-authoritative and cannot create public not-found/removed truth.

Automatic import does not mean automatic activation. Exact candidate activation/rollback remains Platform-owned and separately gated.
## 16. Capability payload evolution gate

Schema v1 freezes the envelope and bounded record carriers, not every future capability payload field.

The `data` object is a bounded transport carrier. A capability may be promoted from `unsupported/unknown` to a production-relevant `supported` state only when Game owns an explicit capability payload contract and Platform has matching fail-closed validation for that payload revision.

Until that evidence exists, the capability remains `unsupported/unknown`; the generic `data` carrier is not permission to publish ad-hoc authoritative fields.

A capability-specific additive contract must preserve stable native identity, provenance, completeness semantics and the v1 no-fallback rule. A breaking payload change requires a new schema/capability revision and explicit consumer compatibility evidence.

### Public WorldProject payloads, revision 1

The opt-in preproduction export of `oteryn:profile.public-content-view-v1` carries the following Game-owned payloads for offline compatibility testing and inactive import. The v1.0.0 envelope is unchanged. Each record has an integer `data.payload_revision` equal to `1` and its `type` equals its `capability_id`. Only the fields listed here are accepted. A consumer must validate this exact revision before accepting the payload as production-relevant. The offline artifacts (`build.py --preproduction`) use the `preproduction-unallocated` authority epoch. `build.py --testing` emits the same records with the `testing-1` authority epoch; the envelope, payload revision and schema version are the same, and the snapshot id differs because the epoch is part of the hashed content.

| Capability | Record and admitted source | Other `data` fields |
| --- | --- | --- |
| `item` | Entity from a client-safe Item Reference definition | Required `definition_revision`, boolean `materializable`, and `stack_class` (`Unknown`, `NonStackable` or `StackCapable`). Optional `name` is the known item presentation name. |
| `creature` | Entity from a client-safe Creature Reference definition | Required `definition_revision`. Optional typed Creature profile fields `name` (the admitted display name), `health` (maximum health), `experience`, `speed`, `armor`, `resistances`, and `immunities`. The four numeric stats are nonnegative integers. `resistances` is an array of `{damage_type, percent}` objects, where `damage_type` is a string and `percent` is `{numerator, denominator}` with a signed integer numerator and positive integer denominator. `immunities` is an array of damage-type strings. |
| `npc` | Entity from a public NPC declaration | Required `definition_revision`. |
| `creature_loot` | Relation from a Creature to an Item, from the Creature's linked Reference loot table | Required `algorithm` with value `IndependentBernoulliPpm`, nonnegative integer `min_count` and `max_count` with `min_count <= max_count`, and integer `probability_ppm` in `0..=1000000`. This revision covers flat tables with independent rows. Tables with nested, unique, subtype, conditional, or other selection semantics are omitted as a unit. |
| `npc_shop` | Relation from a public NPC to an Item, from an offer in a linked Service declaration | Required `direction` (`BuyFromPlayer` or `SellToPlayer`), nonnegative integer `unit_price`, nullable nonnegative integers `count` and `sub_type`, and nullable `currency` (an explicit native key resolving to an exported Item). Null `count` carries the source default of one. Null `currency` carries absence of an explicit currency. |
| `spell` | Entity from the committed player spell catalogue (`content/abilities/definitions/player-spells.json` with `player-spell-selection.json`), admitted by the server's executable catalogue compiler | Required `definition_revision`, `name`, `carrier` (`instant` or `rune`), `vocations` (nonempty array of vocation names, sorted and unique), `level`, boolean `premium`, boolean `wheel_unlock`, `soul`, `cooldown_ms`, and `groups` (nonempty array of `{group, cooldown_ms}` in source order, primary first, unique `group`). `words` is required for `instant` and absent for `rune`. `magic_level` is required for `rune` and absent for `instant`. Optional `mana`. Numbers are integers in `0..=4294967295`; strings are trimmed, without control characters, within the v1 string bound. |

Entity keys and the `definition_revision` strings come from the admitted definitions. A spell key is `oteryn:spell.<slug>`, or `oteryn:spell.rune.<slug>` for a rune. Spell records are the castable book: a source identity whose words select another spell is not castable, is left out and does not make coverage partial. `mana` is the fixed cost, or the registered base cost of a party spell whose final cost grows with the party. It is absent when the cost comes from the summoned or convinced creature. `wheel_unlock` marks a spell which the Wheel of Destiny unlocks. A spell record leaves out formulas, base power, effects, targeting and execution rules, the numeric reference spell id, presentation cues, rune item and charges, source library text (third-party prose) and source identities. `learning_required` is left out because every source record has `false`, and the source has no learn price. Optional fields are emitted when the typed public source provides a value representable in v1. An omitted field carries no availability claim. Entity identities and relation rows outside v1 bounds are omitted, and relations to omitted entities are excluded. A supported capability with these omissions reports partial coverage. Reference authoring metadata, raw source annotations and hidden or secret identities are excluded. Relation keys identify source rows by their zero-based ordinal in the admitted table or service offer list. A loot key has the form `<creature_key>.loot.<ordinal>`. A shop key has the form `<npc_key>.shop.<service_key>.row.<ordinal>` with the colon in the service key encoded as a dot. Row identities are scoped to the snapshot for version comparisons. Relations require exported endpoints. Shop offers with pending parity, hidden NPCs or unexported items or currencies are omitted. Repeated links to the same Service emit one copy of each offer. The projection omits rows with ambiguous wire identities and requires loot references to match the native definition revision.

For the opt-in preproduction export, Game derives each manifest entry from the same admitted project and public output. A capability has support once at least one contracted record is emitted. It is complete when every source record of that kind in the admitted project is emitted, including all linked rows for a relation capability, with no omissions due to wire bounds. An omitted source record makes an otherwise supported capability partial. If expanding a relation capability would exceed the artifact's row or byte limit, Game omits that capability as a unit so a truncated prefix cannot hide an ambiguous relation key. Zero emitted records give `unsupported/unknown`. The scope is the admitted WorldProject and, for `spell`, the player spell catalogue, so separate quest loaders and uncontracted declaration families confer no support. Both producer and verifier reject records assigned to unsupported capabilities. The profile has no tombstone history source.

### Optional `town` capability, payload revision 1 (off)

`build.py --preproduction --towns` or `build.py --testing --towns` adds a ninth manifest entry and
one entity for every town of the World map (35). The default build refuses the switch, and without
it every mode emits the same bytes as before. The switch stays off until Platform has deployed its
fail-closed reader of this payload; the envelope and `schema_version` do not change.

| Field | Value |
| --- | --- |
| `type`, `capability_id` | `town` |
| `content_key` | `oteryn:town.<slug>`, at most 512 bytes |
| `data.payload_revision` | `1` |
| `data.definition_revision` | The revision of the committed town table |
| `data.town_id` | Integer in `0..=65535`, unique: the town id of the World map |
| `data.name` | The town name of the World map, unique: 1 to 256 bytes, trimmed, without control characters |
| `data.area_key` | Optional, unique: `oteryn:content.area.<level>.<slug>` with level `city`, `region` or `subregion` and a slug of `[a-z0-9_]+`. For a House town it is the key which the House record uses |

Only these fields are accepted. Ids and names come from the World map town list
(`tools/content-schema/area-authoring/samples/crystal-world-towns-00ce02a5.json`). Slugs and Area
links come from the committed table `tools/game-platform-catalog/world-towns.json`, with the evidence
of each link; none is derived from a name when the export is built. 22 towns link to a city, three to
a region and six to a subregion. Dawnport Tutorial, Island of Destiny, Gnomprona and Home have no
Area and no `area_key`.

The manifest entry is always `supported` and `complete`. Game refuses the export when the table and
the map name different towns, when a linked Area does not exist or has another client source id, when
the Area records another engine town, or when an id, name, key or Area repeats. A `town` entry
without records, or in another content profile, is refused.

## 17. Cross-repository operational semantics

### Authentication, audience, expiry, replay and revocation

For this offline/local v1 artifact transport these session/credential concepts are `NOT_APPLICABLE`: there is no network endpoint, bearer credential, user session or replayable authorization token.

This is not permission to omit authentication from production distribution. Any production publication/transport successor must authenticate producer origin and define audience, freshness/replay handling and revocation/retirement behavior before it may be enabled.

### World/channel and revision fences

The artifact is content evidence, not Game Session admission authority. It does not bind or authorize a player `WorldId`/`ChannelId` session. Its authoritative fence is the exact `content_authority_id + authority_epoch + source_revision + ruleset_id + content_profile_id + snapshot_id` tuple.
A Platform profile may activate a snapshot only when its own profile/ruleset selection explicitly matches that fence. Platform must not infer world/channel eligibility from catalogue presence.

### Observability and redaction

The reference CLI prints only the payload digest on success and a bounded validation error on failure. It does not log raw entity/relation payloads, source files, credentials or environment values.

Future telemetry may record contract/schema, snapshot/digest, authority epoch, source revision, capability states, validation category and bounded counts. It must not make raw rejected payloads ordinary log material.

### Stable failure categories

Consumer/producer diagnostics map to these semantic categories:

- `INVALID_INPUT` — malformed schema, identity, record or contradictory evidence;
- `CAPACITY_EXCEEDED` — a registered hard bound is exceeded;
- `UNSUPPORTED_CAPABILITY` — required schema/capability semantics are not supported;
- `INTEGRITY_MISMATCH` — snapshot/payload/transport digest verification fails;
- `PROVENANCE_CONFLICT` — authority/revision/profile facts conflict with the intended candidate.

Implementations may use more specific local codes but must preserve these failure classes and never downgrade them to warnings when they gate authoritative interpretation.

### Rollout, mixed versions and rollback

The cross-repository lock records the Platform inactive consumer as
`NOT_IMPLEMENTED_INACTIVE_CONSUMER_PENDING` and production as disabled.
The protected-main build retains eight `unsupported/unknown` capabilities and
empty record lists while matching consumer validation is pending. The opt-in
preproduction build and committed sample provide fixture inputs for that
validation and F21. Capability promotion and activation remain subject to the
following order.

Required order:

1. merge and validate Game contract/producer v1;
2. lock the exact merged Game revision/digest in the cross-repository registry;
3. implement Platform inactive import/validation for schema v1;
4. prove producer/consumer fixture compatibility and rejection cases;
5. add native capability adapters only after authoritative content evidence exists;
6. activate an exact candidate only through the separate Platform production gate.

An older consumer must reject an unknown schema or unknown required capability; no silent downgrade or field dropping is allowed. A newer producer must preserve v1 bytes while claiming v1, or emit a successor schema.

Rollback never edits a snapshot. Platform selects a previously retained validated compatible immutable snapshot. Production transport rollback/retirement remains deferred to the later authenticated publication profile.

Named negative scenarios include malformed/oversized artifact, duplicate native identity, dangling relation, unsupported required capability, incomplete-capability tombstone, contradictory tombstone, digest tamper, provenance fence mismatch and unknown successor schema.
