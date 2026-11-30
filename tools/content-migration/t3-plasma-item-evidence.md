# 15.30 plasma equipment and timers

Main carries the four inactive items and their equip links. Their active
targets have canonical identities and de-equip links, but no native Item
profiles. The timed importer now emits those active profiles. The existing
equipment route resolves the active form for skill boosts and regeneration.
Custody stays on the base item when unequipped, with the remaining budget.

## Decay and equipment attributes

| Item (base → active) | Requirements and weight | Active modifiers | BR revision | English archive revision timestamp | Canary XML lines (base / active) | Crystal XML lines (base / active) |
| --- | --- | --- | --- | --- | --- | --- |
| Ring of Blue Plasma (23529 → 23530) | Ring, Paladin 100, 0.90 oz | Distance +3, magic level +1 | 446089 | 2026-07-04T12:46:02Z | 46590 / 46601 | 46779 / 46790 |
| Ring of Green Plasma (23531 → 23532) | Ring, Druid and Sorcerer 100, 0.90 oz | Magic level +2, 1 HP and 4 MP per six seconds | 438242 | 2026-07-04T12:46:36Z | 46616 / 46627 | 46805 / 46816 |
| Collar of Blue Plasma (23542 → 23526) | Neck, Paladin 150, 5.00 oz | Distance +4, magic level +2 | 438228 | 2026-07-04T18:39:26Z | 46699 / 46540 | 46888 / 46729 |
| Collar of Green Plasma (23543 → 23527) | Neck, Druid and Sorcerer 150, 5.00 oz | Magic level +3, 2 HP and 8 MP per six seconds | 438232 | 2026-07-04T18:35:28Z | 46710 / 46555 | 46899 / 46744 |

Both wikis document the 30-minute timer and zero armor. The English articles
describe partial use before resale and disappearance at expiry. The BR pages
describe explicitly equipped duration for blue and regeneration for green. For
the green collar, the exact regeneration rate is explicit in English and in
both XML rows. The pinned XML rows agree on each link, the inactive
`stopduration=1`, the 1,800-second active duration, `decayTo=0`, the modifiers
listed above, and the absence of protection modifiers. Exact Crystal bindings
and the canonical equipment records supply the production identity, slot and
eligibility. The admitted appearance and XML of each base item supply the
worn view's matching custody and physical facts.

- [BR MediaWiki API](https://www.tibiawiki.com.br/api.php) revision lookup uses `action=query&prop=revisions&rvslots=main&rvprop=ids|timestamp|content&revids=<revision>`.
- English article titles match the table. [Fandom archive](https://s3.amazonaws.com/wikia_xml_dumps/t/ti/tibiawiki_pages_current.xml.7z)
- [Canary 47dfd51f items.xml](https://github.com/opentibiabr/canary/blob/47dfd51f45280a59a1d3e50ba7edd573d7234446/data/items/items.xml#L46540)
- [Crystal 201189f8 items.xml](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data/items/items.xml#L46729)

## Held pairs

- Ring of Red Plasma (23533 → 23534) needs its equipped physical resistance
  projected through the durable base. The active-form skill projection alone
  would omit the resistance. [BR 433845](https://www.tibiawiki.com.br/index.php?oldid=433845)
- Collar of Red Plasma (23544 → 23528) already projects the skill boost from
  the durable base. Adding the same boost to the active row would count it
  twice through the equipment effects owner. [BR 438241](https://www.tibiawiki.com.br/index.php?oldid=438241)
- Star Ring (12669 → 12670) lacks a corroborated regeneration rate in the
  donor XML entries. [BR 382471](https://www.tibiawiki.com.br/index.php?oldid=382471)
