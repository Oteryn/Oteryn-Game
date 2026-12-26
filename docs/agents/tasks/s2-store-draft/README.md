# Store catalogue draft for Platform

`platform-catalogue-draft.json` is a draft in the S-5 price list format (`contract_version` 1). It is not
the active catalogue; `rulesets/economy/store/platform-catalogue.json` still is. It holds 750 offers.

Sources: the active catalogue; the Crystal store (`data/modules/scripts/gamestore/gamestore.lua`) for item
ids, house items and their prices; the owner's prices for Premium Time and prey wildcards; tibia.fandom.com
for the offers Crystal lacks.

- Removed: the outfits Lion of War and Dragon Slayer. Jouster costs 750.
- Potions and runes are one ITEM unit with `quantity` 100 to 300.
- House items name the finished item in `grant_key`. Game delivers it packed in a kit. A bed is two units.
- Gold Pouch, casks and the keg are ITEM units with `quantity` 1.
- Packs of a service (five blessings, thirty instant rewards) are one SERVICE unit with its own `grant_key`.
- Furniture prices win over decoration prices for the six items listed on both pages.

Left out until their content exists: Djinntaur, Ore Express, Ancestral Dwarven Armour, Bountiful Beer
Fountain and with them the Dwarven Legacy Bundle. Guardian Lion and Flame Bear have content and follow when
their unlock rows are in `cosmetics.json`. Tournament offers, Main Character Change and World Transfer are
left out on purpose. The Permanent Hunting Task Slot is left out because Game has weekly tasks instead and
sells their expansion.

Game cannot deliver these new rows yet: counted items, house items, Death Redemption, Temple Teleport and
the thirty instant rewards. Nothing here may be set on sale before Game says so.
