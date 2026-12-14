# House authoring schema candidate v1

Owner contract (candidate): [`OTERYN_HOUSE_CATALOGUE_OWNER_CONTRACT_V1.md`](../../../docs/architecture/OTERYN_HOUSE_CATALOGUE_OWNER_CONTRACT_V1.md),
under the accepted housing architecture
[`EXP-HOUSES-01_OWNER_ACCEPTANCE_BASELINE.md`](../../../docs/architecture/EXP-HOUSES-01_OWNER_ACCEPTANCE_BASELINE.md).

Static House definitions for `content/houses/` (owner `House/Area` in
[`OTERYN_FULL_GAME_CONTENT_AND_RULESET_TREE_V1.md`](../../../docs/architecture/OTERYN_FULL_GAME_CONTENT_AND_RULESET_TREE_V1.md)).
CANDIDATE schema: not a WorldProject/v2 contract and not runtime activation.
`content/houses/` is `POPULATED` by `build_catalogue.py` (see Catalogue).

Runtime House state (owner, rent payment, ACL/access lists, auction, custody) is
World/persistence state by the tree contract and is **not** modeled here. Rent
period, payment and eviction rules belong to `rulesets/economy/`. The House record
holds its tile area (`tiles`) and door positions (`doors`); the door and bed items
themselves are world placements in `content/world/placements/`.

## Record

| Field | Source | Note |
|---|---|---|
| `identity` | derived | `oteryn:content.house.<slug of name>`, `definition-r1`; shared shape with `../monster-authoring/monster.schema.json` |
| `name` | client staticdata f2 | whitespace-normalized; verbatim in `provenance.source_name` |
| `kind` | client f8 / f10 | `private_house` \| `guildhall` \| `shop`; exclusive in all 995 houses |
| `town` | client f9 | `Area` ref `oteryn:content.area.city.<slug>`; every town is a city Area in `content/world/areas/cities/` (`../area-authoring/`) |
| `entrance` | CrystalServer `entryx/y/z` | engine entry tile, final (owner 1a, 2026-09-30): in front of an outer door for 953 houses, the other 42 go to the base-map walkability check; the client does not ship it |
| `map_marker` | client f6 | staged as `entrance` by HOUSES-1, but it sits at or next to the footprint centre (328 exact, rest ±1 tile), so it is not the door |
| `size_sqm`, `beds`, `rent_gold` | client f7, f5, f4 | official values win over the engine |
| `entry_restriction` | client f3 | structured form of the only observed text, "Only Sorcerers can enter." (3 houses) |
| `footprint` | client staticmapdata | bounding box: `origin` (minimum x/y/z) + `width`/`height`/`floors` |
| `tiles` | client staticmapdata | House layout area: every position with a non-empty layout cell, `[x, y, z]`, sorted; includes walls, so neighbouring houses share wall tiles |
| `doors` | client staticmapdata + CrystalServer items.xml | door positions `[x, y, z]`, sorted: layout cells holding a `type="door"` item; a door is identified by House + position |
| `provenance` | both | client id + record digests, verbatim name/restriction text, engine House id (the id on House tiles in the engine map) |

## Cross-source check (CrystalServer `summer-update` @ `00ce02a5`, `data-global/world/world-house.xml`)

Joined 1:1 on engine `clientid` == client house id: 995/995, none unmatched.
`rent`, `beds`, `guildhall` agree for every house. `samples/conversion-report.json`
records the divergences: `size` differs for 812 houses (the engine counts tiles
differently; the official value is kept), one name (`Harbour Street 4` official vs
`Harbour Place 4`), and 2 engine entries outside the client footprint. Engine
`townid`s map 1:1 to client town names.

Four pairs carry each other's `clientid` in `world-house.xml`: Quay 1/2, Lower Barracks
4/7 and 5/6, Theater Avenue 8a/8b. The engine map tiles and the entry of the other house
id stand on the client layout, so `ENGINE_HOUSE_BY_MAP` in `convert_houses.py` takes the
engine House id and `entrance` from the map; the field comparison above stays with the
`clientid` row. `test_engine_join.py` checks every record against the House ids of the
committed base map (`content/world/placements`): the majority id of its tiles and doors is
its engine House id.

## House tiles and the staticmapdata cell order

Cell order is floors with ascending z, then x, then y; a cell's `skip` counts the empty
positions **after** it. `otbm_tile_check.py` derived this by scoring all 24 candidate
orders against the House tiles of the pinned CrystalServer `world.otbm` (gzip,
sha256 `dcb73554...d8d7`): the selected order matches 104,748 ground items, the next best
96,981. Client tiles cover 108,034 of the 109,744 engine House tiles (98.4%) and 442
houses have identical tile sets; the houses below 90% coverage are listed in
`samples/otbm-tile-check.json` (engine map drift). Door positions on these tiles are
`doors` (see Doors); the door and bed items are world placements.

## TibiaWiki BR

`wiki_br_houses.py` captures `Todas_as_casas` and every page it links to in the
`house-tibiawiki-br-capture.yml` workflow (the site challenges agent containers). It
discovers the infobox parameters instead of assuming them, joins by the parameter whose
values are client house ids, and reports agreement per field plus disagreement examples.
A local run against four Fandom pages joined on `houseid` and agreed on rent, size and
beds (4/4), which supports the official `size_sqm` over the engine value. The snapshot
stays a CI artifact; no facts file is committed (owner decision 3b, 2026-09-30):
this section is the summary.

First runner capture (head `a6900ccb`, artifact
`house-tibiawiki-br-snapshot-a6900ccbed77168436e8c2d6b86350c8e8f20c5f`): 963 pages with an
infobox; no House id parameter, so 916 joined by name. Agreement with the official values:
rent 898/916, `size_sqm` 885/916 (vs 183/995 for the engine), beds 889/916, town
(`payrent`) 915/915. Most disagreements and the 47 unjoined pages (Lower/Upper Barracks,
Outlaw Camp, Tunnel Gardens 10-12, ...) are Kazordoon and Thais/Carlin flats that the 15.30
client lays out differently; the official client values are kept.

Owner in-game check (2026-09-29) agrees with the 15.30 client, not the wiki: The Lair 166 sqm,
3 beds; East Lane 2 108 sqm, 2 beds; Lower Barracks 1 25 sqm, 2 beds; Sorcerer's Avenue
Labs 2a 29 sqm, 2 beds; Lower Barracks 11 does
not exist.

## Files

| File | Purpose |
|---|---|
| `house.schema.json` | JSON Schema 2020-12, closed shapes |
| `validate_houses.py` | schema plus semantic checks: key family, unique key/source id/engine id/name, marker inside footprint, name normalization, restriction text ↔ structured form, shop naming |
| `verify_formal_schema.py` | positive/negative cases; regenerates `synthetic-valid-house.json` |
| `otbm_tile_check.py` | local-only: pinned `world.otbm` House tiles, doors and bed items → `samples/otbm-tile-check.json` (cell order, door and bed evidence) |
| `validate_beds.py` / `test_validate_beds.py` / `bed-exception-houses.json` | BED-CONTENT-1, BED-0 §3: every placed bed part of a bundle (a neutral census `{"beds": [{item_id,x,y,z}]}`) has a partner of the other part in `partner_direction`, naming it back, inside the same House; valid pairs equal the catalogue `beds`, except the 84 listed known-discrepancy Houses (a listed House that agrees is `STALE_EXCEPTION`). A placed Canary bed Item without group 19 is `PART_WITHOUT_GROUP_19`, and a census bed id in neither the facts nor the held set is `UNKNOWN_BED_ITEM`; two bed Heads on one tile are `MULTIPLE_HEADS_ON_TILE` (BedKey is keyed by the head tile). Facts come from `docs/agents/evidence/OTV2-20261005-bed-facts-v1.json`. Run `python test_validate_beds.py`. |
| `wiki_br_houses.py` | TibiaWiki BR `fetch` / `facts` / `compare` / `self-test` |
| `convert_houses.py` | `extract-crystal`: pinned `world-house.xml` → `samples/crystal-world-house-00ce02a5.json`; `extract-door-items` / `extract-bed-items`: pinned `items.xml` → `samples/crystal-door-item-ids-00ce02a5.json` / `crystal-bed-item-ids-00ce02a5.json`; `convert`: joins it with `imports/cipsoft-staticdata/houses/` (digest-checked), validates all 995 houses, writes `samples/conversion-report.json` |
| `build_catalogue.py` | builds `content/houses/houses-*.json` (995 records, shards of 500) from `convert`, keeps the key and revision of every committed record by `provenance.source_id`, validates the whole catalogue; `--check` regenerates it byte for byte |

```text
pip install -r requirements.txt -r requirements-dev.txt
python verify_formal_schema.py && git diff --exit-code -- .
python validate_houses.py synthetic-valid-house.json
python convert_houses.py convert --check            # all 995 houses validate; report unchanged
python convert_houses.py convert --out /tmp/houses.json
# needs a crystalserver@00ce02a5 checkout (local only):
python convert_houses.py extract-crystal --xml <crystal>/data-global/world/world-house.xml --check
python convert_houses.py extract-door-items --items-xml <crystal>/data/items/items.xml --check
python otbm_tile_check.py --otbm <crystal>/data-global/world/world.otbm --check
python wiki_br_houses.py self-test
```

Layout tiles include the House walls: 2,534 positions appear in two neighbouring House
layouts (`tiles_in_two_house_layouts` in the report). Checked against the official
`appearances.dat` `unpass` flag, all of them are impassable walls except one door between
East Lane 1a and 1b, which is assigned to one House (see Doors).

## Doors

The client does not mark doors, so the door item ids come from the pinned CrystalServer
`data/items/items.xml` (`type="door"`, 745 ids, sha256 `13a8773e...cece`,
`samples/crystal-door-item-ids-00ce02a5.json`); the positions come from the official
layout. 15.30 has 5,372 House doors; every House has at least one. A door is identified by
its House and position, with no extra number: every door has its own access list
(`aleta grav`), a moved or removed door drops its list instead of pointing it at another
door, and the engine's door numbers are not usable (677 CrystalServer door numbers cover
several doors far apart, 682 doors have none). A door belongs to exactly one House: the
only door in two layouts (East Lane 1a/1b) is assigned in `SHARED_DOOR_OWNERS` from the
engine map, and any new one stops the conversion.

Against the engine map (`otbm_tile_check.py`): 5,037 of 5,156 engine House doors are on
client doors and 834 houses have identical door sets. The engine `entrance` is next to a
door for 968 houses, so it is the tile in front of the front door. Beds stay a count: the
official layout has no bed items, and bed positions come with the world map placements.

## Catalogue

`content/houses/` holds the 995 client 15.30 houses (878 private houses, 66 guildhalls,
51 shops; 117,226 tiles, 5,372 doors) under the House catalogue owner contract, §3 source
precedence. `build_catalogue.py` is the only writer: a rebuild keeps every committed key
and revision, so a later client rename changes `name`, never the key. The divergences
reported for review are in `samples/conversion-report.json` (engine `size` for 812 houses,
one engine name, 27 entrances not next to a door, 10 not next to a House tile, and the 46
`entrance_not_in_front_of_an_outer_door`).

The catalogue is complete (owner direction 2026-09-30, contract §5): `entrance` stays the
engine entry tile, and the 46 houses above go to the walkability check when the base map
is compiled (MAP-BUNDLE). `beds` stays the official count: the client layout has no
furniture, and the engine map has two bed items per bed for 911 houses; the other 84 are
`bed_divergence_source_id_beds_engine_bed_items` in `samples/otbm-tile-check.json`, for
the base-map owner, because bed items are base-map placements.

## Identity stability

A House key is assigned once from the official name and never changes afterwards, even if
CipSoft renames the House: the record keeps the key and updates `name` and
`provenance.source_name`; `provenance.source_id` stays the join to the client.

## Owner decisions (2026-09-29)

1. House key: slug of the official name. 2. Town: city `Area` ref. 3. `entrance`: engine
entry tile. 4. Next: House tiles from the official layout, verified against the engine map
(done here), then the TibiaWiki BR capture (workflow and summary here;
no committed facts file, owner decision 3b of 2026-09-30).
