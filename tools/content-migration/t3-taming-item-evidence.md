# 15.30 taming item custody

The base native taming catalogue already binds these items to creature and mount
identities. This pass adds native Item custody for those rules. It carries the
exact Crystal Item bindings and uses the checked-in 15.30 client appearance
object for the matching ID (pickup, mobility, stack, and map collision flags).
The stack limit for Four-Leaf Clover is the shared native source importer's
Canary stack limit of 100. Names and descriptions come from the existing
canonical Item rows and pinned XML/client inputs. Existing taming configurations
retain their source-qualified odds, which are not measured Global rates.

## Profiles

TibiaWiki BR revisions below are from its MediaWiki API. English TibiaWiki dates
identify revisions in the retained Fandom archive (the live API returned HTTP
402). Both wiki articles describe the indicated creature use and agree on the
listed weight. The client and BR agree on stackability. For Lion's Heart the
wikis and both XML rows agree on the necklace slot. Its unrestricted level and
vocation come from the absence of either clause in both moveevent entries.

| Item ID and wiki title | Target | Weight | Stackable | BR revision | English revision timestamp | Canary XML line | Crystal XML line | Canary/Crystal mounts.lua lines |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 12519 Slug Drug | Slug | 2.00 oz | No | 382304 | 2025-07-26T11:24:14Z | 30216 | 30370 | 43 / 64 |
| 12547 Diapason | Crystal Wolf | 2.00 oz | No | 379840 | 2025-07-26T11:24:10Z | 30362 | 30516 | 9 / 12 |
| 12550 Golden Fir Cone | Enraged White Deer | 2.00 oz | No | 380548 | 2025-07-26T11:24:12Z | 30376 | 30530 | 14 / 17 |
| 14143 Four-Leaf Clover | Ladybug | 2.00 oz | Yes | 380348 | 2023-07-11T21:07:18Z | 32475 | 32669 | 23 / 44 |
| 17858 Leech | Water Buffalo | 2.00 oz | No | 381083 | 2025-07-26T11:29:42Z | 36126 | 36320 | 48 / 69 |
| 19136 Nail Case | Gravedigger | 2.00 oz | No | 387902 | 2025-07-26T11:30:42Z | 39110 | 39306 | 16 / 37 |
| 21439 The Lion's Heart | Noble Lion | 2.00 oz | No | 382648 | 2025-12-08T17:31:18Z | 42519 | 42733 | 38 / 59 |
| 31576 The Regalia of Suon | Gryphon | 34.00 oz | No | 382657 | 2025-07-26T12:22:46Z | 59035 | 59232 | 17 / 38 |
| 39548 Colourful Water Lily | Giant Beaver | 1.00 oz | No | 408334 | 2025-07-26T12:28:58Z | 73198 | 73404 | absent / 19 |

For the Regalia, the canonical weight and both wikis agree on 34.00 oz. The
donors give 8.50 oz. The existing canonical-weight reconciliation verifies the
discrepancy and carries the corroborated 34.00 oz. Both wikis require the
Gryphon Mask to be equipped. The native rule already checks that exact mask
and its native profile admits it in the head slot.
[BR Mask 388130](https://www.tibiawiki.com.br/index.php?oldid=388130) · [English The Regalia of Suon](https://tibia.fandom.com/wiki/The_Regalia_of_Suon)

- TibiaWiki BR API revision lookup uses `action=query&prop=revisions&rvslots=main&rvprop=ids|timestamp|content&revids=<revision>`. [BR MediaWiki API](https://www.tibiawiki.com.br/api.php)
- English titles match the table. [Fandom public archive](https://s3.amazonaws.com/wikia_xml_dumps/t/ti/tibiawiki_pages_current.xml.7z)
- Canary uses `data/items/items.xml` and `data-otservbr-global/scripts/actions/mounts/mounts.lua`. [Canary 47dfd51f](https://github.com/opentibiabr/canary/tree/47dfd51f45280a59a1d3e50ba7edd573d7234446)
- Crystal uses `data/items/items.xml` and `data-global/scripts/actions/mounts/mounts.lua`. [Crystal 201189f8](https://github.com/zimbadev/crystalserver/tree/201189f871d23597b82caf88fd611454a2ddefb8)

## Remaining taming gaps

The union of the pinned donor mount action IDs and the native taming source IDs
has 43 distinct items. The base provider and its item-profile supplements lack
12 of these. This generator admits nine, leaving three in that measured set.

- 12802 Sugar Oat. Canary gives a 15% roll with flee or consumption on failure.
  Crystal gives 7% and has a different failure path. Both wikis document
  repeated attempts, with the English Wild Horse page reporting 30 to 180+
  oats, so the existing Canary rule needs review before adding custody.
  [BR 444970](https://www.tibiawiki.com.br/index.php?oldid=444970) · [English Wild Horse](https://tibia.fandom.com/wiki/Wild_Horse)
- 24960 Astral Shaper Rune. Both wiki entries document transformation to an
  Inert Astral Shaper Rune on failure. The active rule has only the donor
  flee and retry outcomes, and the owner needs a failure-transform path.
  [BR 379069](https://www.tibiawiki.com.br/index.php?oldid=379069) · [English Astral Shaper Rune](https://tibia.fandom.com/wiki/Astral_Shaper_Rune)
- 43901 Toy Ball. BR and Canary give 1.00 oz, English and Crystal give 1.50 oz.
  Both wiki creature pages also document a Were-curse gate that is absent
  from the native Foxmouse rule.
  [BR Toy Ball 398295](https://www.tibiawiki.com.br/index.php?oldid=398295) · [BR Foxmouse 408885](https://www.tibiawiki.com.br/index.php?oldid=408885) · [English Toy Ball](https://tibia.fandom.com/wiki/Toy_Ball) · [English Foxmouse](https://tibia.fandom.com/wiki/Foxmouse)
