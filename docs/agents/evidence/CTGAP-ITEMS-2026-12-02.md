# CTGAP Item materialization evidence

Base `2b59f53a31bf25a7de863a20ce16bcc29947fcc9`. All catalogue counts
use distinct numeric keys from the Item index and its 69 range shards.

## Admission rule

The portable authoring schema describes capabilities and evidence. The Reference
Item record separately declares `materializable` and `stack_class`. A known
`NonStackable` or `StackCapable` header lowers to the `Physical` class.
Setting `materializable: true` grants `CharacterInventory`. The validator
requires that destination for materialization and rejects admission with an
`Unknown` stack class. Typed stack facts must agree with the class when known.
A typed `stackable: true` requires a known, positive stack maximum. Other
semantic groups may remain unknown. Terrain and WorldObject pointers retain
their separate owner. [Formal schema and routed Item pointer](../../architecture/OTERYN_ITEM_AUTHORING_FORMAL_SCHEMA_V1.md#5m-routed-item-pointer-routed_to-wo-1-2026-09-28) · [Project lowering, lines 699–748](../../../crates/gameplay/content/src/content/project.rs#L699-L748) · [Header validation, lines 1755–1792](../../../crates/gameplay/content/src/content/reference_playable.rs#L1755-L1792) · [Typed stack validation, lines 1855–1873](../../../crates/gameplay/content/src/content/reference_playable.rs#L1855-L1873)

The baseline shards contain 823 `NonStackable` and 336 `StackCapable`
definitions. In the first shard, i10009 has an explicit nonstackable flag
with an unknown maximum. The stackable i10196 has a maximum of 100.
Both leave unrelated capability groups unknown. [First Item shard](../../../content/items/definitions/items-00000-00499.json#L1)

A native inventory operation independently looks up the exact family, key and
revision in the active-generation Item profiles. The profile must declare
materializability, inventory destination and the stack class. A Ground-only
admission has a separate use. Existing portable content owners use the pinned
client's `take`, `unmove` and `cumulative` flags, along with the qualified
weight and specialized instance policy. The consumable lowerer explicitly emits
an admission after resolving stack shape. The market lowerer can describe an Item
while leaving the admission header unresolved. [Inventory lookup, lines 25–39 and 59–105](../../../crates/gameplay/items/src/item_ref_admission.rs#L25-L105) · [Quest item source qualification, lines 174–225](../../../tools/content-migration/quest_reward_item_semantics.py#L174-L225) · [Consumable admission, lines 412–456](../../../tools/content-schema/item-authoring/lower_item_consumption_packet.py#L412-L456) · [Market mint header, lines 100–110](../../../tools/content-schema/item-authoring/lower_client_market_mint_packet.py#L100-L110)

## What the Global import supplied

PR #3455 changed 688 canonical Item rows, including 148 Reference Item
definitions. A comparison against its parent found zero changes to either
`materializable` or `stack_class`. The replay corrects weights on known
physical groups, applies Basic panel facts, and projects authoring and trades.
Identity allocation, stack resolution and inventory admission belong to separate
producers. The Global input contains 6,470 IDs, including 242 aliases.
Of those, 6,275 have canonical definitions and 1,004 of those definitions
already have `materializable: true`. All 5,271 existing held capture IDs have
a measured Global weight and a portable appearance. Their other gates are
independent of the weight. [PR #3455](https://github.com/Oteryn/Oteryn-Game/pull/3455) · [Capture manifest](../../reference/content-prep/item-cyclopedia-capture-1/manifest.json) · [Alias and weight replay, lines 19–86](../../../tools/content-migration/import_cyclopedia_global.py#L19-L86) · [Item detail replay, lines 825–832](../../../tools/content-migration/import_cyclopedia_global.py#L825-L832)

These checks overlap. The last two columns track the 32,980 held canonical
definitions and the 5,271 held definitions present in Global.

| Missing requirement or source fact | All held definitions | Held and captured |
| --- | ---: | ---: |
| Explicit Reference admission and derived inventory destination | 32,980 | 5,271 |
| Known header stack class and derived physical class | 32,969 | 5,271 |
| Known weight in the definition | 27,401 | 18 |
| Affirmative movable fact in the definition | 28,235 | 680 |
| Affirmative pickupable fact in the definition | 27,227 | 27 |
| Known typed stackable flag | 29,649 | 2,639 |
| Positive typed maximum among rows with `stackable: true` | 0 of 63 | 0 of 60 |
| Exact native profile with inventory admission | 28,842 | 1,387 |

The remaining 11 held definitions with a known stack header are
`NonStackable` with an explicit false admission. The header validator accepts
that shape as a physical definition without inventory capability.

## Archive overlap and classification

The retained 93,392-page archive reproduces 13,901 distinct Object IDs and
1,071 materializable matches. The 12,830-ID gap contains **5,301 Global capture
IDs** and 7,529 without a capture row. In the gap, 11,909 have an Item
definition and 921 need a canonical identity. The mechanics audit recorded
12,977 joined definitions across the full archive. This replay joins 12,980
against the indexed shards. The audit publishes aggregate counts without a
membership list. Both joins have 1,071 materializable matches. [Mechanics gap audit at `9c9fc7fa3`](https://github.com/Oteryn/Oteryn-Game/blob/9c9fc7fa357da9224462f07f90b88555abc52fdc/docs/architecture/reviews/MECHANICS-GAP-AUDIT-2026-12-02.md#content-gap-counts) · [Item index](../../../content/items/index.json)

The categories below are disjoint. Terrain and WorldObject pointers take
precedence. An availability label requires every observed status for that ID to
carry an explicit unavailable, unobtainable, deprecated or test-server-only
label. Decoration uses the archive's Decorations, Floor Decorations, Wall
Hangings, Statues and Furniture categories plus a nonportable appearance.

| Observed role in the archive gap | IDs |
| --- | ---: |
| Routed Terrain | 1,098 |
| Routed WorldObject | 2,121 |
| Nonportable decoration outside existing routes | 2,037 |
| Other nonportable appearance outside existing routes | 1,860 |
| Unavailable | 126 |
| Test-server only | 31 |
| Deprecated | 7 |
| Unobtainable | 2 |
| Appearance missing, availability unresolved | 16 |
| Portable appearance with no canonical Item identity | 124 |
| Portable canonical Item without a Global capture row | 207 |
| Portable canonical Item with a Global capture row | 5,201 |
| **Total** | **12,830** |

The first eight rows account for 7,282 non-inventory or availability-flagged
IDs. Seven status-marked IDs also appear in the later Global capture. Current
player obtainability still requires evidence where those sources differ.
The 393 portable appearances among the uncaptured gap IDs
include keys with no definition and rows with an availability label.

The archive join reads main-namespace Infobox Object pages from the retained
2026-11-08 SQLite export, skips deprecated template markers, and extracts
standalone numbers from `itemid` parameters. Appearance flags are decoded from
the committed 15.30 bank with SHA-256
`2dfa943b548472a1ddc7bc5afe97945bc75e14f1f41d74f728f8e622f5dae7e2`.
The Crystal diagnostic used the repository-pinned `201189f8` XML. Its SHA-256
is `8a4a526c6e45b5a282679334eb1e1e25a5b72af13aa92c8a0d409755ebdbc509`.
The XML expands to 38,577 distinct IDs, 33,970 canonical keys and 1,149
materializable matches. Global obtainability and portable custody require
independent evidence. [Pinned appearance decoder](../../../tools/content-schema/item-authoring/engine_items.py#L531) · [Crystal revision and XML digest](../../../tools/content-migration/quest_batch3_item_profiles.py#L26-L29)

## Source-qualified lowering

The Item tree writer and round-trip validator both replay the lowerer after
the existing Crystal and Global admission owners. It reconciles the Reference
header and fills unknown physical and stack leaves when the exact native Item
already has inventory admission. It uses the committed profile pins and
appearance bank, corrected Global weights, world ownership, and the existing
receipts that seal navigation, cookbook, Forge, modifier, mail, writable
quest rewards, writing supplement inputs and authored callback custody.
The CLI reports the hold list against the regenerated shards.

```text
python tools/content-schema/item-authoring/lower_global_item_admissions.py --list-ids
```

| Cohort | Before | After Item tree regeneration | Delta |
| --- | ---: | ---: | ---: |
| Canonical materializable definitions | 1,159 | 4,880 | +3,721 |
| Canonical held definitions | 32,980 | 29,259 | −3,721 |
| Held definition in the Global capture | 5,271 | 1,581 | −3,690 |
| Archive IDs without materializable definitions | 12,830 | 9,138 | −3,692 |
| Gap IDs present in Global | 5,301 | 1,635 | −3,666 |

The real `--items-only` regression for i282 failed before wiring. It then
passed with a `StackCapable` header and the proven maximum of 100. The writer
retains all 34,139 keys in 69 shards. The 146 additional sealed owner holds
relative to the scratch replay preserve 29 cookbook rows, one Forge header,
nine numeric modifier headers, four mail rows, five writable quest rewards
and 29 provisional Ground-only carriers for the SRX1 writing supplement.
The other 69 stay under the authored callback's XML custody path, which
preserves native container, blocking, text and use facts.
[Tree writer](../../../tools/content-migration/world_project_v2_to_tree.py#L481-L497) · [Round-trip validator](../../../tools/content-migration/validate_world_project_v2_to_tree.py#L1739-L1758) · [Writer regression](../../../tools/content-migration/test_item_bootstrap.py) · [Authored callback custody](../../../tools/content-migration/quest_callback_profiles.py#L1025-L1057)

| Remaining canonical hold after Item tree regeneration | Count | Needed evidence or owner |
| --- | ---: | --- |
| Terrain or WorldObject owner | 21,460 | Keep existing routing. A portable variant needs its own identity and custody evidence. |
| Nonportable appearance outside existing routes | 5,744 | Preserve map or nonportable ownership. A custody change needs a qualifying appearance. |
| Portable appearance without a native profile | 1,829 | Register an exact native profile and resolve specialized instance requirements where present. |
| Sealed navigation-only header | 42 | Requalify the navigation proof with the owning taxonomy producer. |
| Sealed owner row or header | 146 | Requalify the affected row or header with its existing owner. |
| Existing native profile lacks inventory admission | 1 | Resolve its owner and legal destinations. |
| Native weight disagrees with corrected Global measurement | 15 | Resolve and replay the native weight source first. |
| Retained Reference physical facts conflict | 21 | Reconcile the retained facts with source-backed native custody. |
| Retained Reference stack facts conflict | 1 | Resolve the stack conflict with the owning source. |

The 1,829 missing native profiles include 1,383 with Global weights, 175
additional IDs with explicit Crystal XML weight, and 271 without weight in
either source. There are 1,775 with an exact Crystal identity binding. The
54 without that binding need a separate accepted identity route. Flags and
XML identify 27 containers, 12 charged Items, 390 timed or transforming forms,
2 fluid Items and 441 equipment profiles in this group. Those counts overlap
and identify where the corresponding instance or behavior owner must qualify
the remaining facts. Even the bound additions need a server resource decision.
All 3,721 newly materializable Items already have native profiles. The
1,829 remaining portable candidates without a profile are for the resource
owner. Content train 9 set `MAX_ITEM_RECORDS` to 10,786 for the 10,770 base
profiles, six SRX1 identities and ten starter loadout profiles. The loader
rejects a section above that number and the composition checks enforce
it after adding supplements. The current composition has 10,786 distinct
identities. The separate 20 MiB Item byte bound also
applies. The native-entry qualification contract requires measured bounds
and accepted failure behavior for resource changes.
[Train 9](https://github.com/Oteryn/Oteryn-Game/commit/bfa27532c0) · [Native profile cap](../../../crates/gameplay/content/src/content/native_gameplay.rs#L92-L103) · [Profile count check](../../../crates/gameplay/content/src/content/native_gameplay.rs#L1387-L1395) · [Resource qualification contract](../../architecture/OTERYN_WORLD_PROJECT_SOURCE_PROFILE_V2_NATIVE_ENTRY_QUALIFICATION_AMENDMENT_01.md#6-resource-and-executable-release-gates)

Native regeneration changes one Item policy leaf. The pinned appearance
qualifies `movable: true` for i3549, which already had inventory admission.
The loot registry gains inventory admission for i33793 and i33891. Its 485
omitted nonstackable flags use the existing default and the exact native Item
policy at load time. The creature bindings, tables, and other loot Item facts
retain their values. [Loot stack default](../../../crates/gameplay/content/src/content/creature_reward.rs#L311-L325) · [Active Item stack policy](../../../crates/gameplay/content/src/content/native_gameplay.rs#L563-L604)

The loot registry digest changed the pinned Prey model input. The source
simulation completed all 15 cases and reproduced all 777 creature rates.
Regeneration refreshed the model receipt, slot-value registry and the
input digest in the two dated reports. [Prey model input](../../../tools/content-migration/prey_difficulty.py#L311-L326) · [Simulation runner](../../../tools/content-migration/prey_difficulty.py#L458-L468)

## Local checks

- The production Item writer regenerated 34,139 Items across 69 shards.
  The i282 regression went red before wiring and green afterward. All
  five Item bootstrap tests passed through the regeneration runner alongside
  its 38 other checks. A second production replay matched the generated
  files byte for byte. The managed-tree count test passed with 270 files
  and 69 Item shards.
- The focused Rust tests for the Item-profile bound, pinned Item key set,
  imbuement slot and family agreement, and active loot stack policy passed.
  The materialized content check passed all 97 registered projections.
  All 48 Item authoring and schema entry points, 39 imbuement tests, 10 M04
  profile tests and 10 Prey tests passed.
- Cargo formatting and both world-bundle pin commands passed. The
  world pin remains
  `3d4ea0e32cc99737b770e8fd69b2417a0e0ff0348694d939b3f44a6b7b043428`.
- Nine of ten Global import tests passed. The remaining failure reproduced
  all 15 stale weights from the baseline. The affected IDs are 4864, 4865,
  4866, 4868, 4869, 4870, 46628, 48424, 49891, 49892, 49893, 49909, 50054,
  50055 and 53005. All 15 native weights match the pinned Crystal XML.
  Native owners explicitly admit these donor weights for the Explorer
  Society samples and the Pegasus Feather. The existing late Global stats
  replay handles the display panel fields without replaying weights across
  the composed provider. In-memory replay corrected all 15 weights and kept
  the composed profile count at 10,786. Nine Items then passed the writer's
  rule. The six Explorer Society samples stayed with their callback owner.
  A durable source fix needs that replay in the native registrar
  after the source owners qualify their inputs. [Weight test](../../../tools/content-migration/test_import_cyclopedia_global.py#L81-L91) · [Explorer source weights](../../../tools/content-migration/quest_callback_profiles.py#L54-L65) · [Pegasus source weight](../../../tools/content-migration/pegasus_feather_item_profile.py#L25-L31) · [Late Global stats replay](../../../tools/content-migration/register_spell_families.py#L2109-L2121) · [Global weight helper](../../../tools/content-migration/import_cyclopedia_global.py#L134-L138)
