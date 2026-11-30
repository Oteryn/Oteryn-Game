# Content gap audit — items, outfits, addons and mounts

Audited 2026-11-30 against Oteryn/Oteryn-Game `c942431e12ecf46eda1b2dbd79df1d809b09b321`. This is a static comparison of the full **available numeric appearance catalog** and public named cosmetics. The latest complete appearance file available for this audit is client **15.30**. TibiaWiki BR lists later **15.32** content. The new item names are listed below, and the 15.32 numeric census remains unverified.

| Reference population | Reference total | Present | Partial | Missing | Data-only |
| --- | --- | --- | --- | --- | --- |
| Object IDs | 43,516 | 9,967 | 586 | 0 | 32,963 |
| Outfit | 133 | 84 | 49 | 0 | 0 |
| Addon | 266 | 148 | 118 | 0 | 0 |
| Mount | 259 | 214 | 38 | 1 | 6 |
| Total | 44,174 | 10,413 | 791 | 1 | 32,969 |

The separate 15.32 release-page supplement has **49 named objects**. Thirty have older exact-name candidates and 19 have no match. Any confirmed overlap needs the complete 15.32 appearance file, so the supplement is outside the summary.

**Present** means runtime admission with no discrepancy found in the enumerated checks. For cosmetics it requires a matching appearance and a traced starter, quest, taming, item or Store route. **Partial** means a runtime slice exists and at least one checked fact differs, or acquisition parity could not be established for a selectable cosmetic. **Data-only** means the asset or authoring exists and this census did not find a qualifying gameplay admission. **Missing** means no corresponding Oteryn entry was found. S is one binding or correction, M is a content family or multi-stage acquisition, and L is a shared mechanic or a large import. The estimates refer to the scope described in each row.

## Reference and Oteryn inventory

- Decode top-level Protobuf field 1 and collect each object’s field 1 ID. Canary has **42,107** IDs, Crystal has **43,392**, and the retained Global 15.30 file has **43,516**. Those sets are nested. Global adds **124** IDs over Crystal, and Crystal adds **1,285** over Canary. Keep the individual appearance IDs for multiphase objects. Creature, effect and missile records, XML-only aliases and liquid subtype IDs outside the object set are outside this denominator. Neither pinned upstream tree contains an `items.otb`.
- Expand every `id` and inclusive `fromid`–`toid` range in each XML. Intersect those names and facts with the appearance set. Use Global names first, then Canary and Crystal XML. The BR `Itens` category yielded **7,025** main-namespace pages after API continuation. **4,828** titles match a normalized object, XML or Oteryn name. The paginated BR categories also returned 855 Armas, 165 Armaduras, 140 Ferramentas, 1,080 Itens de Quest, 73 Itens de Domar and 24 Imbuements entries. These categories inform the player-facing cohorts and their priority. Page names that cannot be joined cleanly are unresolved, including books and variants with a shared name. The category count cannot establish the number of client object IDs.
- Oteryn has **34,139** distinct `oteryn:item.tibia.i<ID>` base definitions in `content/items/definitions/items-*.json`, including **1,159** marked materializable at that layer. The production manifest `content/spells.manifest.json` pins **10,756** native item profiles, **34** item updates and **10** starting-loadout profiles. Apply the updates as replacements or additions and then merge the starting loadout. That gives **10,769** unique native rows and **10,542** native materializable IDs. Add the **9** additional materializable IDs declared in `content/world/definitions/reference.json`. These are declaration-level admission counts. A ground appearance or map reference can render without providing inventory pickup, use, or a durable item constructor.
- The numeric cross-checks use donor socket counts, Global upgrade-class flag 48 with Forge class caps 1/2/3/10, timed durations and positive decay targets, use/equip transforms, and the Canary food and potion registrations. For each item, absent or conflicting provider fields are evidence of a gap in that provider. Several mechanics can own separate per-feature data. General XML `script` markers and client USE flags lack enough information for a complete Lua or per-map-tile audit.
- The loaded cosmetic authoring document contains **151** outfit families, **280** addon slots, **252** mount definitions and **1,434** grant aliases. The editor also has 252 mount rows. Compare by sex look IDs or mount look ID where available, then normalized English name and known aliases. Count addon 1 and addon 2 as independent unlocks. The reference union uses the BR categories and the enabled Canary and Crystal XML. It excludes future entries explicitly marked `futuro`, GM looks, and duplicate aliases.
- Cosmetic runtime evidence comes from selection and owned-grant validation in `appearance_change.rs` and `native_gameplay/cosmetics_view.rs`, **51** native taming rows for **42** distinct mounts, typed quest callback grants and source-bound item grants. The Store has **233** cosmetic offers, **233** with matching look guards. An authored grant alias is a lookup and still needs a player-facing producer. Generic or alternate grant paths alone do not establish the original quest or event acquisition.
- The current [mechanics ledger](../../architecture/reviews/MECHANICS-STATUS-2026-11-25.md) linked by [MECHANICS_STATUS.md](../tasks/MECHANICS_STATUS.md) records I05/I06/I14/I16/P18/P21/W19d as DONE for their defined slices, S06 as server PARTIAL and client DONE, and X05 universal ground-item decay as EXCLUDED by owner decision. The item census compares broader reference coverage.

## Gaps by player impact

Rows here are prioritized by blocked progression, combat and repeated gameplay, then collection access, visual or static coverage. Item instances are counted once in the summary and can inform more than one mechanic below. The appendices identify the individual entries.

| Impact | Name or cohort | Status | Size | Evidence and reference |
| --- | --- | --- | --- | --- |
| High | Basic Imbuement Scrolls from Echo Wardens | PARTIAL | M | 24 named Basic scroll IDs have native materialization. Their application is unwired. `IMBUEMENT_SCROLLS` registers 48 Intricate/Powerful scrolls and omits Basic. Tier I shrine recipes already exist. [Summer update](https://www.tibiawiki.com.br/wiki/Updates/15.30.a30dad) · [Crystal imbuements.xml](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data/XML/imbuements.xml) |
| High | Etcher 51443 and blank imbuement scroll 51442 | PARTIAL | M | Shrine/Etcher actions and inscription exist. The two identities are absent from the composed native admission inputs. Item supply through the NPC/store mint path needs confirmation. C-XML, P21 · [Blank Imbuement Scroll](https://www.tibiawiki.com.br/wiki/Blank_Imbuement_Scroll) · [Etcher](https://www.tibiawiki.com.br/wiki/Etcher) |
| High | Forge tier eligibility | PARTIAL | L | 122 admitted objects differ on forge eligibility/class/cap. Examples include Golden Helmet 3365, Warsinger Bow 8026 and Dragon Scale Legs 3363. `item_forge_live/inventory.rs` consumes the runtime forge profile. G-APP |
| High | Imbuement slot and family admission | DATA-ONLY | M | Some slot-bearing appearance IDs lack native admission. P21 covers the admission and apply path. The retained 217-row Crystal guard verifies a subset of the family rules. Four legacy slot discrepancies were resolved against the BR item pages below. C-XML · [BR imbuements](https://www.tibiawiki.com.br/wiki/Imbuements) |
| High | The Great Expedition equipment, tasks and rewards | MISSING | L | The 15.32 supplement identifies item and object names for live event tasks/rewards and gaps in the event catalogue. The Captain’s look exists. Landsailer does not resolve. [15.32 release](https://www.tibiawiki.com.br/wiki/Updates/15.32.fc9100) |
| High | Food and potion USE | PARTIAL | M | Taiyaki Ice Cream 48273 lacks the native Food profile. Other donor food/potion registrations missing admission are listed individually by ID. [Canary foods](https://github.com/opentibiabr/canary/blob/666a60f6fef803b043cbaf1c7b5fab219da9bfa9/data/scripts/actions/items/foods.lua) · [Canary potions](https://github.com/opentibiabr/canary/blob/666a60f6fef803b043cbaf1c7b5fab219da9bfa9/data/scripts/actions/items/potions.lua) |
| High | Stealth Ring 3049, Life Ring 3052/3089, Ring of Healing 3098 | PARTIAL | M | Native timed-item intake explicitly refuses these equipment effects. The selected donor defines the timed forms and modifiers. C-XML, X-XML |
| Medium | Staged corpses, timed forms and ordinary ground deadlines | PARTIAL | L | Durable corpse and supported field/equipment timers have runtime paths. Provider duration/target differences and the separate X05 ordinary-ground boundary are listed by ID below. C-XML, X-XML |
| Medium | Crystal pedestals and other item transforms | PARTIAL | M | Native transform targets diverge or are unset for the listed IDs. Quest, door and map owners can override the generic profile. C-XML, X-XML |
| Medium | Captain’s outfit and addons, Landsailer and other cosmetic unlocks | PARTIAL / MISSING / DATA-ONLY | L | The outfit and two addons have definitions. No qualifying Event Point exchange was found for them. Landsailer is missing and six other mounts have editor rows without matching runtime catalogue entries. See [cosmetic gaps](#cosmetic-gaps). |
| Low | Unadmitted object appearances | DATA-ONLY | L | 32,963 distinct IDs have no qualifying native or world item admission in the inspected inputs. The appendix orders equipment, consumables and scripted items ahead of static variants. See [data-only IDs](#data-only-object-ids). |

## Present spot checks

Each row joins a concrete donor fact, an admitted Oteryn profile and the production consumer. These are source traces. No application, PostgreSQL, heavy test or Cargo command was run.

| Item | Reference facts compared | Oteryn consumer and result |
| --- | --- | --- |
| Health Potion 266 | 125–175 health, flask 285 · [Canary potions.lua](https://github.com/opentibiabr/canary/blob/666a60f6fef803b043cbaf1c7b5fab219da9bfa9/data/scripts/actions/items/potions.lua) | Native consumption profile matches. USE dispatch resolves the definition in `item_use.rs:778–815`, then applies the durable consumption result. |
| Mana Potion 268 | 75–125 mana, flask 285 · [Canary potions.lua](https://github.com/opentibiabr/canary/blob/666a60f6fef803b043cbaf1c7b5fab219da9bfa9/data/scripts/actions/items/potions.lua) | Native consumption profile matches. USE dispatch resolves the definition in `item_use.rs:778–815`, then applies the durable consumption result. |
| Strong Mana Potion 237 | 115–185 mana, flask 283, level 50 · [Canary potions.lua](https://github.com/opentibiabr/canary/blob/666a60f6fef803b043cbaf1c7b5fab219da9bfa9/data/scripts/actions/items/potions.lua) | Native consumption profile matches. USE dispatch resolves the definition in `item_use.rs:778–815`, then applies the durable consumption result. |
| Strong Health Potion 236 | 250–350 health, flask 283, level 50 · [Canary potions.lua](https://github.com/opentibiabr/canary/blob/666a60f6fef803b043cbaf1c7b5fab219da9bfa9/data/scripts/actions/items/potions.lua) | Native consumption profile matches. USE dispatch resolves the definition in `item_use.rs:778–815`, then applies the durable consumption result. |
| Great Mana Potion 238 | 150–250 mana, flask 284, level 80 · [Crystal potions.lua](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data/scripts/actions/items/potions.lua) · [BR Great Mana Potion](https://www.tibiawiki.com.br/wiki/Great_Mana_Potion) | Native consumption profile matches. USE dispatch resolves the definition in `item_use.rs:778–815`, then applies the durable consumption result. |
| Great Health Potion 239 | 425–575 health, flask 284, level 80 · [Canary potions.lua](https://github.com/opentibiabr/canary/blob/666a60f6fef803b043cbaf1c7b5fab219da9bfa9/data/scripts/actions/items/potions.lua) | Native consumption profile matches. USE dispatch resolves the definition in `item_use.rs:778–815`, then applies the durable consumption result. |
| Great Spirit Potion 7642 | 250–350 health, 100–200 mana, flask 284, level 80 · [Canary potions.lua](https://github.com/opentibiabr/canary/blob/666a60f6fef803b043cbaf1c7b5fab219da9bfa9/data/scripts/actions/items/potions.lua) | Native consumption profile matches. USE dispatch resolves the definition in `item_use.rs:778–815`, then applies the durable consumption result. |
| Ultimate Health Potion 7643 | 650–850 health, flask 284, level 130 · [Canary potions.lua](https://github.com/opentibiabr/canary/blob/666a60f6fef803b043cbaf1c7b5fab219da9bfa9/data/scripts/actions/items/potions.lua) | Native consumption profile matches. USE dispatch resolves the definition in `item_use.rs:778–815`, then applies the durable consumption result. |
| Meat 3577 | 180 seconds of food regeneration · [Canary foods.lua](https://github.com/opentibiabr/canary/blob/666a60f6fef803b043cbaf1c7b5fab219da9bfa9/data/scripts/actions/items/foods.lua) | Native consumption profile matches. USE dispatch resolves the definition in `item_use.rs:778–815`, then applies the durable consumption result. |
| Ham 3582 | 360 seconds of food regeneration · [Canary foods.lua](https://github.com/opentibiabr/canary/blob/666a60f6fef803b043cbaf1c7b5fab219da9bfa9/data/scripts/actions/items/foods.lua) | Native consumption profile matches. USE dispatch resolves the definition in `item_use.rs:778–815`, then applies the durable consumption result. |
| Dragon Ham 3583 | 720 seconds of food regeneration · [Canary foods.lua](https://github.com/opentibiabr/canary/blob/666a60f6fef803b043cbaf1c7b5fab219da9bfa9/data/scripts/actions/items/foods.lua) | Native consumption profile matches. USE dispatch resolves the definition in `item_use.rs:778–815`, then applies the durable consumption result. |
| Backpack 2854 | 20 places and one imbuement slot · C-XML | Native container profile, capacity-family permission and one slot. Item move/container and imbuement target admission consume the respective fields. |
| Magic Sword 3288 | Two slots, class 2 and tier cap 2 · [BR Magic Sword](https://www.tibiawiki.com.br/wiki/Magic_Sword) | Native slots and family list match the inspected facts. `imbuement.rs` resolves eligibility and `item_forge_live/inventory.rs:38–39` reads class and cap. |
| Royal Helmet 3392 | Two slots and class 2 · C-XML, G-APP | Native slots are 2, armor is 9, forge profile is class 2/cap 2. Equipment and Forge use the same admitted item identity. |
| Energy Ring 3051 → 3088 | Equip/unequip pair and 600 s active form · C-XML, X-XML | `timed_item_content.rs:45–126` resolves the pair and duration. `equipment_effects_owner.rs:216` attaches mana shield from the equipped form. |
| Poison field 105 | 248 s and decay to removal · C-XML, X-XML | Native ground policy has a 248,000 ms absolute deadline and poison condition entries. The world-item cast owner schedules expiry. |
| Hunting Horn 12260 | Boar → Rapid Boar, 40% chance · [Canary mounts.lua](https://github.com/opentibiabr/canary/blob/666a60f6fef803b043cbaf1c7b5fab219da9bfa9/data-otservbr-global/scripts/actions/mounts/mounts.lua) | The exact pair, chance and typed grant are present in `taming-native.json`. `mount_taming.rs` validates the target and commits the result. |

The BR pages agree with native on one slot for Stoic Iks Cuirass 44619 and two each for Draining Inferniarch Bow 49859, Rending Inferniarch Arbalest 49861 and Siphoning Inferniarch Arbalest 49863. Jade Legs 50185 leaves the wiki slot field blank, so the single-slot Canary claim is unresolved. [Stoic Iks Cuirass](https://www.tibiawiki.com.br/wiki/Stoic_Iks_Cuirass) · [Draining Inferniarch Bow](https://www.tibiawiki.com.br/wiki/Draining_Inferniarch_Bow) · [Rending Inferniarch Arbalest](https://www.tibiawiki.com.br/wiki/Rending_Inferniarch_Arbalest) · [Siphoning Inferniarch Arbalest](https://www.tibiawiki.com.br/wiki/Siphoning_Inferniarch_Arbalest) · [Jade Legs](https://www.tibiawiki.com.br/wiki/Jade_Legs)

For Ultimate Spirit Potion 23374, BR documents average 200 mana, consistent with the native 150–250 range. Canary has 100–200 and Crystal has 250–350. The exact Global endpoints remain unverified. [BR Ultimate Spirit Potion](https://www.tibiawiki.com.br/wiki/Ultimate_Spirit_Potion)

## Sources

- **2026-11-30, Tibia.com.** The outfit and mount guide requests returned HTTP 403 and a Cloudflare challenge. No login or challenge workaround was used. [Outfits](https://www.tibia.com/gameguides/?subtopic=outfits) · [Mounts](https://www.tibia.com/gameguides/?subtopic=mounts)
- **2026-11-30, TibiaWiki Fandom.** `api.php` returned HTTP 402 with `Please contact the site owner for access.` The requests identified this read-only audit and its repository in the user agent. [Categorymembers API](https://tibia.fandom.com/api.php?action=query&list=categorymembers&cmtitle=Category%3AItems&cmlimit=10&format=json)
- **2026-11-30, TibiaWiki BR.** MediaWiki category members and page revisions were accessible. The public catalogues supplied the live release context and addon fields. [Categoria:Itens](https://www.tibiawiki.com.br/wiki/Categoria%3AItens) · [Categoria:Outfits](https://www.tibiawiki.com.br/wiki/Categoria%3AOutfits) · [Categoria:Montarias](https://www.tibiawiki.com.br/wiki/Categoria%3AMontarias) · [Itens de Domar](https://www.tibiawiki.com.br/wiki/Itens_de_Domar) · [Imbuements](https://www.tibiawiki.com.br/wiki/Imbuements) · [Exaltation Forge](https://www.tibiawiki.com.br/wiki/Exaltation_Forge) · [Updates/15.30.a30dad](https://www.tibiawiki.com.br/wiki/Updates/15.30.a30dad) · [Updates/15.32.fc9100](https://www.tibiawiki.com.br/wiki/Updates/15.32.fc9100) · [Updates/futuro](https://www.tibiawiki.com.br/wiki/Updates/futuro)
- **2026-11-30, Canary.** Main SHA `666a60f6fef803b043cbaf1c7b5fab219da9bfa9`. The global pack uses shared root data for appearances, items and cosmetics. Its global scripts were used for mount and addon sources. [C-APP](https://github.com/opentibiabr/canary/blob/666a60f6fef803b043cbaf1c7b5fab219da9bfa9/data/items/appearances.dat) · [C-XML](https://github.com/opentibiabr/canary/blob/666a60f6fef803b043cbaf1c7b5fab219da9bfa9/data/items/items.xml) · [schema](https://github.com/opentibiabr/canary/blob/666a60f6fef803b043cbaf1c7b5fab219da9bfa9/src/protobuf/appearances.proto) · [mounts.xml](https://github.com/opentibiabr/canary/blob/666a60f6fef803b043cbaf1c7b5fab219da9bfa9/data/XML/mounts.xml) · [outfits.xml](https://github.com/opentibiabr/canary/blob/666a60f6fef803b043cbaf1c7b5fab219da9bfa9/data/XML/outfits.xml) · [imbuements.xml](https://github.com/opentibiabr/canary/blob/666a60f6fef803b043cbaf1c7b5fab219da9bfa9/data/XML/imbuements.xml) · [global mount actions](https://github.com/opentibiabr/canary/blob/666a60f6fef803b043cbaf1c7b5fab219da9bfa9/data-otservbr-global/scripts/actions/mounts/mounts.lua) · [global outfit/addon quests](https://github.com/opentibiabr/canary/blob/666a60f6fef803b043cbaf1c7b5fab219da9bfa9/data-otservbr-global/lib/core/quests/catalog/012_outfit_and_addon_quests.lua)
- **2026-11-30, Crystal.** The donor was found at `zimbadev/crystalserver@201189f871d23597b82caf88fd611454a2ddefb8`. Its XML and appearance rows supply later IDs, mount look checks and Basic scroll IDs. [X-APP](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data/items/appearances.dat) · [X-XML](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data/items/items.xml) · [mounts.xml](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data/XML/mounts.xml) · [outfits.xml](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data/XML/outfits.xml) · [imbuements.xml](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data/XML/imbuements.xml) · [mount actions](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data-global/scripts/actions/mounts/mounts.lua)
- **2026-11-30, G-APP.** The retained CipSoft Global **15.30** appearance file `content/assets/files/appearances-2dfa943b548472a1ddc7bc5afe97945bc75e14f1f41d74f728f8e622f5dae7e2.dat` and its pinned membership metadata. The payload enumerates objects, including unnamed tiles and internal variants. [Admitted appearance manifests](../../../imports/official/appearance-membership/admitted.json)

## Cosmetic gaps

| Cosmetic | Look ID or addon | Status | Size | Finding and reference |
| --- | --- | --- | --- | --- |
| Landsailer | — | MISSING | M | No matching native or editor entry located. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Landsailer) |
| Alpha Demonosaur | — | DATA-ONLY | M | Local editor declaration has no matching runtime look entry. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Alpha_Demonosaur) |
| Benevolent Coral Rhea | — | DATA-ONLY | M | Local editor declaration has no matching runtime look entry. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Benevolent_Coral_Rhea) |
| Benevolent Eventide Nandu | — | DATA-ONLY | M | Local editor declaration has no matching runtime look entry. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Benevolent_Eventide_Nandu) |
| Benevolent Savanna Ostrich | — | DATA-ONLY | M | Local editor declaration has no matching runtime look entry. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Benevolent_Savanna_Ostrich) |
| Flame Bear | — | DATA-ONLY | M | Local editor declaration has no matching runtime look entry. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Flame_Bear) |
| Guardian Lion | — | DATA-ONLY | M | Local editor declaration has no matching runtime look entry. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Guardian_Lion) |
| Afflicted Outfits | 430, 431 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Afflicted_Outfits) |
| Afflicted Outfits | Addon 1 · 430, 431 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Afflicted_Outfits) |
| Afflicted Outfits | Addon 2 · 430, 431 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Afflicted_Outfits) |
| Ancient Aucar Outfits | Addon 1 · 1597, 1598 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Ancient_Aucar_Outfits) |
| Ancient Aucar Outfits | Addon 2 · 1597, 1598 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Ancient_Aucar_Outfits) |
| Antelope | 1281 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Antelope) |
| Ashen Coast Predator | 1909 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Ashen_Coast_Predator) |
| Assassin Outfits | 152, 156 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Assassin_Outfits) |
| Azudocus | 621 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Azudocus) |
| Barbarian Outfits | Addon 1 · 143, 147 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Barbarian_Outfits) |
| Barbarian Outfits | Addon 2 · 143, 147 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Barbarian_Outfits) |
| Battle Mage Outfits | 1069, 1070 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Battle_Mage_Outfits) |
| Battle Mage Outfits | Addon 1 · 1069, 1070 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Battle_Mage_Outfits) |
| Battle Mage Outfits | Addon 2 · 1069, 1070 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Battle_Mage_Outfits) |
| Beggar Outfits | 153, 157 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Beggar_Outfits) |
| Beggar Outfits | Addon 1 · 153, 157 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Beggar_Outfits) |
| Beggar Outfits | Addon 2 · 153, 157 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Beggar_Outfits) |
| Blazebringer | 376 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Blazebringer) |
| Blue Rolling Barrel | 1257 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Blue_Rolling_Barrel) |
| Bright Percht Sleigh | 1164 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Bright_Percht_Sleigh) |
| Bright Percht Sleigh Variant | 1230 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Bright_Percht_Sleigh_Variant) |
| Brotherhood of Bones Outfits | 278, 279 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Brotherhood_of_Bones_Outfits) |
| Brotherhood of Bones Outfits | Addon 1 · 278, 279 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Brotherhood_of_Bones_Outfits) |
| Brotherhood of Bones Outfits | Addon 2 · 278, 279 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Brotherhood_of_Bones_Outfits) |
| Captain&#x27;s Outfits | 1940 / 1941 | PARTIAL | M | Runtime look is defined. Event Point exchange is unverified. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Captain%27s_Outfits) |
| Captain&#x27;s Outfits | Addon 1 · 1940 / 1941 | PARTIAL | M | Runtime look is defined. Event Point exchange is unverified. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Captain%27s_Outfits) |
| Captain&#x27;s Outfits | Addon 2 · 1940 / 1941 | PARTIAL | M | Runtime look is defined. Event Point exchange is unverified. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Captain%27s_Outfits) |
| Carpacosaurus | 622 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Carpacosaurus) |
| Cave Explorer Outfits | 574, 575 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Cave_Explorer_Outfits) |
| Cave Explorer Outfits | Addon 1 · 574, 575 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Cave_Explorer_Outfits) |
| Cave Explorer Outfits | Addon 2 · 574, 575 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Cave_Explorer_Outfits) |
| Citizen of Issavi Outfits | 1386, 1387 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Citizen_of_Issavi_Outfits) |
| Citizen of Issavi Outfits | Addon 1 · 1386, 1387 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Citizen_of_Issavi_Outfits) |
| Citizen of Issavi Outfits | Addon 2 · 1386, 1387 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Citizen_of_Issavi_Outfits) |
| Citizen Outfits | Addon 1 · 128, 136 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Citizen_Outfits) |
| Citizen Outfits | Addon 2 · 128, 136 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Citizen_Outfits) |
| Cold Percht Sleigh | 1163 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Cold_Percht_Sleigh) |
| Cold Percht Sleigh Variant | 1229 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Cold_Percht_Sleigh_Variant) |
| Crimson Bay Predator | 1910 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Crimson_Bay_Predator) |
| Crystal Warlord Outfits | 512, 513 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Crystal_Warlord_Outfits) |
| Crystal Warlord Outfits | Addon 1 · 512, 513 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Crystal_Warlord_Outfits) |
| Crystal Warlord Outfits | Addon 2 · 512, 513 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Crystal_Warlord_Outfits) |
| Dark Percht Sleigh | 1165 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Dark_Percht_Sleigh) |
| Dark Percht Sleigh Variant | 1231 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Dark_Percht_Sleigh_Variant) |
| Decaying Defender Outfits | 1662, 1663 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Decaying_Defender_Outfits) |
| Decaying Defender Outfits | Addon 1 · 1662, 1663 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Decaying_Defender_Outfits) |
| Decaying Defender Outfits | Addon 2 · 1662, 1663 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Decaying_Defender_Outfits) |
| Deepling Outfits | 463, 464 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Deepling_Outfits) |
| Deepling Outfits | Addon 1 · 463, 464 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Deepling_Outfits) |
| Deepling Outfits | Addon 2 · 463, 464 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Deepling_Outfits) |
| Demon Hunter Outfits | 288, 289 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Demon_Hunter_Outfits) |
| Demon Hunter Outfits | Addon 1 · 288, 289 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Demon_Hunter_Outfits) |
| Demon Hunter Outfits | Addon 2 · 288, 289 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Demon_Hunter_Outfits) |
| Demon Outfits | 541, 542 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Demon_Outfits) |
| Discoverer Outfits | 1094, 1095 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Discoverer_Outfits) |
| Discoverer Outfits | Addon 1 · 1094, 1095 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Discoverer_Outfits) |
| Discoverer Outfits | Addon 2 · 1094, 1095 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Discoverer_Outfits) |
| Draccoon Herald Outfits | 1722, 1723 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Draccoon_Herald_Outfits) |
| Dream Warden Outfits | 577, 578 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Dream_Warden_Outfits) |
| Dream Warden Outfits | Addon 1 · 577, 578 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Dream_Warden_Outfits) |
| Dream Warden Outfits | Addon 2 · 577, 578 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Dream_Warden_Outfits) |
| Dream Warrior Outfits | 1146, 1147 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Dream_Warrior_Outfits) |
| Dream Warrior Outfits | Addon 1 · 1146, 1147 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Dream_Warrior_Outfits) |
| Dream Warrior Outfits | Addon 2 · 1146, 1147 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Dream_Warrior_Outfits) |
| Druid Outfits | Addon 1 · 144, 148 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Druid_Outfits) |
| Druid Outfits | Addon 2 · 144, 148 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Druid_Outfits) |
| Elementalist Outfits | 432, 433 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Elementalist_Outfits) |
| Falconer Outfits | 1282, 1283 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Falconer_Outfits) |
| Falconer Outfits | Addon 1 · 1282, 1283 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Falconer_Outfits) |
| Falconer Outfits | Addon 2 · 1282, 1283 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Falconer_Outfits) |
| Feral Trapper Outfits | 1906, 1907 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Feral_Trapper_Outfits) |
| Feral Trapper Outfits | Addon 1 · 1906, 1907 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Feral_Trapper_Outfits) |
| Feral Trapper Outfits | Addon 2 · 1906, 1907 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Feral_Trapper_Outfits) |
| Festive Outfits | 929, 931 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Festive_Outfits) |
| Festive Outfits | Addon 1 · 929, 931 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Festive_Outfits) |
| Festive Outfits | Addon 2 · 929, 931 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Festive_Outfits) |
| Fiend Slayer Outfits | 1808, 1809 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Fiend_Slayer_Outfits) |
| Fiend Slayer Outfits | Addon 1 · 1808, 1809 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Fiend_Slayer_Outfits) |
| Fiend Slayer Outfits | Addon 2 · 1808, 1809 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Fiend_Slayer_Outfits) |
| Finished Bright Percht Sleigh | 1233 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Finished_Bright_Percht_Sleigh) |
| Finished Cold Percht Sleigh | 1232 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Finished_Cold_Percht_Sleigh) |
| Finished Dark Percht Sleigh | 1234 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Finished_Dark_Percht_Sleigh) |
| Fire-Fighter Outfits | 1568, 1569 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Fire-Fighter_Outfits) |
| Fire-Fighter Outfits | Addon 1 · 1568, 1569 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Fire-Fighter_Outfits) |
| Fire-Fighter Outfits | Addon 2 · 1568, 1569 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Fire-Fighter_Outfits) |
| Formal Dress Outfits | 1460, 1461 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Formal_Dress_Outfits) |
| Formal Dress Outfits | Addon 1 · 1460, 1461 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Formal_Dress_Outfits) |
| Formal Dress Outfits | Addon 2 · 1460, 1461 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Formal_Dress_Outfits) |
| Gloom Maw | 1866 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [Crystal mounts.xml](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data/XML/mounts.xml) |
| Gloom Maw (Mount) | 1867 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Gloom_Maw_%28Mount%29) |
| Glooth Engineer Outfits | 610, 618 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Glooth_Engineer_Outfits) |
| Glooth Engineer Outfits | Addon 1 · 610, 618 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Glooth_Engineer_Outfits) |
| Glooth Engineer Outfits | Addon 2 · 610, 618 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Glooth_Engineer_Outfits) |
| Green Rolling Barrel | 1259 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Green_Rolling_Barrel) |
| Hand of the Inquisition Outfits | 1243, 1244 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Hand_of_the_Inquisition_Outfits) |
| Hand of the Inquisition Outfits | Addon 1 · 1243, 1244 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Hand_of_the_Inquisition_Outfits) |
| Hand of the Inquisition Outfits | Addon 2 · 1243, 1244 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Hand_of_the_Inquisition_Outfits) |
| Hell Demonosaur | 1826 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Hell_Demonosaur) |
| Hunter Outfits | Addon 1 · 129, 137 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Hunter_Outfits) |
| Hunter Outfits | Addon 2 · 129, 137 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Hunter_Outfits) |
| Illuminator Outfits | 1860, 1861 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Illuminator_Outfits) |
| Illuminator Outfits | Addon 1 · 1860, 1861 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Illuminator_Outfits) |
| Illuminator Outfits | Addon 2 · 1860, 1861 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Illuminator_Outfits) |
| Insectoid Outfits | 465, 466 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Insectoid_Outfits) |
| Insectoid Outfits | Addon 1 · 465, 466 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Insectoid_Outfits) |
| Insectoid Outfits | Addon 2 · 465, 466 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Insectoid_Outfits) |
| Jaracal (Montaria) | 1962 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Jaracal_%28Montaria%29) |
| Jersey Outfits | 619, 620 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Jersey_Outfits) |
| Jersey Outfits | Addon 1 · 619, 620 | PARTIAL | S | Local runtime look admits fewer addon layers than the reference. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Jersey_Outfits) |
| Jersey Outfits | Addon 2 · 619, 620 | PARTIAL | S | Local runtime look admits fewer addon layers than the reference. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Jersey_Outfits) |
| Jester Outfits | 270, 273 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Jester_Outfits) |
| Jester Outfits | Addon 1 · 270, 273 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Jester_Outfits) |
| Jester Outfits | Addon 2 · 270, 273 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Jester_Outfits) |
| Krakoloss | 1363 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Krakoloss) |
| Mage Outfits | Addon 1 · 130, 138 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Mage_Outfits) |
| Mage Outfits | Addon 2 · 130, 138 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Mage_Outfits) |
| Makeshift Warrior Outfits | 1042, 1043 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Makeshift_Warrior_Outfits) |
| Makeshift Warrior Outfits | Addon 1 · 1042, 1043 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Makeshift_Warrior_Outfits) |
| Makeshift Warrior Outfits | Addon 2 · 1042, 1043 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Makeshift_Warrior_Outfits) |
| Monk Outfits | Addon 1 · 1824, 1825 | PARTIAL | S | Local runtime look admits fewer addon layers than the reference. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Monk_Outfits) |
| Monk Outfits | Addon 2 · 1824, 1825 | PARTIAL | S | Local runtime look admits fewer addon layers than the reference. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Monk_Outfits) |
| Mutated Abomination (Mount) | 1599 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Mutated_Abomination_%28Mount%29) |
| Mystic Jaguar (Mount) | 1721 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Mystic_Jaguar_%28Mount%29) |
| Newly Wed Outfits | 328, 329 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Newly_Wed_Outfits) |
| Newly Wed Outfits | Addon 1 · 328, 329 | PARTIAL | S | Local runtime look admits fewer addon layers than the reference. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Newly_Wed_Outfits) |
| Newly Wed Outfits | Addon 2 · 328, 329 | PARTIAL | S | Local runtime look admits fewer addon layers than the reference. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Newly_Wed_Outfits) |
| Nightmare Outfits | 268, 269 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Nightmare_Outfits) |
| Nightmare Outfits | Addon 1 · 268, 269 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Nightmare_Outfits) |
| Nightmare Outfits | Addon 2 · 268, 269 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Nightmare_Outfits) |
| Nobleman Outfits | Addon 1 · 132, 140 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Nobleman_Outfits) |
| Nobleman Outfits | Addon 2 · 132, 140 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Nobleman_Outfits) |
| Norseman Outfits | 251, 252 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Norseman_Outfits) |
| Norseman Outfits | Addon 1 · 251, 252 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Norseman_Outfits) |
| Norseman Outfits | Addon 2 · 251, 252 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Norseman_Outfits) |
| Orcsoberfest Garb Outfits | 1251, 1252 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Orcsoberfest_Garb_Outfits) |
| Orcsoberfest Garb Outfits | Addon 1 · 1251, 1252 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Orcsoberfest_Garb_Outfits) |
| Orcsoberfest Garb Outfits | Addon 2 · 1251, 1252 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Orcsoberfest_Garb_Outfits) |
| Percht Raider Outfits | 1161, 1162 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Percht_Raider_Outfits) |
| Percht Raider Outfits | Addon 1 · 1161, 1162 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Percht_Raider_Outfits) |
| Percht Raider Outfits | Addon 2 · 1161, 1162 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Percht_Raider_Outfits) |
| Phant (Mount) | 1417 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Phant_%28Mount%29) |
| Pirate Outfits | 151, 155 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Pirate_Outfits) |
| Platesaurian | 547 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Platesaurian) |
| Poltergeist Outfits | 1270, 1271 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Poltergeist_Outfits) |
| Poltergeist Outfits | Addon 1 · 1270, 1271 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Poltergeist_Outfits) |
| Poltergeist Outfits | Addon 2 · 1270, 1271 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Poltergeist_Outfits) |
| Radiant Nimbus | 1975 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Radiant_Nimbus) |
| Rascoohan Outfits | 1371, 1372 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Rascoohan_Outfits) |
| Rascoohan Outfits | Addon 1 · 1371, 1372 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Rascoohan_Outfits) |
| Rascoohan Outfits | Addon 2 · 1371, 1372 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Rascoohan_Outfits) |
| Recruiter Outfits | 745, 746 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Recruiter_Outfits) |
| Recruiter Outfits | Addon 1 · 745, 746 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Recruiter_Outfits) |
| Recruiter Outfits | Addon 2 · 745, 746 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Recruiter_Outfits) |
| Red Rolling Barrel | 1258 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Red_Rolling_Barrel) |
| Reliable Ram | 1934 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Reliable_Ram) |
| Rented Horse (Brown) | 438 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [Crystal mounts.xml](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data/XML/mounts.xml) |
| Rented Horse (Gray) | 437 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [Crystal mounts.xml](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data/XML/mounts.xml) |
| Rented Horse (Marrom Escuro) | 421 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Rented_Horse_%28Marrom_Escuro%29) |
| Retro Citizen Outfits | Addon 1 · 974, 975 | PARTIAL | S | Local runtime look admits fewer addon layers than the reference. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Retro_Citizen_Outfits) |
| Retro Citizen Outfits | Addon 2 · 974, 975 | PARTIAL | S | Local runtime look admits fewer addon layers than the reference. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Retro_Citizen_Outfits) |
| Retro Hunter Outfits | Addon 1 · 972, 973 | PARTIAL | S | Local runtime look admits fewer addon layers than the reference. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Retro_Hunter_Outfits) |
| Retro Hunter Outfits | Addon 2 · 972, 973 | PARTIAL | S | Local runtime look admits fewer addon layers than the reference. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Retro_Hunter_Outfits) |
| Retro Knight Outfits | Addon 1 · 970, 971 | PARTIAL | S | Local runtime look admits fewer addon layers than the reference. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Retro_Knight_Outfits) |
| Retro Knight Outfits | Addon 2 · 970, 971 | PARTIAL | S | Local runtime look admits fewer addon layers than the reference. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Retro_Knight_Outfits) |
| Retro Mage Outfits | Addon 1 · 968, 969 | PARTIAL | S | Local runtime look admits fewer addon layers than the reference. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Retro_Mage_Outfits) |
| Retro Mage Outfits | Addon 2 · 968, 969 | PARTIAL | S | Local runtime look admits fewer addon layers than the reference. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Retro_Mage_Outfits) |
| Retro Nobleman Outfits | Addon 1 · 966, 967 | PARTIAL | S | Local runtime look admits fewer addon layers than the reference. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Retro_Nobleman_Outfits) |
| Retro Nobleman Outfits | Addon 2 · 966, 967 | PARTIAL | S | Local runtime look admits fewer addon layers than the reference. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Retro_Nobleman_Outfits) |
| Retro Summoner Outfits | Addon 1 · 964, 965 | PARTIAL | S | Local runtime look admits fewer addon layers than the reference. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Retro_Summoner_Outfits) |
| Retro Summoner Outfits | Addon 2 · 964, 965 | PARTIAL | S | Local runtime look admits fewer addon layers than the reference. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Retro_Summoner_Outfits) |
| Retro Warrior Outfits | Addon 1 · 962, 963 | PARTIAL | S | Local runtime look admits fewer addon layers than the reference. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Retro_Warrior_Outfits) |
| Retro Warrior Outfits | Addon 2 · 962, 963 | PARTIAL | S | Local runtime look admits fewer addon layers than the reference. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Retro_Warrior_Outfits) |
| Revenant Outfits | 1322, 1323 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Revenant_Outfits) |
| Revenant Outfits | Addon 1 · 1322, 1323 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Revenant_Outfits) |
| Revenant Outfits | Addon 2 · 1322, 1323 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Revenant_Outfits) |
| Rift Runner | 848 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Rift_Runner) |
| Ripptor | 1577 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Ripptor) |
| Rootwalker Outfits | 1774, 1775 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Rootwalker_Outfits) |
| Royal Bounacean Advisor Outfits | 1436, 1437 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Royal_Bounacean_Advisor_Outfits) |
| Royal Bounacean Advisor Outfits | Addon 1 · 1436, 1437 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Royal_Bounacean_Advisor_Outfits) |
| Royal Bounacean Advisor Outfits | Addon 2 · 1436, 1437 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Royal_Bounacean_Advisor_Outfits) |
| Royal Costume Outfits | 1456, 1457 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Royal_Costume_Outfits) |
| Royal Costume Outfits | Addon 1 · 1456, 1457 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Royal_Costume_Outfits) |
| Royal Costume Outfits | Addon 2 · 1456, 1457 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Royal_Costume_Outfits) |
| Shaman Outfits | 154, 158 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Shaman_Outfits) |
| Shaman Outfits | Addon 1 · 154, 158 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Shaman_Outfits) |
| Shaman Outfits | Addon 2 · 154, 158 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Shaman_Outfits) |
| Shellodon | 1430 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Shellodon) |
| Soil Guardian Outfits | 514, 516 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Soil_Guardian_Outfits) |
| Soil Guardian Outfits | Addon 1 · 514, 516 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Soil_Guardian_Outfits) |
| Soil Guardian Outfits | Addon 2 · 514, 516 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Soil_Guardian_Outfits) |
| Stampor (Mount) | 378 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Stampor_%28Mount%29) |
| Summoner Outfits | Addon 1 · 133, 141 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Summoner_Outfits) |
| Summoner Outfits | Addon 2 · 133, 141 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Summoner_Outfits) |
| Tidal Seawater Predator | 1908 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Tidal_Seawater_Predator) |
| Ursagrodon | 548 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Ursagrodon) |
| Warmaster Outfits | 335, 336 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Warmaster_Outfits) |
| Warrior Outfits | Addon 1 · 134, 142 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Warrior_Outfits) |
| Warrior Outfits | Addon 2 · 134, 142 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Warrior_Outfits) |
| Wayfarer Outfits | 366, 367 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Wayfarer_Outfits) |
| Wizard Outfits | Addon 1 · 145, 149 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Wizard_Outfits) |
| Wizard Outfits | Addon 2 · 145, 149 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Wizard_Outfits) |
| Yalaharian Outfits | 324, 325 | PARTIAL | M | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Yalaharian_Outfits) |
| Yalaharian Outfits | Addon 1 · 324, 325 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Yalaharian_Outfits) |
| Yalaharian Outfits | Addon 2 · 324, 325 | PARTIAL | S | Runtime look exists. Reference acquisition is unverified or absent. [TibiaWiki BR](https://www.tibiawiki.com.br/wiki/Yalaharian_Outfits) |

## Item behavior gaps by ID

A row can reflect a provider-data discrepancy where an independent quest, item, or world owner may supply an override. Source codes refer to the pinned links above.

| Item | ID | Status | Size | Difference and source |
| --- | --- | --- | --- | --- |
| blank imbuement scroll | 51442 | PARTIAL | M | Imbuement supply — custom NPC/USE path exists, but default item sources lack native materialization · C-XML |
| etcher | 51443 | PARTIAL | M | Imbuement supply — custom NPC/USE path exists, but default item sources lack native materialization · C-XML |
| basic bash scroll | 53751 | PARTIAL | M | Scroll use — Basic scroll identity has no native scroll apply entry · X-XML |
| basic blockade scroll | 53752 | PARTIAL | M | Scroll use — Basic scroll identity has no native scroll apply entry · X-XML |
| basic chop scroll | 53753 | PARTIAL | M | Scroll use — Basic scroll identity has no native scroll apply entry · X-XML |
| basic cloud fabric scroll | 53754 | PARTIAL | M | Scroll use — Basic scroll identity has no native scroll apply entry · X-XML |
| basic demon presence scroll | 53755 | PARTIAL | M | Scroll use — Basic scroll identity has no native scroll apply entry · X-XML |
| basic dragon hide scroll | 53756 | PARTIAL | M | Scroll use — Basic scroll identity has no native scroll apply entry · X-XML |
| basic electrify scroll | 53757 | PARTIAL | M | Scroll use — Basic scroll identity has no native scroll apply entry · X-XML |
| basic epiphany scroll | 53758 | PARTIAL | M | Scroll use — Basic scroll identity has no native scroll apply entry · X-XML |
| basic featherweight scroll | 53759 | PARTIAL | M | Scroll use — Basic scroll identity has no native scroll apply entry · X-XML |
| basic frost scroll | 53760 | PARTIAL | M | Scroll use — Basic scroll identity has no native scroll apply entry · X-XML |
| basic lich shroud scroll | 53761 | PARTIAL | M | Scroll use — Basic scroll identity has no native scroll apply entry · X-XML |
| basic precision scroll | 53762 | PARTIAL | M | Scroll use — Basic scroll identity has no native scroll apply entry · X-XML |
| basic punch scroll | 53763 | PARTIAL | M | Scroll use — Basic scroll identity has no native scroll apply entry · X-XML |
| basic quara scale scroll | 53764 | PARTIAL | M | Scroll use — Basic scroll identity has no native scroll apply entry · X-XML |
| basic reap scroll | 53765 | PARTIAL | M | Scroll use — Basic scroll identity has no native scroll apply entry · X-XML |
| basic scorch scroll | 53766 | PARTIAL | M | Scroll use — Basic scroll identity has no native scroll apply entry · X-XML |
| basic slash scroll | 53767 | PARTIAL | M | Scroll use — Basic scroll identity has no native scroll apply entry · X-XML |
| basic snake skin scroll | 53768 | PARTIAL | M | Scroll use — Basic scroll identity has no native scroll apply entry · X-XML |
| basic strike scroll | 53769 | PARTIAL | M | Scroll use — Basic scroll identity has no native scroll apply entry · X-XML |
| basic swiftness scroll | 53770 | PARTIAL | M | Scroll use — Basic scroll identity has no native scroll apply entry · X-XML |
| basic vampirism scroll | 53771 | PARTIAL | M | Scroll use — Basic scroll identity has no native scroll apply entry · X-XML |
| basic venom scroll | 53772 | PARTIAL | M | Scroll use — Basic scroll identity has no native scroll apply entry · X-XML |
| basic vibrancy scroll | 53773 | PARTIAL | M | Scroll use — Basic scroll identity has no native scroll apply entry · X-XML |
| basic void scroll | 53774 | PARTIAL | M | Scroll use — Basic scroll identity has no native scroll apply entry · X-XML |
| crimson sword | 860 | PARTIAL | M | Forge — appearance class 1, native unset · C-XML / G-APP |
| jester hat | 894 | PARTIAL | M | Forge — appearance class 2, native unset · C-XML / G-APP |
| stealth ring | 3049 | PARTIAL | M | Timed equipment — invisibility/regeneration effect explicitly refused · C-XML |
| life ring | 3052 | PARTIAL | M | Timed equipment — invisibility/regeneration effect explicitly refused · C-XML |
| life ring | 3089 | PARTIAL | M | Timed equipment — invisibility/regeneration effect explicitly refused · C-XML |
| ring of healing | 3098 | PARTIAL | M | Timed equipment — invisibility/regeneration effect explicitly refused · C-XML |
| light mace | 3325 | PARTIAL | M | Forge — appearance class 4, native unset · C-XML / G-APP |
| daramian axe | 3329 | PARTIAL | M | Forge — appearance class 4, native unset · C-XML / G-APP |
| lich staff | 3343 | PARTIAL | M | Forge — appearance class 4, native unset · C-XML / G-APP |
| dragon scale legs | 3363 | PARTIAL | M | Forge — appearance class 4, native unset · C-XML / G-APP |
| golden helmet | 3365 | PARTIAL | M | Forge — appearance class 4, native unset · C-XML / G-APP |
| winged helmet | 3368 | PARTIAL | M | Forge — appearance class 4, native unset · C-XML / G-APP |
| horned helmet | 3390 | PARTIAL | M | Forge — appearance class 4, native unset · C-XML / G-APP |
| ceremonial mask | 3395 | PARTIAL | M | Forge — appearance class 4, native unset · C-XML / G-APP |
| dwarven legs | 3398 | PARTIAL | M | Forge — appearance class 3, native unset · C-XML / G-APP |
| native armor | 3402 | PARTIAL | M | Forge — appearance class 4, native unset · C-XML / G-APP |
| red robe | 3566 | PARTIAL | M | Forge — appearance class 1, native unset · C-XML / G-APP |
| steel axe | 7773 | PARTIAL | M | Forge — appearance class 1, native unset · C-XML / G-APP |
| mage hat | 7992 | PARTIAL | M | Forge — appearance class 1, native unset · C-XML / G-APP |
| warsinger bow | 8026 | PARTIAL | M | Forge — appearance class 3, native unset · C-XML / G-APP |
| Yol&#x27;s bow | 8028 | PARTIAL | M | Forge — appearance class 4, native unset · C-XML / G-APP |
| Elethriel&#x27;s elemental bow | 8030 | PARTIAL | M | Forge — appearance class 4, native unset · C-XML / G-APP |
| robe of the ice queen | 8038 | PARTIAL | M | Forge — appearance class 4, native unset · C-XML / G-APP |
| windborn colossus armor | 8055 | PARTIAL | M | Forge — appearance class 2, native unset · C-XML / G-APP |
| master archer&#x27;s armor | 8060 | PARTIAL | M | Forge — appearance class 3, native unset · C-XML / G-APP |
| ranger legs | 8095 | PARTIAL | M | Forge — appearance class 1, native unset · C-XML / G-APP |
| solar axe | 8097 | PARTIAL | M | Forge — appearance class 4, native unset · C-XML / G-APP |
| the epiphany | 8103 | PARTIAL | M | Forge — appearance class 4, native unset · C-XML / G-APP |
| yalahari armor | 8862 | PARTIAL | M | Forge — appearance class 2, native unset · C-XML / G-APP |
| yalahari leg piece | 8863 | PARTIAL | M | Forge — appearance class 2, native unset · C-XML / G-APP |
| yalahari mask | 8864 | PARTIAL | M | Forge — appearance class 2, native unset · C-XML / G-APP |
| crystal boots | 10200 | PARTIAL | M | Forge — appearance class 4, native unset · C-XML / G-APP |
| thorn spitter | 14768 | PARTIAL | M | Forge — appearance class 3, native unset · C-XML / G-APP |
| the scorcher | 21348 | PARTIAL | M | Forge — appearance class 1, native unset · C-XML / G-APP |
| the chiller | 21350 | PARTIAL | M | Forge — appearance class 1, native unset · C-XML / G-APP |
| fireheart cuirass | 22518 | PARTIAL | M | Forge — appearance class 2, native unset · C-XML / G-APP |
| fireheart hauberk | 22519 | PARTIAL | M | Forge — appearance class 2, native unset · C-XML / G-APP |
| fireheart platemail | 22520 | PARTIAL | M | Forge — appearance class 2, native unset · C-XML / G-APP |
| earthheart cuirass | 22521 | PARTIAL | M | Forge — appearance class 2, native unset · C-XML / G-APP |
| earthheart hauberk | 22522 | PARTIAL | M | Forge — appearance class 2, native unset · C-XML / G-APP |
| earthheart platemail | 22523 | PARTIAL | M | Forge — appearance class 2, native unset · C-XML / G-APP |
| thunderheart cuirass | 22524 | PARTIAL | M | Forge — appearance class 2, native unset · C-XML / G-APP |
| thunderheart hauberk | 22525 | PARTIAL | M | Forge — appearance class 2, native unset · C-XML / G-APP |
| thunderheart platemail | 22526 | PARTIAL | M | Forge — appearance class 2, native unset · C-XML / G-APP |
| frostheart cuirass | 22527 | PARTIAL | M | Forge — appearance class 2, native unset · C-XML / G-APP |
| frostheart hauberk | 22528 | PARTIAL | M | Forge — appearance class 2, native unset · C-XML / G-APP |
| frostheart platemail | 22529 | PARTIAL | M | Forge — appearance class 2, native unset · C-XML / G-APP |
| firesoul tabard | 22530 | PARTIAL | M | Forge — appearance class 2, native unset · C-XML / G-APP |
| earthsoul tabard | 22531 | PARTIAL | M | Forge — appearance class 2, native unset · C-XML / G-APP |
| thundersoul tabard | 22532 | PARTIAL | M | Forge — appearance class 2, native unset · C-XML / G-APP |
| frostsoul tabard | 22533 | PARTIAL | M | Forge — appearance class 2, native unset · C-XML / G-APP |
| firemind raiment | 22534 | PARTIAL | M | Forge — appearance class 2, native unset · C-XML / G-APP |
| earthmind raiment | 22535 | PARTIAL | M | Forge — appearance class 2, native unset · C-XML / G-APP |
| thundermind raiment | 22536 | PARTIAL | M | Forge — appearance class 2, native unset · C-XML / G-APP |
| frostmind raiment | 22537 | PARTIAL | M | Forge — appearance class 2, native unset · C-XML / G-APP |
| tatty dragon scale legs | 24404 | PARTIAL | M | Forge — appearance class 1, native unset · C-XML / G-APP |
| rusty winged helmet | 24405 | PARTIAL | M | Forge — appearance class 1, native unset · C-XML / G-APP |
| swan feather cloak | 25779 | PARTIAL | M | Forge — appearance class 2, native unset · C-XML / G-APP |
| energy spike sword replica | 25960 | PARTIAL | M | Forge — appearance class 1, native unset · C-XML / G-APP |
| energy cleric mace replica | 25970 | PARTIAL | M | Forge — appearance class 1, native unset · C-XML / G-APP |
| energy war hammer replica | 25974 | PARTIAL | M | Forge — appearance class 1, native unset · C-XML / G-APP |
| hammer of destruction | 27454 | PARTIAL | M | Forge — appearance class 2, native unset · C-XML / G-APP |
| bow of destruction | 27455 | PARTIAL | M | Forge — appearance class 2, native unset · C-XML / G-APP |
| crossbow of destruction | 27456 | PARTIAL | M | Forge — appearance class 2, native unset · C-XML / G-APP |
| wand of destruction | 27457 | PARTIAL | M | Forge — appearance class 2, native unset · C-XML / G-APP |
| rod of destruction | 27458 | PARTIAL | M | Forge — appearance class 2, native unset · C-XML / G-APP |
| golden axe | 29286 | PARTIAL | M | Forge — appearance class 1, native unset · C-XML / G-APP |
| rending inferniarch bow | 49858 | PARTIAL | M | Forge — appearance class 4, native unset · C-XML / G-APP |
| draining inferniarch bow | 49859 | PARTIAL | M | Forge — appearance class 4, native unset · C-XML / G-APP |
| siphoning inferniarch bow | 49860 | PARTIAL | M | Forge — appearance class 4, native unset · C-XML / G-APP |
| rending inferniarch arbalest | 49861 | PARTIAL | M | Forge — appearance class 4, native unset · C-XML / G-APP |
| draining inferniarch arbalest | 49862 | PARTIAL | M | Forge — appearance class 4, native unset · C-XML / G-APP |
| siphoning inferniarch arbalest | 49863 | PARTIAL | M | Forge — appearance class 4, native unset · C-XML / G-APP |
| rending inferniarch wand | 49882 | PARTIAL | M | Forge — appearance class 4, native unset · C-XML / G-APP |
| draining inferniarch wand | 49883 | PARTIAL | M | Forge — appearance class 4, native unset · C-XML / G-APP |
| siphoning inferniarch wand | 49884 | PARTIAL | M | Forge — appearance class 4, native unset · C-XML / G-APP |
| rending inferniarch rod | 49885 | PARTIAL | M | Forge — appearance class 4, native unset · C-XML / G-APP |
| draining inferniarch rod | 49886 | PARTIAL | M | Forge — appearance class 4, native unset · C-XML / G-APP |
| siphoning inferniarch rod | 49887 | PARTIAL | M | Forge — appearance class 4, native unset · C-XML / G-APP |
| light jo staff | 50166 | PARTIAL | M | Forge — appearance class 1, native unset · C-XML / G-APP |
| nunchaku of destruction | 50168 | PARTIAL | M | Forge — appearance class 2, native unset · C-XML / G-APP |
| jo staff | 50171 | PARTIAL | M | Forge — appearance class 1, native unset · C-XML / G-APP |
| merudri nanbando | 50261 | PARTIAL | M | Forge — appearance class 2, native unset · C-XML / G-APP |
| leaf robe | 50277 | PARTIAL | M | Forge — appearance class 2, native unset · C-XML / G-APP |
| magma robe | 50278 | PARTIAL | M | Forge — appearance class 2, native unset · C-XML / G-APP |
| energy robe | 50279 | PARTIAL | M | Forge — appearance class 2, native unset · C-XML / G-APP |
| ice robe | 50280 | PARTIAL | M | Forge — appearance class 2, native unset · C-XML / G-APP |
| yalahari footwraps | 50289 | PARTIAL | M | Forge — appearance class 2, native unset · C-XML / G-APP |
| norcferatu skullguard | 51260 | PARTIAL | M | Forge — appearance class 4, native unset · C-XML / G-APP |
| norcferatu bonehood | 51261 | PARTIAL | M | Forge — appearance class 4, native unset · C-XML / G-APP |
| norcferatu tuskplate | 51262 | PARTIAL | M | Forge — appearance class 4, native unset · C-XML / G-APP |
| norcferatu bloodhide | 51263 | PARTIAL | M | Forge — appearance class 4, native unset · C-XML / G-APP |
| norcferatu bonecloak | 51264 | PARTIAL | M | Forge — appearance class 4, native unset · C-XML / G-APP |
| norcferatu thornwraps | 51265 | PARTIAL | M | Forge — appearance class 4, native unset · C-XML / G-APP |
| norcferatu bloodstrider | 51266 | PARTIAL | M | Forge — appearance class 4, native unset · C-XML / G-APP |
| norcferatu fleshguards | 51267 | PARTIAL | M | Forge — appearance class 4, native unset · C-XML / G-APP |
| norcferatu goretrampers | 51268 | PARTIAL | M | Forge — appearance class 4, native unset · C-XML / G-APP |
| norcferatu fangstompers | 51269 | PARTIAL | M | Forge — appearance class 4, native unset · C-XML / G-APP |
| spirit bind | 51294 | PARTIAL | M | Forge — appearance class 2, native unset · C-XML / G-APP |
| ink sword | 51666 | PARTIAL | M | Forge — appearance class 1, native unset · X-XML / G-APP |
| crypt spine | 52332 | PARTIAL | M | Forge — appearance class 4, native unset · X-XML / G-APP |
| crypt strike | 52335 | PARTIAL | M | Forge — appearance class 4, native unset · X-XML / G-APP |
| crypt bile | 52336 | PARTIAL | M | Forge — appearance class 4, native unset · X-XML / G-APP |
| crypt jaw | 52337 | PARTIAL | M | Forge — appearance class 4, native unset · X-XML / G-APP |
| moonsilver epee | 53207 | PARTIAL | M | Forge — appearance class 4, native unset · X-XML / G-APP |
| stellar moonsilver epee | 53208 | PARTIAL | M | Forge — appearance class 4, native unset · X-XML / G-APP |
| moonsilver claymore | 53209 | PARTIAL | M | Forge — appearance class 4, native unset · X-XML / G-APP |
| stellar moonsilver claymore | 53210 | PARTIAL | M | Forge — appearance class 4, native unset · X-XML / G-APP |
| moonsilver axe | 53211 | PARTIAL | M | Forge — appearance class 4, native unset · X-XML / G-APP |
| stellar moonsilver axe | 53212 | PARTIAL | M | Forge — appearance class 4, native unset · X-XML / G-APP |
| moonsilver chopper | 53213 | PARTIAL | M | Forge — appearance class 4, native unset · X-XML / G-APP |
| stellar moonsilver chopper | 53214 | PARTIAL | M | Forge — appearance class 4, native unset · X-XML / G-APP |
| moonsilver crusher | 53215 | PARTIAL | M | Forge — appearance class 4, native unset · X-XML / G-APP |
| stellar moonsilver crusher | 53216 | PARTIAL | M | Forge — appearance class 4, native unset · X-XML / G-APP |
| moonsilver mace | 53217 | PARTIAL | M | Forge — appearance class 4, native unset · X-XML / G-APP |
| stellar moonsilver mace | 53218 | PARTIAL | M | Forge — appearance class 4, native unset · X-XML / G-APP |
| moonsilver channeler | 53219 | PARTIAL | M | Forge — appearance class 4, native unset · X-XML / G-APP |
| stellar moonsilver channeler | 53220 | PARTIAL | M | Forge — appearance class 4, native unset · X-XML / G-APP |
| moonsilver sceptre | 53221 | PARTIAL | M | Forge — appearance class 4, native unset · X-XML / G-APP |
| stellar moonsilver sceptre | 53222 | PARTIAL | M | Forge — appearance class 4, native unset · X-XML / G-APP |
| moonsilver katar | 53223 | PARTIAL | M | Forge — appearance class 4, native unset · X-XML / G-APP |
| stellar moonsilver katar | 53224 | PARTIAL | M | Forge — appearance class 4, native unset · X-XML / G-APP |
| moonsilver bow | 53225 | PARTIAL | M | Forge — appearance class 4, native unset · X-XML / G-APP |
| stellar moonsilver bow | 53226 | PARTIAL | M | Forge — appearance class 4, native unset · X-XML / G-APP |
| moonsilver crossbow | 53227 | PARTIAL | M | Forge — appearance class 4, native unset · X-XML / G-APP |
| stellar moonsilver crossbow | 53228 | PARTIAL | M | Forge — appearance class 4, native unset · X-XML / G-APP |
| taiyaki ice cream | 48273 | PARTIAL | M | Use — Canary food registration has no native Food consumption row · C-XML |
| crystal pedestal | 9063 | PARTIAL | S | Transform — use target 9064 differs or is unset in native definition · C-XML |
| crystal pedestal | 9064 | PARTIAL | S | Transform — use target 9065 differs or is unset in native definition · C-XML |
| crystal pedestal | 9065 | PARTIAL | S | Transform — use target 9066 differs or is unset in native definition · C-XML |
| crystal pedestal | 9066 | PARTIAL | S | Transform — use target 9063 differs or is unset in native definition · C-XML |
| claw of &#x27;The Noxious Spawn&#x27; | 9393 | PARTIAL | S | Transform — equip target 9392 differs or is unset in native definition · C-XML |
| snow globe | 20311 | PARTIAL | S | Transform — equip target 20312 differs or is unset in native definition · C-XML |
| charged arboreal ring | 39186 | PARTIAL | S | Transform — equip target 39187 differs or is unset in native definition · C-XML |
| open door | 42629 | PARTIAL | S | Transform — use target 42627 differs or is unset in native definition · C-XML |
| closed door | 43953 | PARTIAL | S | Transform — use target 43955 differs or is unset in native definition · C-XML |
| open door | 43954 | PARTIAL | S | Transform — use target 43952 differs or is unset in native definition · C-XML |
| open door | 43955 | PARTIAL | S | Transform — use target 43953 differs or is unset in native definition · C-XML |
| ring of orange plasma | 50150 | PARTIAL | S | Transform — equip target 50151 differs or is unset in native definition · C-XML |
| collar of orange plasma | 50152 | PARTIAL | S | Transform — equip target 50153 differs or is unset in native definition · C-XML |
| scarab cheese | 169 | PARTIAL | S | Decay — reference 1800s, native duration unset<br>Decay — decay target 3120 differs or is unset in native definition · C-XML |
| ice cream cone | 229 | PARTIAL | S | Decay — reference 120s, native duration unset · C-XML |
| dead squirrel | 279 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead sea serpent | 956 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| energy field | 2122 | PARTIAL | S | Decay — reference 98s, native 100000ms · C-XML |
| pair of soft boots | 3549 | PARTIAL | S | Decay — decay target 6530 differs or is unset in native definition · C-XML |
| slain ghoul | 4036 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead lion | 4072 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead wolf | 4107 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead wolf | 4152 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead djinn | 4172 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead swamp troll | 4178 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead hyaena | 4202 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead gargoyle | 4205 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead gazer | 4232 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead elder bonelord | 4235 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead yeti | 4238 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead lizard sentinel | 4326 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead lizard snakecharmer | 4329 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead kongra | 4335 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead sibang | 4341 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead tiger | 4359 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead flamingo | 4368 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead dworc | 4374 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead dworc | 4377 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead bird | 4384 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead serpent spawn | 4390 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| lifeless nettle | 4392 | PARTIAL | S | Decay — reference 120s, native duration unset · C-XML |
| dead tortoise | 5629 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead seagull | 5729 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead toad | 5767 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead wyvern | 6304 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| slain hand of cursed fate | 6314 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead hellhound | 6334 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| remains of a spectre | 6350 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead husky | 7319 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead frost giant | 7333 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| ice cream cone | 7372 | PARTIAL | S | Decay — reference 120s, native duration unset · C-XML |
| ice cream cone | 7373 | PARTIAL | S | Decay — reference 120s, native duration unset · C-XML |
| ice cream cone | 7374 | PARTIAL | S | Decay — reference 120s, native duration unset · C-XML |
| ice cream cone | 7375 | PARTIAL | S | Decay — reference 120s, native duration unset · C-XML |
| ice cream cone | 7376 | PARTIAL | S | Decay — reference 120s, native duration unset · C-XML |
| dead wyrm | 8116 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| remains of a wisp | 8118 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| slain vampire bride | 8743 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| slain zombie | 8964 | PARTIAL | S | Decay — reference 600s, native duration unset · C-XML |
| dead young sea serpent | 8967 | PARTIAL | S | Decay — reference 600s, native duration unset · C-XML |
| dead hellspawn | 9012 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead gozzler | 9023 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead war golem | 9091 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead lizard legionnaire | 10358 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead lizard dragon priest | 10362 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead lizard chosen | 10370 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead eternal guardian | 10382 | PARTIAL | S | Decay — reference 500s, native duration unset · C-XML |
| dead wailing widow | 10396 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead insect swarm | 10403 | PARTIAL | S | Decay — reference 3s, native duration unset · C-XML |
| dead terramite | 10433 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead lancer beetle | 10461 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead stampor | 12327 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| remains of an iron servant | 12499 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| remains of a golden servant | 12502 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead shaburak lord | 12662 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead thornfire wolf | 12720 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead shaburak demon | 12827 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead shaburak prince | 12836 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead Jaul | 13796 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead Tanjis | 13804 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead lady bug | 13848 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead jellyfish | 13859 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead shark | 13863 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead spidris | 13872 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead kollos | 13940 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead swarmer | 13972 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead spitter | 13982 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead waspoid | 13986 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| flower pot | 14031 | PARTIAL | S | Decay — decay target 14030 differs or is unset in native definition · C-XML |
| dead stone devourer | 15867 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead weeper | 15909 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead lava golem | 15990 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead enslaved dwarf | 16065 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead ironblight | 16082 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead gnomevil | 16152 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead vulcongra | 16188 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead wiggler | 16192 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead water buffalo | 17424 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead emerald damselfly | 17435 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead swampling | 17625 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead feverish citizen | 18117 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead gang member | 18125 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead gladiator | 18129 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead grave robber | 18133 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead hunter | 18140 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead infernalist | 18148 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead lethal lissy | 18156 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead smuggler baron silvertoe | 18224 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead smuggler | 18228 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead valkyrie | 18244 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead warlock | 18248 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead wild warrior | 18252 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead witch | 18256 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead xenia | 18260 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead zarabustor | 18272 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead fernfang | 18284 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead hemming | 18288 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead yaga the crone | 18309 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead shadow pupil | 18939 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| slain vampire viscount | 18960 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead gravedigger | 18965 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead elder wyrm | 18969 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead forest fury | 19048 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead tarnished spirit | 19054 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead enraged soul | 19057 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead white shade | 19060 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead shock head | 20061 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead sight of surrender | 20147 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead silencer | 20154 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead gaz&#x27;haragoth | 20231 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead glooth anemone | 20991 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead worm priestess | 21102 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| remains of an glooth blob | 21109 | PARTIAL | S | Decay — reference 600s, native duration unset · C-XML |
| dead woodling | 21449 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead glooth bandit | 21886 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead glooth brigand | 21891 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead empowered glooth horror | 21909 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| remains of a tainted soul | 21979 | PARTIAL | S | Decay — reference 300s, native duration unset · C-XML |
| dead gloom wolf | 21986 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead vile grandmaster | 22025 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead ghost wolf | 22080 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| remains of feroxa | 22092 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| slain vexclaw | 22779 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| slain grimeleech | 22783 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| slain hellflayer | 22786 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead sparkion | 23391 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead Buster | 23556 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead electro elemental | 23563 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead lloyd | 24927 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead shaper matriarch | 25073 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead ice dragon | 25190 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| feathers of a dead swan maidenn | 25828 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead the sandking | 25863 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead fox | 27514 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead werefox | 27518 | PARTIAL | S | Decay — reference 300s, native duration unset · C-XML |
| dead stonerefiner | 27534 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead tunnel tyrant | 27552 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead Last Planegazer | 27610 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead The Baron From Below | 27630 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead The Count Of The Core | 27634 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead The Duke Of The Depths | 27638 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead shadowpelt | 27725 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| slain floating savant | 28595 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| slain librarian | 28611 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead true midnight asura | 28615 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead grand master oberon | 28623 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead thawing dragon lord | 28637 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead true dawnfire asura | 28666 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead true frost flower asura | 28670 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead grand commander soeren | 28729 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead grand canon dominus | 28734 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead guardian of tales | 28767 | PARTIAL | S | Decay — reference 300s, native duration unset · C-XML |
| dead icecold book | 28771 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| slain energetic book | 28775 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead squid warden | 28783 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead Blazing Rose | 28797 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead Lily of Night | 28805 | PARTIAL | S | Decay — reference 10s, native duration unset · C-XML |
| dead frost flower asura | 28809 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead falcon paladin | 28859 | PARTIAL | S | Decay — reference 300s, native duration unset · C-XML |
| slain energuardian of tales | 28871 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead faceless bane | 30010 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead thanatursus | 30066 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead spiky carnivor | 30096 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead insane siren | 30137 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead The Nightmare Beast | 30156 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead gazer spectre | 30164 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead lacewing moth | 30172 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead hibernal moth | 30176 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead gaffir | 31310 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead sphinx | 31383 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead lamassu | 31391 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead gryphon | 31395 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead young goanna | 31406 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead Urmahlullu The Weakened | 31410 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead ugly monster | 31548 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead Guard Captain Quaid | 31651 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead feral sphinx | 31655 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead earworm | 31659 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead pale worm | 32699 | PARTIAL | S | Decay — reference 50s, native duration unset · C-XML |
| dead wormling | 32730 | PARTIAL | S | Decay — reference 50s, native duration unset · C-XML |
| dead fear feaster | 32734 | PARTIAL | S | Decay — reference 50s, native duration unset · C-XML |
| dead unwelcome | 32738 | PARTIAL | S | Decay — reference 50s, native duration unset · C-XML |
| dead dread maiden | 32742 | PARTIAL | S | Decay — reference 50s, native duration unset · C-XML |
| dead lion knight | 33954 | PARTIAL | S | Decay — reference 600s, native duration unset · C-XML |
| dead usurper knight | 33974 | PARTIAL | S | Decay — reference 600s, native duration unset · C-XML |
| dead usurper archer | 33978 | PARTIAL | S | Decay — reference 600s, native duration unset · C-XML |
| dead usurper warlock | 34181 | PARTIAL | S | Decay — reference 600s, native duration unset · C-XML |
| dead werelioness | 34188 | PARTIAL | S | Decay — reference 600s, native duration unset · C-XML |
| dead werehyaena shaman | 34193 | PARTIAL | S | Decay — reference 600s, native duration unset · C-XML |
| dead white lion | 34247 | PARTIAL | S | Decay — reference 600s, native duration unset · C-XML |
| dead exotic cave spider | 35361 | PARTIAL | S | Decay — reference 300s, native duration unset · C-XML |
| dead exotic bat | 35687 | PARTIAL | S | Decay — reference 300s, native duration unset · C-XML |
| dead the abomination | 36609 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead lavaworm | 36676 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead tremendous tyrant | 36681 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead varnished diremaw | 36685 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead eyeless devourer | 36693 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead lavafungus | 36761 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead girtablilu warrior | 36797 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead brainstealer | 36840 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead hulking carnisylvan | 36878 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead venerable girtablilu | 36966 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead juvenile bashmu | 36970 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead jungle moa | 39205 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead two-headed turtle | 39209 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead sulphider | 39272 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead sulphur spouter | 39276 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead gore horn | 39280 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead emerald tortoise | 39288 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead undertaker | 39292 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead hulking prehemoth | 39300 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead stalking stalk | 39304 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead fungosaurus | 39308 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead headpecker | 39316 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead gorerilla | 39324 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead shrieking cry-stal | 39328 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead iks | 42050 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead iks | 42054 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead iks | 42058 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead iks | 42062 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead liodile | 42211 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead harpy | 42219 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead monster | 42249 | PARTIAL | S | Decay — reference 300s, native duration unset · C-XML |
| dead werecrocodile | 43751 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead feral werecrocodile | 43764 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead sopping carcass | 43829 | PARTIAL | S | Decay — reference 60s, native 5000ms · C-XML |
| dead sopping carcass | 43830 | PARTIAL | S | Decay — reference 300s, native 5000ms · C-XML |
| dead sopping carcass | 43831 | PARTIAL | S | Decay — reference 300s, native 5000ms · C-XML |
| dead sopping carcass | 43832 | PARTIAL | S | Decay — reference 10s, native 5000ms · C-XML |
| dead sopping corpus | 43833 | PARTIAL | S | Decay — reference 60s, native 5000ms · C-XML |
| dead sopping corpus | 43834 | PARTIAL | S | Decay — reference 300s, native 5000ms · C-XML |
| dead sopping corpus | 43835 | PARTIAL | S | Decay — reference 300s, native 5000ms · C-XML |
| dead sopping corpus | 43836 | PARTIAL | S | Decay — reference 10s, native 5000ms · C-XML |
| remains of bakragore | 44012 | PARTIAL | S | Decay — reference 60s, native 5000ms · C-XML |
| remains of bakragore | 44013 | PARTIAL | S | Decay — reference 60s, native 5000ms · C-XML |
| remains of bakragore | 44014 | PARTIAL | S | Decay — reference 60s, native 5000ms · C-XML |
| remains of murcion | 44015 | PARTIAL | S | Decay — reference 60s, native 5000ms · C-XML |
| remains of murcion | 44016 | PARTIAL | S | Decay — reference 60s, native 5000ms · C-XML |
| remains of murcion | 44017 | PARTIAL | S | Decay — reference 60s, native 5000ms · C-XML |
| remains of ichgahal | 44018 | PARTIAL | S | Decay — reference 60s, native 5000ms · C-XML |
| remains of ichgahal | 44019 | PARTIAL | S | Decay — reference 60s, native 5000ms · C-XML |
| remains of ichgahal | 44020 | PARTIAL | S | Decay — reference 60s, native 5000ms · C-XML |
| remains of vemiath | 44021 | PARTIAL | S | Decay — reference 60s, native 5000ms · C-XML |
| remains of vemiath | 44022 | PARTIAL | S | Decay — reference 60s, native 5000ms · C-XML |
| remains of vemiath | 44023 | PARTIAL | S | Decay — reference 60s, native 5000ms · C-XML |
| remains of chagorz | 44024 | PARTIAL | S | Decay — reference 60s, native 5000ms · C-XML |
| remains of chagorz | 44025 | PARTIAL | S | Decay — reference 60s, native 5000ms · C-XML |
| remains of chagorz | 44026 | PARTIAL | S | Decay — reference 60s, native 5000ms · C-XML |
| dead wardragon | 44659 | PARTIAL | S | Decay — reference 300s, native duration unset · C-XML |
| dead mitmah scout | 44666 | PARTIAL | S | Decay — reference 300s, native duration unset<br>Decay — decay target 44665 differs or is unset in native definition · C-XML |
| dead mitmah scout | 44667 | PARTIAL | S | Decay — reference 10s, native duration unset<br>Decay — decay target 44666 differs or is unset in native definition · C-XML |
| dead mitmah seer | 44670 | PARTIAL | S | Decay — reference 300s, native duration unset<br>Decay — decay target 44669 differs or is unset in native definition · C-XML |
| dead mitmah seer | 44671 | PARTIAL | S | Decay — reference 10s, native duration unset<br>Decay — decay target 44670 differs or is unset in native definition · C-XML |
| dead bulltaur brute | 44709 | PARTIAL | S | Decay — reference 300s, native duration unset<br>Decay — decay target 44708 differs or is unset in native definition · C-XML |
| dead bulltaur alchemist | 44713 | PARTIAL | S | Decay — reference 300s, native duration unset<br>Decay — decay target 44712 differs or is unset in native definition · C-XML |
| dead bulltaur forgepriest | 44717 | PARTIAL | S | Decay — reference 300s, native duration unset<br>Decay — decay target 44716 differs or is unset in native definition · C-XML |
| dead gingerbread man | 48261 | PARTIAL | S | Decay — reference 5s, native duration unset · C-XML |
| dead candy horror | 48267 | PARTIAL | S | Decay — reference 5s, native duration unset<br>Decay — decay target 48296 differs or is unset in native definition · C-XML |
| dead candy horror | 48268 | PARTIAL | S | Decay — reference 5s, native duration unset<br>Decay — decay target 48297 differs or is unset in native definition · C-XML |
| dead quara looter | 48274 | PARTIAL | S | Decay — reference 60s, native 5000ms · C-XML |
| dead quara looter | 48275 | PARTIAL | S | Decay — reference 300s, native 5000ms · C-XML |
| dead quara looter | 48276 | PARTIAL | S | Decay — reference 300s, native 5000ms · C-XML |
| dead quara looter | 48277 | PARTIAL | S | Decay — reference 300s, native duration unset<br>Decay — decay target 48276 differs or is unset in native definition · C-XML |
| dead sugar cube | 48360 | PARTIAL | S | Decay — reference 5s, native duration unset · C-XML |
| dead sugar cube worker | 48376 | PARTIAL | S | Decay — reference 5s, native duration unset · C-XML |
| dead quara plunderer | 48386 | PARTIAL | S | Decay — reference 60s, native 5000ms · C-XML |
| dead quara plunderer | 48387 | PARTIAL | S | Decay — reference 300s, native 5000ms · C-XML |
| dead quara plunderer | 48388 | PARTIAL | S | Decay — reference 300s, native 5000ms · C-XML |
| dead quara plunderer | 48389 | PARTIAL | S | Decay — reference 300s, native duration unset<br>Decay — decay target 48388 differs or is unset in native definition · C-XML |
| dead quara raider | 48390 | PARTIAL | S | Decay — reference 60s, native 5000ms · C-XML |
| dead quara raider | 48391 | PARTIAL | S | Decay — reference 300s, native 5000ms · C-XML |
| dead quara raider | 48392 | PARTIAL | S | Decay — reference 300s, native 5000ms · C-XML |
| dead quara raider | 48393 | PARTIAL | S | Decay — reference 300s, native duration unset<br>Decay — decay target 48392 differs or is unset in native definition · C-XML |
| dead rootthing nutshell | 48396 | PARTIAL | S | Decay — reference 300s, native duration unset<br>Decay — decay target 48395 differs or is unset in native definition · C-XML |
| dead rootthing amber shaper | 48401 | PARTIAL | S | Decay — reference 300s, native duration unset<br>Decay — decay target 48400 differs or is unset in native definition · C-XML |
| dead rootthing bug tracker | 48405 | PARTIAL | S | Decay — reference 300s, native duration unset<br>Decay — decay target 48404 differs or is unset in native definition · C-XML |
| dead rootthing bug tracker | 48406 | PARTIAL | S | Decay — reference 300s, native duration unset<br>Decay — decay target 48405 differs or is unset in native definition · C-XML |
| dead spellreaper inferniarch | 49987 | PARTIAL | S | Decay — reference 60s, native duration unset · X-XML |
| dead hellhunter inferniarch | 49991 | PARTIAL | S | Decay — reference 60s, native duration unset · X-XML |
| dead sineater inferniarch | 49999 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| dead gorger inferniarch | 50007 | PARTIAL | S | Decay — reference 60s, native duration unset · C-XML |
| remains of arbaziloth | 50028 | PARTIAL | S | Decay — reference 300s, native 60000ms · C-XML |
| remains of arbaziloth | 50029 | PARTIAL | S | Decay — reference 300s, native 60000ms · C-XML |
| charged ethereal ring | 50148 | PARTIAL | S | Decay — decay target 39182 differs or is unset in native definition · C-XML |
| slain dworc shadowstalker | 51542 | PARTIAL | S | Decay — reference 60s, native duration unset · X-XML |
| slain varg | 51548 | PARTIAL | S | Decay — reference 60s, native duration unset · X-XML |
| slain headwalker | 51549 | PARTIAL | S | Decay — reference 60s, native duration unset · X-XML |
| slain shell drake | 51553 | PARTIAL | S | Decay — reference 60s, native duration unset · X-XML |
| slain lion hydra | 51561 | PARTIAL | S | Decay — reference 60s, native duration unset · X-XML |
| slain vladrukh | 51569 | PARTIAL | S | Decay — reference 60s, native duration unset · X-XML |
| slain gloom maw | 51587 | PARTIAL | S | Decay — reference 60s, native duration unset · X-XML |
| slain vampiric maessencew | 51592 | PARTIAL | S | Decay — reference 60s, native duration unset · X-XML |
| dead the corruptor | 52113 | PARTIAL | S | Decay — reference 600s, native duration unset<br>Decay — decay target 52114 differs or is unset in native definition · X-XML |
| dead the corruptor | 52114 | PARTIAL | S | Decay — reference 600s, native duration unset<br>Decay — decay target 52115 differs or is unset in native definition · X-XML |
| dead the corruptor | 52115 | PARTIAL | S | Decay — reference 10s, native duration unset<br>Decay — decay target 52116 differs or is unset in native definition · X-XML |
| dead the corruptor | 52116 | PARTIAL | S | Decay — reference 600s, native duration unset · X-XML |
| dead haunted hunter | 52568 | PARTIAL | S | Decay — reference 300s, native duration unset · X-XML |
| dead stag | 52838 | PARTIAL | S | Decay — reference 300s, native duration unset · X-XML |
| dead imperial | 52842 | PARTIAL | S | Decay — reference 300s, native duration unset · X-XML |
| dead lizard henchman | 53078 | PARTIAL | S | Decay — reference 600s, native duration unset · X-XML |
| dead lizard magician | 53082 | PARTIAL | S | Decay — reference 600s, native duration unset · X-XML |
| dead lizard swordmaster | 53086 | PARTIAL | S | Decay — reference 600s, native duration unset · X-XML |
| dead lizard commander | 53090 | PARTIAL | S | Decay — reference 600s, native duration unset · X-XML |
| dead lizard executioner | 53094 | PARTIAL | S | Decay — reference 600s, native duration unset · X-XML |
| dead herald of fire | 53108 | PARTIAL | S | Decay — reference 900s, native duration unset · X-XML |
| dead infernoid hound | 53122 | PARTIAL | S | Decay — reference 600s, native duration unset · X-XML |
| dead infernoid spiritual | 53128 | PARTIAL | S | Decay — reference 600s, native duration unset · X-XML |
| dead infernoid blob | 53132 | PARTIAL | S | Decay — reference 600s, native duration unset · X-XML |
| dead jaracal | 54389 | PARTIAL | S | Decay — reference 60s, native duration unset · X-XML |
| dead winged jaracal | 54650 | PARTIAL | S | Decay — reference 60s, native duration unset · X-XML |
| dead true feverbloom asura | 54669 | PARTIAL | S | Decay — reference 60s, native duration unset · X-XML |
| dead the moonsnow magnolia | 54673 | PARTIAL | S | Decay — reference 60s, native duration unset · X-XML |
| hole | 594 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| hole | 609 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| hole | 615 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| hole | 868 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| poison gas | 2127 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| pool | 2886 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| pool | 2887 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| wheat | 3651 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| wheat | 3652 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| jungle grass | 3695 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| blueberry bush | 3700 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| jungle grass | 3701 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| dead rotworm | 4266 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| dead rotworm | 4267 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| dead bear | 4291 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| dead bear | 4292 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| dead bear | 4293 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| dead cyclops | 4299 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| dead cyclops | 4300 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| sugar cane | 5462 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| burning sugar cane | 5464 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| sugar cane | 5470 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| ice hole | 7237 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| ashes | 7349 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| dead Glitterscale | 11589 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| harvested ice flower | 13843 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · X-XML |
| freshly cut venorean spice | 17151 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| growing venorean spice | 17152 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| smashed trunk | 17678 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| baby dragon | 23443 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| dog house | 23697 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| dog house | 23703 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| dog house | 23709 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| lit skull lamp | 24436 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| spider in a terrarium | 26079 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| spider in a terrarium | 26080 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| terrarium | 26169 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| terrarium | 26170 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| demon | 26175 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| demon | 26176 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| demon | 26179 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| demon | 26180 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| alchemistic scales | 27685 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| alchemistic scales | 27686 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| baby rotworm | 28691 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| baby rotworm | 28693 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| fennec | 28695 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| jousting eagle baby | 31463 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| cerberus champion puppy | 31465 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| baby hedgehog | 31680 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| baby hedgehog | 31682 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| baby unicorn | 31704 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| baby seal | 32789 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| baby polar bear | 32791 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| baby polar bear | 32793 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| guzzlemaw grub | 32910 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| baby vulcongra | 32911 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| baby brain squid | 32912 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| bat | 33041 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| bat | 33042 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| heart lamp | 33047 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| heart lamp | 33048 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| heart lamp | 33049 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| blood of cloak of Terror | 33854 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| dead weeping soul | 33876 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| dead aspect of power | 33949 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| necromantic remains | 33984 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| blood of cloak of Terror | 34006 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| blood of cloak of Terror | 34007 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| baby bonelord | 34027 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| baby bonelord | 34028 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| baby bonelord | 34029 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| baby elephant | 35154 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| portable aqueduct | 35949 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| portable aqueduct | 35950 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| portable aqueduct | 35951 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| portable aqueduct | 35952 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| portable aqueduct | 35969 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| portable aqueduct | 35970 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| portable aqueduct | 35971 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| portable aqueduct | 35972 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| demon baller | 36649 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| demon baller | 36650 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| demon baller | 36651 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| demon baller | 36652 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| falcon pet | 36751 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| falcon pet | 36752 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| falcon pet | 36753 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| megasylvan plant | 36960 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| dragon plant | 37022 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| sculpture of a fox | 37813 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| sculpture of a fox | 37814 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| knightly guard | 39509 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| knightly guard | 39510 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| water nymph | 39806 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| water nymph | 39808 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| water nymph | 39809 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| djinn lamp | 42364 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| djinn lamp | 42366 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · C-XML |
| spore tracks | 43294 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · X-XML |
| volatile funghi | 43295 | PARTIAL | S | Ground decay — ordinary ground deadline coverage excluded by X05; specific world events may own their own timers · X-XML |

## 15.32 named additions without a complete numeric source

These BR release-page entries are outside the numeric table. Their names and event uses are independently checkable. A name match is only a lead when generic names also occur in older data. The reported status applies to the 15.32 event-specific identity and gameplay.

| Item or object | Status | Size | Evidence and reference |
| --- | --- | --- | --- |
| Cursed Coin | DATA-ONLY | M | Older exact-name candidate IDs 53423. Event-specific binding unverified. [Extra Slot](https://www.tibiawiki.com.br/wiki/Cursed_Coin) |
| Mariner&#x27;s Anchor | DATA-ONLY | M | Older exact-name candidate IDs 53288. Event-specific binding unverified. [Extra Slot](https://www.tibiawiki.com.br/wiki/Mariner%27s_Anchor) |
| Blue Worm-away | DATA-ONLY | M | Older exact-name candidate IDs 52997. Event-specific binding unverified. [Itens de Quest](https://www.tibiawiki.com.br/wiki/Blue_Worm-away) |
| Bucket Full of Water | DATA-ONLY | M | Older exact-name candidate IDs 39243, 52992. Event-specific binding unverified. [Itens de Quest](https://www.tibiawiki.com.br/wiki/Bucket_Full_of_Water) |
| Empty Bucket (The Great Expedition) | MISSING | M | No exact-name item or event binding found. [Itens de Quest](https://www.tibiawiki.com.br/wiki/Empty_Bucket_%28The_Great_Expedition%29) |
| Green Worm-away | DATA-ONLY | M | Older exact-name candidate IDs 52996. Event-specific binding unverified. [Itens de Quest](https://www.tibiawiki.com.br/wiki/Green_Worm-away) |
| Mole Hammer | DATA-ONLY | M | Older exact-name candidate IDs 52987. Event-specific binding unverified. [Itens de Quest](https://www.tibiawiki.com.br/wiki/Mole_Hammer) |
| Red Worm-away | DATA-ONLY | M | Older exact-name candidate IDs 52998. Event-specific binding unverified. [Itens de Quest](https://www.tibiawiki.com.br/wiki/Red_Worm-away) |
| Yellow Worm-away | DATA-ONLY | M | Older exact-name candidate IDs 52999. Event-specific binding unverified. [Itens de Quest](https://www.tibiawiki.com.br/wiki/Yellow_Worm-away) |
| Blue Rubber Duck | DATA-ONLY | S | Older exact-name candidate IDs 53177. Event-specific binding unverified. [Outros Itens](https://www.tibiawiki.com.br/wiki/Blue_Rubber_Duck) |
| Captain&#x27;s Hat | DATA-ONLY | S | Older exact-name candidate IDs 53191. Event-specific binding unverified. [Outros Itens](https://www.tibiawiki.com.br/wiki/Captain%27s_Hat) |
| Captain&#x27;s Sabre | DATA-ONLY | S | Older exact-name candidate IDs 53190. Event-specific binding unverified. [Outros Itens](https://www.tibiawiki.com.br/wiki/Captain%27s_Sabre) |
| Dark Rubber Duck | DATA-ONLY | S | Older exact-name candidate IDs 53184. Event-specific binding unverified. [Outros Itens](https://www.tibiawiki.com.br/wiki/Dark_Rubber_Duck) |
| Demon Rubber Duck | DATA-ONLY | S | Older exact-name candidate IDs 53186. Event-specific binding unverified. [Outros Itens](https://www.tibiawiki.com.br/wiki/Demon_Rubber_Duck) |
| Dragon Rubber Duck | DATA-ONLY | S | Older exact-name candidate IDs 53189. Event-specific binding unverified. [Outros Itens](https://www.tibiawiki.com.br/wiki/Dragon_Rubber_Duck) |
| Ferumbras Rubber Duck | DATA-ONLY | S | Older exact-name candidate IDs 53182. Event-specific binding unverified. [Outros Itens](https://www.tibiawiki.com.br/wiki/Ferumbras_Rubber_Duck) |
| Frozen Rubber Duck | DATA-ONLY | S | Older exact-name candidate IDs 53188. Event-specific binding unverified. [Outros Itens](https://www.tibiawiki.com.br/wiki/Frozen_Rubber_Duck) |
| Green Rubber Duck | DATA-ONLY | S | Older exact-name candidate IDs 53176. Event-specific binding unverified. [Outros Itens](https://www.tibiawiki.com.br/wiki/Green_Rubber_Duck) |
| Mariner&#x27;s Fishing Rod | DATA-ONLY | S | Older exact-name candidate IDs 53287. Event-specific binding unverified. [Outros Itens](https://www.tibiawiki.com.br/wiki/Mariner%27s_Fishing_Rod) |
| Mermaid Rubber Duck | DATA-ONLY | S | Older exact-name candidate IDs 53181. Event-specific binding unverified. [Outros Itens](https://www.tibiawiki.com.br/wiki/Mermaid_Rubber_Duck) |
| Orc Rubber Duck | DATA-ONLY | S | Older exact-name candidate IDs 53185. Event-specific binding unverified. [Outros Itens](https://www.tibiawiki.com.br/wiki/Orc_Rubber_Duck) |
| Pirate Rubber Duck | DATA-ONLY | S | Older exact-name candidate IDs 53187. Event-specific binding unverified. [Outros Itens](https://www.tibiawiki.com.br/wiki/Pirate_Rubber_Duck) |
| Purple Rubber Duck | DATA-ONLY | S | Older exact-name candidate IDs 53178. Event-specific binding unverified. [Outros Itens](https://www.tibiawiki.com.br/wiki/Purple_Rubber_Duck) |
| Red Rubber Duck | DATA-ONLY | S | Older exact-name candidate IDs 53175. Event-specific binding unverified. [Outros Itens](https://www.tibiawiki.com.br/wiki/Red_Rubber_Duck) |
| Royal Rubber Duck | DATA-ONLY | S | Older exact-name candidate IDs 53179. Event-specific binding unverified. [Outros Itens](https://www.tibiawiki.com.br/wiki/Royal_Rubber_Duck) |
| Undead Rubber Duck | DATA-ONLY | S | Older exact-name candidate IDs 53180. Event-specific binding unverified. [Outros Itens](https://www.tibiawiki.com.br/wiki/Undead_Rubber_Duck) |
| Warrior Rubber Duck | DATA-ONLY | S | Older exact-name candidate IDs 53183. Event-specific binding unverified. [Outros Itens](https://www.tibiawiki.com.br/wiki/Warrior_Rubber_Duck) |
| Yellow Rubber Duck | DATA-ONLY | S | Older exact-name candidate IDs 53174. Event-specific binding unverified. [Outros Itens](https://www.tibiawiki.com.br/wiki/Yellow_Rubber_Duck) |
| Sailor&#x27;s Backpack | DATA-ONLY | M | Older exact-name candidate IDs 53192. Event-specific binding unverified. [Recipientes](https://www.tibiawiki.com.br/wiki/Sailor%27s_Backpack) |
| Ashes (The Great Expedition) | MISSING | S | No exact-name item or event binding found. [Novos Objetos](https://www.tibiawiki.com.br/wiki/Ashes_%28The_Great_Expedition%29) |
| Burning Fire | MISSING | S | No exact-name item or event binding found. [Novos Objetos](https://www.tibiawiki.com.br/wiki/Burning_Fire) |
| Cabinet (The Great Expedition) | MISSING | S | No exact-name item or event binding found. [Novos Objetos](https://www.tibiawiki.com.br/wiki/Cabinet_%28The_Great_Expedition%29) |
| Crackling Glooth Energizer | MISSING | S | No exact-name item or event binding found. [Novos Objetos](https://www.tibiawiki.com.br/wiki/Crackling_Glooth_Energizer) |
| Dragon Figurehead | MISSING | S | No exact-name item or event binding found. [Novos Objetos](https://www.tibiawiki.com.br/wiki/Dragon_Figurehead) |
| Glowing Ashes | MISSING | S | No exact-name item or event binding found. [Novos Objetos](https://www.tibiawiki.com.br/wiki/Glowing_Ashes) |
| Heroine Figurehead | MISSING | S | No exact-name item or event binding found. [Novos Objetos](https://www.tibiawiki.com.br/wiki/Heroine_Figurehead) |
| Hoist Platform | MISSING | S | No exact-name item or event binding found. [Novos Objetos](https://www.tibiawiki.com.br/wiki/Hoist_Platform) |
| Lion Figurehead | MISSING | S | No exact-name item or event binding found. [Novos Objetos](https://www.tibiawiki.com.br/wiki/Lion_Figurehead) |
| Load | MISSING | S | No exact-name item or event binding found. [Novos Objetos](https://www.tibiawiki.com.br/wiki/Load) |
| Mole Hole | MISSING | S | No exact-name item or event binding found. [Novos Objetos](https://www.tibiawiki.com.br/wiki/Mole_Hole) |
| Noble Bath Tub Kit | DATA-ONLY | S | Older exact-name candidate IDs 54755. Event-specific binding unverified. [Novos Objetos](https://www.tibiawiki.com.br/wiki/Noble_Bath_Tub_Kit) |
| Power-Hungry Ship-Generator | MISSING | S | No exact-name item or event binding found. [Novos Objetos](https://www.tibiawiki.com.br/wiki/Power-Hungry_Ship-Generator) |
| Sail Variant Blood | MISSING | S | No exact-name item or event binding found. [Novos Objetos](https://www.tibiawiki.com.br/wiki/Sail_Variant_Blood) |
| Sail Variant Emerald | MISSING | S | No exact-name item or event binding found. [Novos Objetos](https://www.tibiawiki.com.br/wiki/Sail_Variant_Emerald) |
| Sail Variant Regal | MISSING | S | No exact-name item or event binding found. [Novos Objetos](https://www.tibiawiki.com.br/wiki/Sail_Variant_Regal) |
| Thick Rope | MISSING | S | No exact-name item or event binding found. [Novos Objetos](https://www.tibiawiki.com.br/wiki/Thick_Rope) |
| Throwing Target | MISSING | S | No exact-name item or event binding found. [Novos Objetos](https://www.tibiawiki.com.br/wiki/Throwing_Target) |
| Winch | DATA-ONLY | S | Older exact-name candidate IDs 17940–17941, 17943–17945. Event-specific binding unverified. [Novos Objetos](https://www.tibiawiki.com.br/wiki/Winch) |
| Wooden Fence | MISSING | S | No exact-name item or event binding found. [Novos Objetos](https://www.tibiawiki.com.br/wiki/Wooden_Fence) |

## Data-only object IDs

These are appearance IDs without a qualifying item admission in the compared data. A range is inclusive and lists only IDs that share the displayed name or have no supplied name. Rows for multiple variants reuse the donor label. For named items use the first available name in G-APP, C-XML or X-XML. For unnamed entries use the appearance source and numeric ID.

| Name and ID(s) | Status | Size | Reference or expected behavior |
| --- | --- | --- | --- |
| energetic backpack · 23525 | DATA-ONLY | M | C-XML · Equipment or consumable |
| filthy bunnyslippers · 24409 | DATA-ONLY | M | C-XML · Equipment or consumable |
| genesis serenity armor · 51295 | DATA-ONLY | M | C-XML · Equipment or consumable |
| headache pill · 9537 | DATA-ONLY | M | C-XML · Equipment or consumable |
| lilypad backpack · 39754 | DATA-ONLY | M | C-XML · Equipment or consumable |
| ornate carving bow · 26064 | DATA-ONLY | M | C-XML · Equipment or consumable |
| ornate carving crossbow · 26067 | DATA-ONLY | M | C-XML · Equipment or consumable |
| ornate carving rod · 26073 | DATA-ONLY | M | C-XML · Equipment or consumable |
| ornate carving wand · 26070 | DATA-ONLY | M | C-XML · Equipment or consumable |
| ornate mayhem bow · 26003 | DATA-ONLY | M | C-XML · Equipment or consumable |
| ornate mayhem crossbow · 26006 | DATA-ONLY | M | C-XML · Equipment or consumable |
| ornate mayhem rod · 26012 | DATA-ONLY | M | C-XML · Equipment or consumable |
| ornate mayhem wand · 26009 | DATA-ONLY | M | C-XML · Equipment or consumable |
| ornate remedy bow · 26034 | DATA-ONLY | M | C-XML · Equipment or consumable |
| ornate remedy crossbow · 26037 | DATA-ONLY | M | C-XML · Equipment or consumable |
| ornate remedy rod · 26043 | DATA-ONLY | M | C-XML · Equipment or consumable |
| ornate remedy wand · 26040 | DATA-ONLY | M | C-XML · Equipment or consumable |
| plain carving bow · 26062 | DATA-ONLY | M | C-XML · Equipment or consumable |
| plain carving crossbow · 26065 | DATA-ONLY | M | C-XML · Equipment or consumable |
| plain carving rod · 26071 | DATA-ONLY | M | C-XML · Equipment or consumable |
| plain carving wand · 26068 | DATA-ONLY | M | C-XML · Equipment or consumable |
| plain mayhem bow · 26001 | DATA-ONLY | M | C-XML · Equipment or consumable |
| plain mayhem crossbow · 26004 | DATA-ONLY | M | C-XML · Equipment or consumable |
| plain mayhem rod · 26010 | DATA-ONLY | M | C-XML · Equipment or consumable |
| plain mayhem wand · 26007 | DATA-ONLY | M | C-XML · Equipment or consumable |
| plain remedy bow · 26032 | DATA-ONLY | M | C-XML · Equipment or consumable |
| plain remedy crossbow · 26035 | DATA-ONLY | M | C-XML · Equipment or consumable |
| plain remedy rod · 26041 | DATA-ONLY | M | C-XML · Equipment or consumable |
| plain remedy wand · 26038 | DATA-ONLY | M | C-XML · Equipment or consumable |
| stale mushroom beer · 15795 | DATA-ONLY | M | C-XML · Equipment or consumable |
| transcendent bo · 51308 | DATA-ONLY | M | C-XML · Equipment or consumable |
| transcendent footwraps · 51307 | DATA-ONLY | M | C-XML · Equipment or consumable |
| transcendent headband · 51304 | DATA-ONLY | M | C-XML · Equipment or consumable |
| transcendent robe · 51305 | DATA-ONLY | M | C-XML · Equipment or consumable |
| valuable carving bow · 26063 | DATA-ONLY | M | C-XML · Equipment or consumable |
| valuable carving crossbow · 26066 | DATA-ONLY | M | C-XML · Equipment or consumable |
| valuable carving rod · 26072 | DATA-ONLY | M | C-XML · Equipment or consumable |
| valuable carving wand · 26069 | DATA-ONLY | M | C-XML · Equipment or consumable |
| valuable mayhem bow · 26002 | DATA-ONLY | M | C-XML · Equipment or consumable |
| valuable mayhem crossbow · 26005 | DATA-ONLY | M | C-XML · Equipment or consumable |
| valuable mayhem rod · 26011 | DATA-ONLY | M | C-XML · Equipment or consumable |
| valuable mayhem wand · 26008 | DATA-ONLY | M | C-XML · Equipment or consumable |
| valuable remedy bow · 26033 | DATA-ONLY | M | C-XML · Equipment or consumable |
| valuable remedy crossbow · 26036 | DATA-ONLY | M | C-XML · Equipment or consumable |
| valuable remedy rod · 26042 | DATA-ONLY | M | C-XML · Equipment or consumable |
| valuable remedy wand · 26039 | DATA-ONLY | M | C-XML · Equipment or consumable |
| 200 Theons · 37712 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| 50 Theons · 37710 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| 7197 Theons · 37711 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| acid resistant fishing rod · 29950 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| active probing device · 21210–21211 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| addled egg · 32022–32025, 32031–32035 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| airtight cloth · 21870 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| all knowing sausages · 32014–32019, 32064 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| amazon disguise kit · 397 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| ancient dream · 20047 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| ancient map · 22705 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| animal cure · 8819 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| animal fetish · 9236 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| astral shaper rune · 24960 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| asuri talisman · 38844 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| baby rotworm · 10026 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| ballistic boulder · 35336 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| bell · 15832 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| blessed acorn · 26074 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| blood crystal · 8225, 8453 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| blood vial · 19100–19102 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| blue ectoplasm · 30203 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| blue marble · 33303 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| blue pollen · 21089 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| blurred transcript · 24873 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| bone flute · 22254 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| bony rod · 28708 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| branch · 3684, 6176, 6189–6190, 6430–6431, 7752, 7772, 7959, 7961–7963, 10803–10804, 11786–11788, 12653–12654 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| bread crust · 32030 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| broken opticording sphere · 23573 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| broken rotten crystal · 43793, 43795, 43797, 43799, 43801 | DATA-ONLY | M | X-XML · Quest, taming or transform |
| bronze prison key · 20272 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| calibrated indicator gauge · 21757 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| carrying device · 9698 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| chaos matter · 9157 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| chargeable compass · 29291 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| charged flame · 39230, 39232 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| charged ghost charm · 8827 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| chopped lion mane petals · 34077 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| cigar · 141 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| claw of &#x27;The Noxious Spawn&#x27; · 9392, 9394, 9397 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| closed door · 42624–42627, 43952 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| collar of blue plasma · 23526 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| collar of green plasma · 23527 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| collar of orange plasma · 50153 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| collar of red plasma · 23528 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| colourful water lily · 39548 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| complete opticording sphere · 23572 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| conch shell horn · 43863 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| cool gloothy mixture · 21216 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| copper prison key · 20271 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| copper valve · 21758, 21792 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| crimson crest mushroom · 21768, 21806 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| crimson nightshade blossoms · 27465 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| damaged logbook · 6124 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| dark sun catcher · 25733 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| dead holy bog frog · 22693 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| decorative blue sheet · 32103 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| decorative green sheet · 32105 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| decorative red sheet · 32104 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| delicate pan · 20048 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| diapason · 12547 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| dragon egg shells · 22659 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| dream catcher · 29276 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| dream nebuliser · 20049 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| dream sand · 20030 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| dream talisman · 30132 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| easily inflammable sulphur · 124 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| easter egg · 37167 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| Eclesius&#x27; sandals · 9131 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| elemental crystal · 9251 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| emergency kit · 12128 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| empty birdcage · 23812 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| empty cask · 33917 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| empty jug · 7243 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| empty receptacle · 19108 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| empty starlight vial · 25731 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| empty storage flask · 19085 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| enchanted werewolf helmet · 22088, 22113–22116, 50191 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| energy net · 9150 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| exploding cookie · 130 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| exultant ritual figurine · 28536 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| fake dwarven beard · 170 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| festival cake · 37168 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| filled carrying device · 9699 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| filled cup · 20210 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| filled glooth converter · 21767 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| filled receptacle · 19109 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| fine sulphur · 7247 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| fine vase · 228 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| firecatcher urn · 19107 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| firewood · 36721–36722 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| fish tail · 11542 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| flaccid salad · 32028 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| fleshy bone · 12674 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| food matrix crystal · 8829 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| four-leaf clover · 14143 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| frayed snake maw · 31619 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| frayed veldt flowers · 31618 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| frayed wild desert rose · 31620 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| frostbite herb · 7248, 7261 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| frozen carrot · 30193 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| full gas bag · 21881 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| full storage flask · 19086 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| fungus powder · 21837 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| gas bag · 21880 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| gemmed lamp · 3263 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| ghost charm · 8822–8825, 8858–8859 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| ghost duster · 12123 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| ghost residue · 8826 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| giant screwdriver · 9148 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| glass tube · 21766 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| gleaming starlight vial · 25732 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| glittering yarn · 32587 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| glooth converter · 21761 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| glooth farina · 21841 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| glooth plasma · 21840 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| glooth potion · 21154 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| glooth vinegar · 21872 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| gnomish extraction crystal · 15696 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| gnomish pesticides · 27498 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| gnomish resonance crystal · 15697 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| gold dust · 27446 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| gold nuggets · 27444 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| golden fir cone · 12550 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| golden marble · 33309 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| golden prison key · 20273 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| golden quartz powder · 22708 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| golem disassembler · 9235 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| green crystal · 29288 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| green ectoplasm · 30204 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| green energy ball · 27867 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| green marble · 33304 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| green power core · 9156 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| greenish flintstone · 35337 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| grey-blue powder · 22660 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| hastily scribbled note · 27370 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| heated worm punisher · 9201 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| heavy crystal fragment · 27509 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| heavy stone · 12724–12725 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| heavy stone hammer · 22318–22319, 22681 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| helmet of the deep · 11585 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| hot firecatcher urn · 19149 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| hyaena trap · 22662 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| incense · 49912–49915 | DATA-ONLY | M | X-XML · Quest, taming or transform |
| inert astral shaper rune · 25059 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| ivory lyre · 31447 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| ivory mask · 31371 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| lace-trimmed handkerchief · 35495 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| lampion · 50321–50322 | DATA-ONLY | M | X-XML · Quest, taming or transform |
| large hallowed bone · 19088 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| large pliers · 22322–22323, 22680 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| large yellowed bone · 19091 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| leech · 17858 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| lit lightsphere · 24930 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| lit moon mirror · 25730 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| lit wall lamp · 2908, 2910, 2937, 2939, 2945, 2947, 38530, 38532, 38534, 38536, 38624, 38626 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| little pig · 15828, 15833 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| lonely crystal · 15803–15808 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| loupe · 25306 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| love potion · 9173 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| luminescent crystal · 32538, 32567 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| machine crate · 9390 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| magical cage key · 9113 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| magical measurement device · 4049 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| magical music notes · 25782 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| magical paint · 29994 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| magical torch · 9042 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| magical water orb · 35376 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| mago mechanic core · 9249 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| marked crate · 11540 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| meaty vortex · 12230 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| melting horn · 20355 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| memory crystal · 7281 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| milk tooth · 25303 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| milking fork · 21877 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| minotaur skull · 29988 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| mirror mask · 31372 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| mono detector · 21192 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| moon mirror · 25975 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| mummy disguise · 144 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| mushroom spores · 7251 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| music box · 12046 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| mysterious metal egg · 19065, 22739 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| mystery box · 26186 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| nail case · 19136 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| necrometer · 21124 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| net · 31489 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| nightshade distillate · 27461 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| occupied birdcage · 23813 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| ogre beer · 22710 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| ogre rune stone · 22670–22674 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| old fanfare · 33320 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| old lock · 29992 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| old lute · 33319 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| old meat · 32027 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| Old Nasty · 21402 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| old note · 23731 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| ominously glowing pill · 21142 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| Omrabas&#x27; bone key · 19166 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| Omrabas&#x27; copper key · 19173 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| Omrabas&#x27; heart · 19077 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| Omrabas&#x27; talking skull · 19160 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| onyx marble · 33306 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| open door · 42628 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| open metal egg · 19066 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| opticompass sphere · 22707 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| opticording sphere · 19063–19064 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| orange marble · 33310 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| orc hammer · 32013 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| orc skull · 29989 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| orger fork · 31739 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| peacock feather · 38633 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| pendulum · 20141 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| picture album · 37311 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| pink fluid · 25304 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| pink gloud essence · 21839 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| poison salt crystal · 22694 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| potato peelings · 32026 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| prepared bucket · 12819 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| prismatic ring · 16114, 16264 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| psychedelic marble · 33311 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| purple kiss blossom · 7249 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| rare crystal · 9697, 10187 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| rascoohan rat revealer · 35226 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| recharging tarantula trap · 12794 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| recipe · 31720 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| red ectoplasm · 30205 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| red energy ball · 27869 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| red marble · 33305 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| red paint · 22652 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| red power core · 9155 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| reward box · 12057 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| ring of blue plasma · 23530 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| ring of green plasma · 23532 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| ring of healing · 3100 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| ring of orange plasma · 50151 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| ring of red plasma · 23534 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| ritual figurine · 28535 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| ritual stone tablet · 28538 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| ritual sword · 28537 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| rotten crystal · 43792, 43794, 43796, 43798, 43800 | DATA-ONLY | M | X-XML · Quest, taming or transform |
| rotten mushroom · 43744, 43786–43790 | DATA-ONLY | M | X-XML · Quest, taming or transform |
| rotten tomatoes · 32029 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| rotten witches&#x27; cauldron seed · 12232 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| rough red gem · 14162 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| ruby fire stone · 28709 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| sacred antler talisman · 22009 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| sacred bowl · 11331 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| sacred coal · 11334 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| sacred earth · 11341 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| salted cave rat · 33916 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| sapphire dust · 30004 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| scarab ocarina · 43740 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| screaming cherry · 12229 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| scum bag · 12237 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| shadow bite berries · 27460 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| shark teeth · 22649 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| shining sun catcher · 25734 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| silencer excretion · 20165 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| silver dust · 27447 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| silver nuggets · 27445 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| silver prison key · 20270 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| skinning knife · 12672 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| slug drug · 12519 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| small golden anchor · 14019 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| small petrified tortoise · 31446 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| small tortoise · 31445 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| smoking coal · 19251 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| snow globe · 20312 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| some mushroom fertilizer · 15699 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| some special leaves · 120 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| soothe bloom · 21213 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| spare part · 9154 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| special polish · 9107 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| spirit cage · 4050 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| sprocketwhip cone · 12234 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| star ring · 12669–12670 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| starlight vial · 25976 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| stealth ring · 3086 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| steel spider silk · 21819 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| stimulated brain · 19078 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| strange device · 21759 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| strange empty bucket · 29310 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| strange powder · 4838 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| strange probing device · 21208–21209 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| strange red powder · 12206, 12226 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| strange yellow powder · 12207, 12227 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| strangely ornamented key · 29351 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| strong cloth · 21873 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| sugar · 12275 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| sugar oat · 12802 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| sun catcher · 25977 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| supply crate · 21153, 21155–21156 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| swan feather · 26181, 38635 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| tagralt nugget · 31333 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| tainted blood essence · 19133 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| tarantula trap · 12788 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| tea cup · 20094 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| tea spoon · 20189 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| teleportation rod · 22182 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| the ban hammer · 37171 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| the supreme cube · 33313 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| tonguefruit · 12231 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| torn log book · 21378 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| torn magic cape · 19148 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| toxic tulip seed · 12233 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| translation scroll · 21468 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| trapped hyaena · 22663 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| troll skull · 29990 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| turquoise marble · 33308 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| universal tool · 10027 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| unremarkable hammer · 37170 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| unworked sacred wood · 11339 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| v-belt · 9152 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| valuable vase · 7932 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| versicoloured marble · 33307 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| violet crystal · 29289 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| voodoo lily pollen · 22656 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| wall lamp · 2907, 2909, 2936, 2938, 2944, 2946, 38529, 38531, 38533, 38535, 38623, 38625 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| war wolf skin · 12740 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| weapons crate · 405 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| whetstone · 15826 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| white flower · 102 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| whoopee cushion · 121 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| witches&#x27; cap spot · 21950 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| witherblossom · 12235 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| wonder glue · 9170 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| wooden cage key · 31379 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| wooden plank · 5295, 5297, 5299–5300, 33052 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| worm punisher · 9234 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| wrinkled parchment · 4846 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| yalahari gear wheel · 9153 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| yarn · 32586 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| yellow energy ball · 27868 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| yellowed bone · 19090 | DATA-ONLY | M | C-XML · Quest, taming or transform |
| adamant shield · 28916, 28918 | DATA-ONLY | M | C-XML · Timed decay |
| Ahau&#x27;s remains · 42066–42068 | DATA-ONLY | M | C-XML · Timed decay |
| ancient shrine · 50244 | DATA-ONLY | M | X-XML · Timed decay |
| armillary sphere · 37112, 37114 | DATA-ONLY | M | C-XML · Timed decay |
| ashes · 2140 | DATA-ONLY | M | C-XML · Timed decay |
| assassin doll · 21963 | DATA-ONLY | M | C-XML · Timed decay |
| Badbara · 30365 | DATA-ONLY | M | C-XML · Timed decay |
| bag of oriental spices · 10818 | DATA-ONLY | M | C-XML · Timed decay |
| Banor doll · 36479, 36481 | DATA-ONLY | M | C-XML · Timed decay |
| bard doll · 33332, 33334 | DATA-ONLY | M | C-XML · Timed decay |
| bear · 7175 | DATA-ONLY | M | C-XML · Timed decay |
| beaver of wisdom · 38680, 38705 | DATA-ONLY | M | C-XML · Timed decay |
| Bella Bonecrusher&#x27;s doll · 37055, 37057 | DATA-ONLY | M | C-XML · Timed decay |
| black candle · 9098–9099 | DATA-ONLY | M | C-XML · Timed decay |
| black knight doll · 21436 | DATA-ONLY | M | C-XML · Timed decay |
| blades · 2146 | DATA-ONLY | M | C-XML · Timed decay |
| blades · 44530 | DATA-ONLY | M | X-XML · Timed decay |
| blue spores · 15707 | DATA-ONLY | M | C-XML · Timed decay |
| broken mirror · 33783 | DATA-ONLY | M | C-XML · Timed decay |
| bucket full of ectoplasm · 29309 | DATA-ONLY | M | C-XML · Timed decay |
| bucket with ectoplasm · 29308 | DATA-ONLY | M | C-XML · Timed decay |
| bucket with some ectoplasm · 29307 | DATA-ONLY | M | C-XML · Timed decay |
| burnt down rainbow torch · 39703 | DATA-ONLY | M | C-XML · Timed decay |
| burnt down torch · 2926 | DATA-ONLY | M | C-XML · Timed decay |
| candy lure · 39536 | DATA-ONLY | M | C-XML · Timed decay |
| carrion worm · 9197 | DATA-ONLY | M | C-XML · Timed decay |
| chalk residues · 20136 | DATA-ONLY | M | C-XML · Timed decay |
| chaos critical dice · 35910 | DATA-ONLY | M | C-XML · Timed decay |
| charged ghost pacifier · 19213 | DATA-ONLY | M | C-XML · Timed decay |
| chargeless monolith · 19379 | DATA-ONLY | M | C-XML · Timed decay |
| churned ground · 15701 | DATA-ONLY | M | C-XML · Timed decay |
| claw of &#x27;The Noxious Spawn&#x27; · 9395, 9398 | DATA-ONLY | M | C-XML · Timed decay |
| corpse · 4313–4314 | DATA-ONLY | M | C-XML · Timed decay |
| corpse of an undead jester · 18238–18241 | DATA-ONLY | M | C-XML · Timed decay |
| crucible · 9242–9244 | DATA-ONLY | M | C-XML · Timed decay |
| crude treadmill · 22689 | DATA-ONLY | M | C-XML · Timed decay |
| crude water conveyor · 22697 | DATA-ONLY | M | C-XML · Timed decay |
| Crunor&#x27;s heart · 30184 | DATA-ONLY | M | C-XML · Timed decay |
| Cryana · 30367 | DATA-ONLY | M | C-XML · Timed decay |
| crystal cannon · 15831 | DATA-ONLY | M | C-XML · Timed decay |
| crystal column · 9133–9140 | DATA-ONLY | M | C-XML · Timed decay |
| cuckoo clock · 2660–2663 | DATA-ONLY | M | C-XML · Timed decay |
| cup of cowcoa · 21184, 21187 | DATA-ONLY | M | C-XML · Timed decay |
| dead acolyte of the cult · 18041 | DATA-ONLY | M | C-XML · Timed decay |
| dead adept of the cult · 18033 | DATA-ONLY | M | C-XML · Timed decay |
| dead adventurer · 18037 | DATA-ONLY | M | C-XML · Timed decay |
| dead animated mummy · 25234 | DATA-ONLY | M | C-XML · Timed decay |
| dead arctic faun · 28810 | DATA-ONLY | M | C-XML · Timed decay |
| dead assassin · 18298–18301 | DATA-ONLY | M | C-XML · Timed decay |
| dead azaram&#x27;s soul · 31552–31555 | DATA-ONLY | M | C-XML · Timed decay |
| dead barkless · 25763–25766 | DATA-ONLY | M | C-XML · Timed decay |
| dead bear · 4030–4032, 4294 | DATA-ONLY | M | C-XML · Timed decay |
| dead black cobra · 31303–31305 | DATA-ONLY | M | C-XML · Timed decay |
| dead blood hand · 18944 | DATA-ONLY | M | C-XML · Timed decay |
| dead blood priest · 18948 | DATA-ONLY | M | C-XML · Timed decay |
| dead bloodback · 27719 | DATA-ONLY | M | C-XML · Timed decay |
| dead bride of night · 18302–18305 | DATA-ONLY | M | C-XML · Timed decay |
| dead brokul · 28636 | DATA-ONLY | M | C-XML · Timed decay |
| dead candy floss elemental · 48346 | DATA-ONLY | M | C-XML · Timed decay |
| dead candy horror · 48265–48266 | DATA-ONLY | M | C-XML · Timed decay |
| dead chakoya · 7324–7329 | DATA-ONLY | M | C-XML · Timed decay |
| dead cobra · 9687, 31302 | DATA-ONLY | M | C-XML · Timed decay |
| dead corpse · 32707–32710, 32747–32750, 34173–34180 | DATA-ONLY | M | C-XML · Timed decay |
| dead corym vanguard · 17447 | DATA-ONLY | M | C-XML · Timed decay |
| dead cow · 32088–32091 | DATA-ONLY | M | C-XML · Timed decay |
| dead crazed beggar · 18274–18277 | DATA-ONLY | M | C-XML · Timed decay |
| dead crazed winter reaguard · 30123 | DATA-ONLY | M | C-XML · Timed decay |
| dead cyclops · 4251 | DATA-ONLY | M | C-XML · Timed decay |
| dead dark carnisylvan · 36893–36894 | DATA-ONLY | M | C-XML · Timed decay |
| dead darklight construct · 43560–43563 | DATA-ONLY | M | C-XML · Timed decay |
| dead deathling scout · 28630 | DATA-ONLY | M | C-XML · Timed decay |
| dead deathling spellsinger · 28852 | DATA-ONLY | M | C-XML · Timed decay |
| dead deathstrike · 16091 | DATA-ONLY | M | C-XML · Timed decay |
| dead deepling tyrant · 21956–21959 | DATA-ONLY | M | C-XML · Timed decay |
| dead deepling worker · 14097 | DATA-ONLY | M | C-XML · Timed decay |
| dead deer · 4277–4279 | DATA-ONLY | M | C-XML · Timed decay |
| dead Diamond Blossom · 28798–28801 | DATA-ONLY | M | C-XML · Timed decay |
| dead Dirtbeard · 9403 | DATA-ONLY | M | C-XML · Timed decay |
| dead distorted phantom · 34134–34137 | DATA-ONLY | M | C-XML · Timed decay |
| dead Doctor Perhaps · 9402 | DATA-ONLY | M | C-XML · Timed decay |
| dead dog · 4020 | DATA-ONLY | M | C-XML · Timed decay |
| dead domestikion · 36911–36914 | DATA-ONLY | M | C-XML · Timed decay |
| dead dragon · 4286–4289 | DATA-ONLY | M | C-XML · Timed decay |
| dead dragonling · 16147 | DATA-ONLY | M | C-XML · Timed decay |
| dead dread maiden · 32745 | DATA-ONLY | M | C-XML · Timed decay |
| dead dryad · 18106–18109 | DATA-ONLY | M | C-XML · Timed decay |
| dead elder bloodjaw · 43665 | DATA-ONLY | M | C-XML · Timed decay |
| dead elder forest fury · 22135–22138 | DATA-ONLY | M | C-XML · Timed decay |
| dead elf overseer · 18313–18315 | DATA-ONLY | M | C-XML · Timed decay |
| dead enslaved dwarf · 16062 | DATA-ONLY | M | C-XML · Timed decay |
| dead Evil Mastermind · 9404 | DATA-ONLY | M | C-XML · Timed decay |
| dead falcon knight · 28622 | DATA-ONLY | M | C-XML · Timed decay |
| dead falcon paladin · 28862 | DATA-ONLY | M | C-XML · Timed decay |
| dead frost flower asura · 28806 | DATA-ONLY | M | C-XML · Timed decay |
| dead ghost wolf · 22081 | DATA-ONLY | M | C-XML · Timed decay |
| dead gingerbread man · 48264 | DATA-ONLY | M | C-XML · Timed decay |
| dead goblin · 22685 | DATA-ONLY | M | C-XML · Timed decay |
| dead goblin scavenger · 52750–52753 | DATA-ONLY | M | X-XML · Timed decay |
| dead grand master oberon · 28626 | DATA-ONLY | M | C-XML · Timed decay |
| dead hazardous phantom · 34126–34129 | DATA-ONLY | M | C-XML · Timed decay |
| dead Heoni · 11590 | DATA-ONLY | M | C-XML · Timed decay |
| dead hoodinion · 36903–36906 | DATA-ONLY | M | C-XML · Timed decay |
| dead human · 4311–4312, 6084, 22014 | DATA-ONLY | M | C-XML · Timed decay |
| dead hunter · 18141 | DATA-ONLY | M | C-XML · Timed decay |
| dead infernalist · 18149 | DATA-ONLY | M | C-XML · Timed decay |
| dead Kalyassa · 25188, 25195–25196 | DATA-ONLY | M | C-XML · Timed decay |
| dead katex blood tongue · 34190, 34194–34196 | DATA-ONLY | M | C-XML · Timed decay |
| dead lava golem · 15987 | DATA-ONLY | M | C-XML · Timed decay |
| dead lion archer · 33966–33969 | DATA-ONLY | M | C-XML · Timed decay |
| dead little corym charlatan · 17690–17693 | DATA-ONLY | M | C-XML · Timed decay |
| dead Lloyd · 24313–24314 | DATA-ONLY | M | C-XML · Timed decay |
| dead lost gnome · 30352–30355 | DATA-ONLY | M | C-XML · Timed decay |
| dead lost husher · 17682 | DATA-ONLY | M | C-XML · Timed decay |
| dead lucifuga aranea · 30141–30144 | DATA-ONLY | M | C-XML · Timed decay |
| dead makeshift home · 27367–27368 | DATA-ONLY | M | C-XML · Timed decay |
| dead mammoth · 5665 | DATA-ONLY | M | C-XML · Timed decay |
| dead man&#x27;s saddle · 7746 | DATA-ONLY | M | C-XML · Timed decay |
| dead manta ray · 13852 | DATA-ONLY | M | C-XML · Timed decay |
| dead mearidion · 36907–36910 | DATA-ONLY | M | C-XML · Timed decay |
| dead Mephiles · 9406 | DATA-ONLY | M | C-XML · Timed decay |
| dead Michael the Stalwart · 52846–52849 | DATA-ONLY | M | X-XML · Timed decay |
| dead minotaur · 4272–4275 | DATA-ONLY | M | C-XML · Timed decay |
| dead mitmah scout · 44664–44665 | DATA-ONLY | M | C-XML · Timed decay |
| dead mitmah seer · 44668–44669 | DATA-ONLY | M | C-XML · Timed decay |
| dead Monstor · 9405 | DATA-ONLY | M | C-XML · Timed decay |
| dead Morshabaal · 37705–37706 | DATA-ONLY | M | C-XML · Timed decay |
| dead murmillion · 36895–36898 | DATA-ONLY | M | C-XML · Timed decay |
| dead naga warrior · 39226–39229 | DATA-ONLY | M | C-XML · Timed decay |
| dead necromancer · 18177 | DATA-ONLY | M | C-XML · Timed decay |
| dead novice of the cult · 18189 | DATA-ONLY | M | C-XML · Timed decay |
| dead orc · 4262–4263 | DATA-ONLY | M | C-XML · Timed decay |
| dead orewalker · 15910 | DATA-ONLY | M | C-XML · Timed decay |
| dead orger · 32106–32109 | DATA-ONLY | M | C-XML · Timed decay |
| dead percht · 30297 | DATA-ONLY | M | C-XML · Timed decay |
| dead Pinata Dragon · 25063–25064 | DATA-ONLY | M | C-XML · Timed decay |
| dead pirate buccaneer · 18193 | DATA-ONLY | M | C-XML · Timed decay |
| dead pirate cutthroat · 18201 | DATA-ONLY | M | C-XML · Timed decay |
| dead pirate marauder · 18205 | DATA-ONLY | M | C-XML · Timed decay |
| dead poacher · 18209 | DATA-ONLY | M | C-XML · Timed decay |
| dead poodle · 14090–14093 | DATA-ONLY | M | C-XML · Timed decay |
| dead preceptor lazare · 28644 | DATA-ONLY | M | C-XML · Timed decay |
| dead priestess · 18213 | DATA-ONLY | M | C-XML · Timed decay |
| dead purple elf · 18310–18312 | DATA-ONLY | M | C-XML · Timed decay |
| dead putrid mummy · 25839–25842 | DATA-ONLY | M | C-XML · Timed decay |
| dead rabbit · 4173–4175 | DATA-ONLY | M | C-XML · Timed decay |
| dead radiant paragon · 54404–54407 | DATA-ONLY | M | X-XML · Timed decay |
| dead rampaging beer elemental · 32124–32127 | DATA-ONLY | M | C-XML · Timed decay |
| dead rat · 4255–4258 | DATA-ONLY | M | C-XML · Timed decay |
| dead raxias · 28814–28817 | DATA-ONLY | M | C-XML · Timed decay |
| dead renegade knight · 22015 | DATA-ONLY | M | C-XML · Timed decay |
| dead roaming dread · 52556–52558 | DATA-ONLY | M | X-XML · Timed decay |
| dead roast pork · 32110–32113 | DATA-ONLY | M | C-XML · Timed decay |
| dead rootthing · 49147–49150 | DATA-ONLY | M | X-XML · Timed decay |
| dead rootthing amber shaper · 48399–48400, 48402 | DATA-ONLY | M | C-XML · Timed decay |
| dead rootthing bug tracker · 48403–48404 | DATA-ONLY | M | C-XML · Timed decay |
| dead rootthing nutshell · 48394–48395, 48397 | DATA-ONLY | M | C-XML · Timed decay |
| dead rorc · 18909 | DATA-ONLY | M | C-XML · Timed decay |
| dead rotworm · 4005–4006 | DATA-ONLY | M | C-XML · Timed decay |
| dead sacred snake · 21471 | DATA-ONLY | M | C-XML · Timed decay |
| dead sacred spider · 12841–12844 | DATA-ONLY | M | C-XML · Timed decay |
| dead sandcrawler · 10443 | DATA-ONLY | M | C-XML · Timed decay |
| dead schiach · 30298–30301 | DATA-ONLY | M | C-XML · Timed decay |
| dead scissorion · 36899–36902 | DATA-ONLY | M | C-XML · Timed decay |
| dead shaburak prince · 12824 | DATA-ONLY | M | C-XML · Timed decay |
| dead shadow pupil · 18943 | DATA-ONLY | M | C-XML · Timed decay |
| dead shimmying butterfly · 20187–20188 | DATA-ONLY | M | C-XML · Timed decay |
| dead smuggler · 18229 | DATA-ONLY | M | C-XML · Timed decay |
| dead snake · 4259–4261 | DATA-ONLY | M | C-XML · Timed decay |
| dead soul-broken harbinger · 30134, 30138–30140 | DATA-ONLY | M | C-XML · Timed decay |
| dead spawn of Devovorga · 11662–11665 | DATA-ONLY | M | C-XML · Timed decay |
| dead spider · 3988 | DATA-ONLY | M | C-XML · Timed decay |
| dead spidris · 13873 | DATA-ONLY | M | C-XML · Timed decay |
| dead srezz yellow eyes · 34205–34208 | DATA-ONLY | M | C-XML · Timed decay |
| dead stalker · 18233 | DATA-ONLY | M | C-XML · Timed decay |
| dead stampor · 12328 | DATA-ONLY | M | C-XML · Timed decay |
| dead stone devourer · 15864 | DATA-ONLY | M | C-XML · Timed decay |
| dead stonerefiner · 27537 | DATA-ONLY | M | C-XML · Timed decay |
| dead sugar cube · 48363 | DATA-ONLY | M | C-XML · Timed decay |
| dead sugar cube worker · 48379 | DATA-ONLY | M | C-XML · Timed decay |
| dead Tazhadur · 25187, 25193–25194 | DATA-ONLY | M | C-XML · Timed decay |
| dead thawing dragon lord · 28640 | DATA-ONLY | M | C-XML · Timed decay |
| dead thief · 18234–18237 | DATA-ONLY | M | C-XML · Timed decay |
| dead troll · 4249, 4252–4253 | DATA-ONLY | M | C-XML · Timed decay |
| dead true dawnfire asura · 28663 | DATA-ONLY | M | C-XML · Timed decay |
| dead true midnight asura · 28618 | DATA-ONLY | M | C-XML · Timed decay |
| dead unknown · 8866–8869 | DATA-ONLY | M | C-XML · Timed decay |
| dead unsolicited · 37595–37598 | DATA-ONLY | M | C-XML · Timed decay |
| dead unwanted · 37591–37594 | DATA-ONLY | M | C-XML · Timed decay |
| dead utua stone sting · 34201–34204 | DATA-ONLY | M | C-XML · Timed decay |
| dead valkyrie · 18245 | DATA-ONLY | M | C-XML · Timed decay |
| dead vicious manbat · 19137–19139 | DATA-ONLY | M | C-XML · Timed decay |
| dead vile grandmaster · 22016 | DATA-ONLY | M | C-XML · Timed decay |
| dead vulcongra · 16185 | DATA-ONLY | M | C-XML · Timed decay |
| dead walker · 20992–20995 | DATA-ONLY | M | C-XML · Timed decay |
| dead warlock · 18249 | DATA-ONLY | M | C-XML · Timed decay |
| dead werewolf · 18098 | DATA-ONLY | M | C-XML · Timed decay |
| dead white lion · 34244 | DATA-ONLY | M | C-XML · Timed decay |
| dead white shade · 19050, 19058 | DATA-ONLY | M | C-XML · Timed decay |
| dead wild warrior · 18253 | DATA-ONLY | M | C-XML · Timed decay |
| dead witch · 18257 | DATA-ONLY | M | C-XML · Timed decay |
| dead wolf · 4268–4270 | DATA-ONLY | M | C-XML · Timed decay |
| dead wounded cave draptor · 20337–20340 | DATA-ONLY | M | C-XML · Timed decay |
| dead yirkas blue scales · 34197–34200 | DATA-ONLY | M | C-XML · Timed decay |
| dead young sea serpent · 8968 | DATA-ONLY | M | C-XML · Timed decay |
| dead Zorvorax · 28645–28648 | DATA-ONLY | M | C-XML · Timed decay |
| destroyed monster nest · 19210 | DATA-ONLY | M | C-XML · Timed decay |
| diamond arrow · 25757 | DATA-ONLY | M | C-XML · Timed decay |
| dinky moss floret stalks · 21854–21855 | DATA-ONLY | M | C-XML · Timed decay |
| distilling machine · 5512–5513 | DATA-ONLY | M | C-XML · Timed decay |
| dracoyle statue · 9039 | DATA-ONLY | M | C-XML · Timed decay |
| dragon hoard · 44758 | DATA-ONLY | M | C-XML · Timed decay |
| dragon pinata · 37558, 37560 | DATA-ONLY | M | C-XML · Timed decay |
| draptor doll · 37744 | DATA-ONLY | M | C-XML · Timed decay |
| drilling worm · 9196 | DATA-ONLY | M | C-XML · Timed decay |
| enchanted werewolf helmet · 50192 | DATA-ONLY | M | C-XML · Timed decay |
| enigmatic voodoo skull · 5669 | DATA-ONLY | M | C-XML · Timed decay |
| Evora · 37062, 37064 | DATA-ONLY | M | C-XML · Timed decay |
| ferumbras doll · 10799 | DATA-ONLY | M | C-XML · Timed decay |
| fire field · 2131 | DATA-ONLY | M | C-XML · Timed decay |
| firefly · 6490, 6493–6494 | DATA-ONLY | M | C-XML · Timed decay |
| flame of life · 7359–7360, 21464 | DATA-ONLY | M | C-XML · Timed decay |
| flower pot · 321, 329, 331, 333, 335, 337, 339–346, 9069, 9073, 9075–9078, 14030 | DATA-ONLY | M | C-XML · Timed decay |
| fresh mushroom beer · 15794 | DATA-ONLY | M | C-XML · Timed decay |
| friendship amulet · 9803 | DATA-ONLY | M | C-XML · Timed decay |
| golden newspaper · 8176 | DATA-ONLY | M | C-XML · Timed decay |
| greasy stone · 22690 | DATA-ONLY | M | C-XML · Timed decay |
| green spores · 15706 | DATA-ONLY | M | C-XML · Timed decay |
| hand puppets · 9190 | DATA-ONLY | M | C-XML · Timed decay |
| harvested root · 21106–21107 | DATA-ONLY | M | C-XML · Timed decay |
| hole · 394, 607, 7755 | DATA-ONLY | M | C-XML · Timed decay |
| ice statue · 7744 | DATA-ONLY | M | C-XML · Timed decay |
| inactive vortex · 33790 | DATA-ONLY | M | C-XML · Timed decay |
| large blue crystal · 16170–16171 | DATA-ONLY | M | C-XML · Timed decay |
| large crystal · 15797–15800 | DATA-ONLY | M | C-XML · Timed decay |
| large seashell · 198 | DATA-ONLY | M | C-XML · Timed decay |
| large seashell · 43811 | DATA-ONLY | M | X-XML · Timed decay |
| lavahole · 7745 | DATA-ONLY | M | C-XML · Timed decay |
| lever · 21129–21132 | DATA-ONLY | M | C-XML · Timed decay |
| lit candelabrum · 2912 | DATA-ONLY | M | C-XML · Timed decay |
| lit candlestick · 2918 | DATA-ONLY | M | C-XML · Timed decay |
| lit lamp · 2915 | DATA-ONLY | M | C-XML · Timed decay |
| lit rainbow torch · 39698, 39700, 39702 | DATA-ONLY | M | C-XML · Timed decay |
| lit torch · 2921, 2923, 2925 | DATA-ONLY | M | C-XML · Timed decay |
| lucky dragon · 39696 | DATA-ONLY | M | C-XML · Timed decay |
| Luna · 36997, 36999 | DATA-ONLY | M | C-XML · Timed decay |
| magic tile · 12285–12293 | DATA-ONLY | M | C-XML · Timed decay |
| mammoth · 7177 | DATA-ONLY | M | C-XML · Timed decay |
| mini NabBot · 32758–32759 | DATA-ONLY | M | C-XML · Timed decay |
| mootant armor rack · 21161 | DATA-ONLY | M | C-XML · Timed decay |
| norseman doll · 8157 | DATA-ONLY | M | C-XML · Timed decay |
| Ominous mound opened · 19212 | DATA-ONLY | M | C-XML · Timed decay |
| Omniscient Owl · 31675 | DATA-ONLY | M | C-XML · Timed decay |
| open trapdoor · 8709 | DATA-ONLY | M | C-XML · Timed decay |
| oracle figurine · 8147 | DATA-ONLY | M | C-XML · Timed decay |
| orc&#x27;s jaw shredder · 10801 | DATA-ONLY | M | C-XML · Timed decay |
| panda teddy · 6568 | DATA-ONLY | M | C-XML · Timed decay |
| pet pig · 16166 | DATA-ONLY | M | C-XML · Timed decay |
| piece of a shell · 21396–21397 | DATA-ONLY | M | C-XML · Timed decay |
| pile of bones · 4254, 4271, 4276, 4280, 4298 | DATA-ONLY | M | C-XML · Timed decay |
| pint of glooth · 21137, 21214 | DATA-ONLY | M | C-XML · Timed decay |
| pitfall · 294, 1067, 21971–21972 | DATA-ONLY | M | C-XML · Timed decay |
| pool · 2888–2891 | DATA-ONLY | M | C-XML · Timed decay |
| presence of the emperor · 11361 | DATA-ONLY | M | C-XML · Timed decay |
| puddle of goo · 42075 | DATA-ONLY | M | C-XML · Timed decay |
| puffball mushroom · 15816 | DATA-ONLY | M | C-XML · Timed decay |
| red spores · 15705 | DATA-ONLY | M | C-XML · Timed decay |
| remains of a canopic jar · 4996 | DATA-ONLY | M | C-XML · Timed decay |
| remains of a crude dream · 20129 | DATA-ONLY | M | C-XML · Timed decay |
| remains of a dusty amphora · 19076 | DATA-ONLY | M | C-XML · Timed decay |
| remains of a ghost · 4290 | DATA-ONLY | M | C-XML · Timed decay |
| remains of a spider egg · 211 | DATA-ONLY | M | C-XML · Timed decay |
| remains of a spider web · 188–189 | DATA-ONLY | M | C-XML · Timed decay |
| remains of disgusting ooze · 21913 | DATA-ONLY | M | C-XML · Timed decay |
| remains of owin · 22124, 22126, 22131, 22133 | DATA-ONLY | M | C-XML · Timed decay |
| remains of tzumrah the dazzler · 22111 | DATA-ONLY | M | C-XML · Timed decay |
| remains tzumrah the dazzler · 22108–22110 | DATA-ONLY | M | C-XML · Timed decay |
| sanctuary effect · 49890 | DATA-ONLY | M | C-XML · Timed decay |
| santa doll · 6567 | DATA-ONLY | M | C-XML · Timed decay |
| searing fire · 2137–2138 | DATA-ONLY | M | C-XML · Timed decay |
| shadow nexus · 7926–7931 | DATA-ONLY | M | C-XML · Timed decay |
| shallow water · 4612–4614 | DATA-ONLY | M | C-XML · Timed decay |
| shapeshifter ring · 908 | DATA-ONLY | M | C-XML · Timed decay |
| shattered remains · 54396–54399, 54412–54415, 54678–54681 | DATA-ONLY | M | X-XML · Timed decay |
| shield of destiny · 22890 | DATA-ONLY | M | C-XML · Timed decay |
| shimmer bow · 12733 | DATA-ONLY | M | C-XML · Timed decay |
| shimmer rod · 12732 | DATA-ONLY | M | C-XML · Timed decay |
| shimmer sword · 12731 | DATA-ONLY | M | C-XML · Timed decay |
| shimmer wand · 12741 | DATA-ONLY | M | C-XML · Timed decay |
| shimmering field · 54636 | DATA-ONLY | M | X-XML · Timed decay |
| skeleton · 4315–4316 | DATA-ONLY | M | C-XML · Timed decay |
| skull candle · 5812 | DATA-ONLY | M | C-XML · Timed decay |
| slain abomination · 11429 | DATA-ONLY | M | C-XML · Timed decay |
| slain biting book · 28610 | DATA-ONLY | M | C-XML · Timed decay |
| slain Boogey · 9407 | DATA-ONLY | M | C-XML · Timed decay |
| slain braindeath · 7260 | DATA-ONLY | M | C-XML · Timed decay |
| slain death blob · 9047 | DATA-ONLY | M | C-XML · Timed decay |
| slain energuardian of tales · 28874 | DATA-ONLY | M | C-XML · Timed decay |
| slain ghoul · 4295–4297 | DATA-ONLY | M | C-XML · Timed decay |
| slain hellflayer · 22787 | DATA-ONLY | M | C-XML · Timed decay |
| slain hero · 18137 | DATA-ONLY | M | C-XML · Timed decay |
| slain ice witch · 18145 | DATA-ONLY | M | C-XML · Timed decay |
| slain ink blob · 28602 | DATA-ONLY | M | C-XML · Timed decay |
| slain knowledge elemental · 28606 | DATA-ONLY | M | C-XML · Timed decay |
| slain librarian · 28614 | DATA-ONLY | M | C-XML · Timed decay |
| slain lost soul · 6310 | DATA-ONLY | M | C-XML · Timed decay |
| slain mad scientist · 18161 | DATA-ONLY | M | C-XML · Timed decay |
| slain mutated pumpkin · 8132–8135 | DATA-ONLY | M | C-XML · Timed decay |
| slain pirate ghost · 6071 | DATA-ONLY | M | C-XML · Timed decay |
| slain unexpected · 37589–37590 | DATA-ONLY | M | C-XML · Timed decay |
| slain uninvited · 37583–37586 | DATA-ONLY | M | C-XML · Timed decay |
| slits · 2145 | DATA-ONLY | M | C-XML · Timed decay |
| slits · 44529 | DATA-ONLY | M | X-XML · Timed decay |
| small lit pagoda · 21387 | DATA-ONLY | M | C-XML · Timed decay |
| smashed stone head · 4851 | DATA-ONLY | M | C-XML · Timed decay |
| snow · 6594–6608 | DATA-ONLY | M | C-XML · Timed decay |
| some broken shells · 21395 | DATA-ONLY | M | C-XML · Timed decay |
| some truffels · 15830 | DATA-ONLY | M | C-XML · Timed decay |
| spectral bolt · 25758 | DATA-ONLY | M | C-XML · Timed decay |
| spikes · 2148 | DATA-ONLY | M | C-XML · Timed decay |
| split stone golem · 4136 | DATA-ONLY | M | C-XML · Timed decay |
| stone pile · 9194–9195, 9198–9200 | DATA-ONLY | M | C-XML · Timed decay |
| strange fire · 19113–19114, 19116 | DATA-ONLY | M | C-XML · Timed decay |
| strange holes · 2147 | DATA-ONLY | M | C-XML · Timed decay |
| strange machine · 21744 | DATA-ONLY | M | C-XML · Timed decay |
| strange stone · 15822–15825 | DATA-ONLY | M | C-XML · Timed decay |
| Tearesa · 30366 | DATA-ONLY | M | C-XML · Timed decay |
| the gods&#x27; twilight doll · 39760, 39762 | DATA-ONLY | M | C-XML · Timed decay |
| the rain coat · 9446 | DATA-ONLY | M | C-XML · Timed decay |
| the shield Nevermourn · 9447 | DATA-ONLY | M | C-XML · Timed decay |
| Tibiacity encyclopedia · 8174 | DATA-ONLY | M | C-XML · Timed decay |
| Tibiapedia · 34265, 34267 | DATA-ONLY | M | C-XML · Timed decay |
| Tibiora&#x27;s box · 4010 | DATA-ONLY | M | C-XML · Timed decay |
| ticket forge · 50096 | DATA-ONLY | M | X-XML · Timed decay |
| toy spider · 8179 | DATA-ONLY | M | C-XML · Timed decay |
| trashed wooden bars · 3145–3146 | DATA-ONLY | M | C-XML · Timed decay |
| unknown corpse · 4023, 25131–25134 | DATA-ONLY | M | C-XML · Timed decay |
| unknown item · 11257–11258 | DATA-ONLY | M | C-XML · Timed decay |
| used candlestick · 2919 | DATA-ONLY | M | C-XML · Timed decay |
| vial of coloured glooth · 21189 | DATA-ONLY | M | C-XML · Timed decay |
| vial of liquid silver · 22058 | DATA-ONLY | M | C-XML · Timed decay |
| white lion doll · 36020 | DATA-ONLY | M | C-XML · Timed decay |
| wicked witch · 34327 | DATA-ONLY | M | C-XML · Timed decay |
| withered plant · 325–328, 9071–9072 | DATA-ONLY | M | C-XML · Timed decay |
| yellow spores · 15708 | DATA-ONLY | M | C-XML · Timed decay |
| yeti doll · 39758 | DATA-ONLY | M | C-XML · Timed decay |
|  vial of corrosive blood · 51032, 51035 | DATA-ONLY | S | C-APP |
| a pressure gauge · 21875 | DATA-ONLY | S | C-XML |
| a weak spot · 32726 | DATA-ONLY | S | C-XML |
| abandoned imbuing shrine · 25201–25202 | DATA-ONLY | S | C-XML |
| acid · 8785–8792, 10593–10604 | DATA-ONLY | S | C-XML |
| active spirit vortex · 33791 | DATA-ONLY | S | C-XML |
| adamant shield · 28915, 28917 | DATA-ONLY | S | C-XML |
| advanced promotion scroll · 43950 | DATA-ONLY | S | C-APP |
| adventurer backpack · 53074 | DATA-ONLY | S | X-XML |
| adventurer&#x27;s stone · 16277 | DATA-ONLY | S | C-XML |
| Adventurers&#x27; Guild picture · 37333 | DATA-ONLY | S | C-XML |
| agave · 3697 | DATA-ONLY | S | C-XML |
| albino dragon leather · 44157 | DATA-ONLY | S | C-APP |
| alcove light · 50319–50320 | DATA-ONLY | S | X-XML |
| alga · 13670, 39550 | DATA-ONLY | S | C-XML |
| aligned opticording sphere · 19392 | DATA-ONLY | S | C-XML |
| almanac of magic · 10025 | DATA-ONLY | S | C-XML |
| almost full picture album · 37309–37310 | DATA-ONLY | S | C-XML |
| altar · 3515–3518, 3523–3524 | DATA-ONLY | S | C-XML |
| altar of exultant ritual figurine · 28529–28530 | DATA-ONLY | S | C-XML |
| altar of ritual figurine · 28531–28532 | DATA-ONLY | S | C-XML |
| altar of ritual stone tablet · 28533–28534 | DATA-ONLY | S | C-XML |
| altar of ritual sword · 28527–28528 | DATA-ONLY | S | C-XML |
| alter · 11186–11187 | DATA-ONLY | S | C-XML |
| alter of fire · 12136–12138, 12140 | DATA-ONLY | S | C-XML |
| Amarie&#x27;s favourite book · 9143 | DATA-ONLY | S | C-XML |
| amber infused insect heart · 48513 | DATA-ONLY | S | C-APP |
| ambrosia buffet · 37615–37620 | DATA-ONLY | S | C-XML |
| amethyst necklace · 35609 | DATA-ONLY | S | C-XML |
| amphora · 30927 | DATA-ONLY | S | C-XML |
| amphora of grease · 9163 | DATA-ONLY | S | C-XML |
| anatomical skeleton · 50234–50235 | DATA-ONLY | S | C-APP |
| anchor · 4973, 4976 | DATA-ONLY | S | C-XML |
| ancient amulet · 22746 | DATA-ONLY | S | C-XML |
| ancient archway · 30805–30808, 30865–30872 | DATA-ONLY | S | C-XML |
| ancient eye stalk · 52716 | DATA-ONLY | S | X-XML |
| ancient inscription · 24843–24844 | DATA-ONLY | S | C-XML |
| ancient oil lamp · 30131 | DATA-ONLY | S | C-XML |
| ancient orc fetish · 51293 | DATA-ONLY | S | C-APP |
| ancient paving · 30718–30735 | DATA-ONLY | S | C-XML |
| ancient railing · 30809–30816, 30857–30864 | DATA-ONLY | S | C-XML |
| ancient sacrificial stone · 21472–21473 | DATA-ONLY | S | C-XML |
| ancient sacrophagus · 31104–31113 | DATA-ONLY | S | C-XML |
| ancient sarcophagus · 31374 | DATA-ONLY | S | C-XML |
| ancient sepulchre · 30452–30453 | DATA-ONLY | S | C-XML |
| ancient shrine · 50242–50243, 50245 | DATA-ONLY | S | X-XML |
| ancient stone coffin · 31100–31103 | DATA-ONLY | S | C-XML |
| ancient stone room divider · 53620 | DATA-ONLY | S | C-APP |
| ancient stone stairs · 49776–49777, 49779–49783 | DATA-ONLY | S | X-XML |
| ancient stone wall · 49750–49775 | DATA-ONLY | S | X-XML |
| ancient sundial · 21794 | DATA-ONLY | S | C-XML |
| ancient tombstone · 31114–31117 | DATA-ONLY | S | C-XML |
| ancient wall · 30839, 30847–30848, 31140–31149, 31498–31499 | DATA-ONLY | S | C-XML |
| angel statue · 2031 | DATA-ONLY | S | C-XML |
| animated sword · 24227 | DATA-ONLY | S | C-XML |
| ankh mosaic · 31269 | DATA-ONLY | S | C-XML |
| ant trail · 876, 1068, 1070–1078 | DATA-ONLY | S | C-XML |
| ant-hill · 1079 | DATA-ONLY | S | C-XML |
| antic well · 5739–5740 | DATA-ONLY | S | C-XML |
| antlers · 11791–11792 | DATA-ONLY | S | C-XML |
| anvil · 3458, 7843 | DATA-ONLY | S | C-XML |
| apocalypse mushroom · 9894 | DATA-ONLY | S | C-XML |
| apples · 24490 | DATA-ONLY | S | C-XML |
| aquarius fungius · 9861–9862 | DATA-ONLY | S | C-XML |
| arching tree · 25481–25486 | DATA-ONLY | S | C-XML |
| archway · 776–778, 1365–1372, 1405–1408, 1482–1485, 1528–1535, 1557, 1561, 1565, 1567–1568, 1624–1625, 6233–6236, 6275, 6882–6883, 6885, 7031–7032, 7509–7514, 8145, 8224, 8243–8248, 8369–8371, 8404–8410, 8419–8420, 8607–8614, 8765, 11003–11005, 13125–13134, 13138–13141, 13145–13148, 13921–13924, 13934–13935, 30027–30031, 30745–30747, 31166–31167, 37951–37954 | DATA-ONLY | S | C-XML |
| areca palm · 17373 | DATA-ONLY | S | C-XML |
| arena badge · 23487 | DATA-ONLY | S | C-XML |
| arena banner · 22796 | DATA-ONLY | S | C-XML |
| arena certificate · 23547 | DATA-ONLY | S | C-XML |
| arena leaderboard · 23548 | DATA-ONLY | S | C-XML |
| armageddon plans · 12540 | DATA-ONLY | S | C-XML |
| armillary sphere · 850, 37111, 37113 | DATA-ONLY | S | C-XML |
| armor · 5860–5863, 8821 | DATA-ONLY | S | C-XML |
| armor parts · 7850–7851, 7854–7855 | DATA-ONLY | S | C-XML |
| arrow pointing left · 44763 | DATA-ONLY | S | C-XML |
| arrow pointing up · 44764 | DATA-ONLY | S | C-XML |
| artefact box · 36810 | DATA-ONLY | S | C-XML |
| artist&#x27;s brush · 14683, 14686 | DATA-ONLY | S | C-XML |
| artist&#x27;s canvas · 14685 | DATA-ONLY | S | C-XML |
| artist&#x27;s easel · 14689–14690 | DATA-ONLY | S | C-XML |
| artist&#x27;s palette · 14684 | DATA-ONLY | S | C-XML |
| ashes · 21818 | DATA-ONLY | S | C-XML |
| asp succulent · 30421 | DATA-ONLY | S | C-XML |
| assassin · 18386 | DATA-ONLY | S | C-XML |
| assassin doll · 21962 | DATA-ONLY | S | C-XML |
| astral glyph · 24225 | DATA-ONLY | S | C-XML |
| astral source · 24228 | DATA-ONLY | S | C-XML |
| astro clock · 751 | DATA-ONLY | S | C-XML |
| Atab&#x27;s Mitmah helmet · 44729 | DATA-ONLY | S | X-XML |
| atlas · 6108 | DATA-ONLY | S | C-XML |
| Aurora&#x27;s Collection · 44759–44762, 51318 | DATA-ONLY | S | C-APP |
| autumn sparkle blossom · 24041 | DATA-ONLY | S | C-XML |
| axe of carving · 23311–23314, 23624, 23626, 23628 | DATA-ONLY | S | C-XML |
| axe of mayhem · 23225, 23235, 23245, 23255, 23583–23585 | DATA-ONLY | S | C-XML |
| axe of remedy · 23271–23274, 23606–23607, 23611 | DATA-ONLY | S | C-XML |
| Aylie · 44059–44062, 51317 | DATA-ONLY | S | C-APP |
| babel swimmer · 12736 | DATA-ONLY | S | C-XML |
| baby Munster · 34268–34269 | DATA-ONLY | S | C-XML |
| baby seal · 7178, 7252 | DATA-ONLY | S | C-XML |
| baby seal doll · 7184 | DATA-ONLY | S | C-XML |
| back basket · 12644 | DATA-ONLY | S | C-XML |
| bad dream · 20052 | DATA-ONLY | S | C-XML |
| Badbara · 30362 | DATA-ONLY | S | C-XML |
| badger fur · 2595 | DATA-ONLY | S | C-XML |
| badly made piece of cloth · 21868 | DATA-ONLY | S | C-XML |
| bag of oriental spices · 10817 | DATA-ONLY | S | C-XML |
| bag of screws · 9151 | DATA-ONLY | S | C-XML |
| bag of smuggled goods · 35479 | DATA-ONLY | S | C-XML |
| bag with naga eggs · 39577 | DATA-ONLY | S | C-XML |
| bag you covet · 43896–43898 | DATA-ONLY | S | C-APP |
| bait · 939 | DATA-ONLY | S | C-XML |
| baking tray · 31913 | DATA-ONLY | S | C-XML |
| bale of white cloth · 142 | DATA-ONLY | S | C-XML |
| bale of yellowed cloth · 143 | DATA-ONLY | S | C-XML |
| ball gown · 3570 | DATA-ONLY | S | C-XML |
| ball on chains · 5471–5472 | DATA-ONLY | S | C-XML |
| ballista · 5692–5703 | DATA-ONLY | S | C-XML |
| ballista bolt · 44351 | DATA-ONLY | S | C-APP |
| balloon cloth · 21871 | DATA-ONLY | S | C-XML |
| balloons · 7877–7878 | DATA-ONLY | S | C-XML |
| bamboo column · 2242–2248 | DATA-ONLY | S | C-XML |
| bamboo drawer · 10194 | DATA-ONLY | S | C-XML |
| bamboo lamp · 2116–2117 | DATA-ONLY | S | C-XML |
| bamboo palisade · 1523–1527, 1542 | DATA-ONLY | S | C-XML |
| bamboo plant · 3761–3770 | DATA-ONLY | S | C-XML |
| bamboo pole · 2249–2252 | DATA-ONLY | S | C-XML |
| bamboo room divider · 53630 | DATA-ONLY | S | C-APP |
| bamboo shelf · 2459–2460 | DATA-ONLY | S | C-XML |
| bamboo wall · 1512–1522, 1536–1537, 1539–1540 | DATA-ONLY | S | C-XML |
| bamboo wall window · 1538, 1541 | DATA-ONLY | S | C-XML |
| bamboo wardrobe · 2455–2458 | DATA-ONLY | S | C-XML |
| banana · 31994 | DATA-ONLY | S | C-XML |
| banana tree · 5091–5094 | DATA-ONLY | S | C-XML |
| banner · 2606, 8579–8586, 9461–9480, 10037–10038, 10041–10042, 10090–10095, 10372–10381, 11259–11262, 27841–27842, 27935–27944, 29319–29322 | DATA-ONLY | S | C-XML |
| Banor doll · 36478, 36480 | DATA-ONLY | S | C-XML |
| Banor doll · 51315 | DATA-ONLY | S | C-APP |
| barbarian banner · 6793–6794 | DATA-ONLY | S | C-XML |
| barbecue · 11814 | DATA-ONLY | S | C-XML |
| bard doll · 33331, 33333, 33776–33777 | DATA-ONLY | S | C-XML |
| bard doll · 51316 | DATA-ONLY | S | C-APP |
| bark peeler · 31328 | DATA-ONLY | S | C-XML |
| barnacles · 17881–17883 | DATA-ONLY | S | C-XML |
| barred sewer duct · 20581 | DATA-ONLY | S | C-XML |
| barred window · 5477–5478 | DATA-ONLY | S | C-XML |
| barrel · 2519 | DATA-ONLY | S | C-XML |
| barrel filled with hammers · 30304 | DATA-ONLY | S | C-XML |
| barrel of beer · 404 | DATA-ONLY | S | C-XML |
| barricade · 27309–27320 | DATA-ONLY | S | C-XML |
| bars · 2184–2185 | DATA-ONLY | S | C-XML |
| basalt · 15298–15301, 15321–15332 | DATA-ONLY | S | C-XML |
| basalt crystal wall · 15420–15453, 18352–18372, 18382–18384, 18387–18398, 18406–18410, 18415–18426, 19380–19385 | DATA-ONLY | S | C-XML |
| basalt floor · 15000–15003, 15717 | DATA-ONLY | S | C-XML |
| basalt wall · 14843–14846, 14848–14850, 14853–14854, 14856–14862, 14879–14880, 14882–14885, 14893–14898, 15309, 15311–15318, 15345 | DATA-ONLY | S | C-XML |
| basalt wall with crystals · 14842, 14851–14852, 14873–14877, 14881, 14888–14889 | DATA-ONLY | S | C-XML |
| basin · 25660 | DATA-ONLY | S | C-XML |
| basin filled with blood · 31432 | DATA-ONLY | S | C-XML |
| basin with a glowing flower · 38526 | DATA-ONLY | S | C-XML |
| basin with flower · 38528 | DATA-ONLY | S | C-XML |
| basket · 14152–14153 | DATA-ONLY | S | C-XML |
| basket full of lily pads · 38877 | DATA-ONLY | S | C-XML |
| basket full of star leaves · 38876 | DATA-ONLY | S | C-XML |
| bat · 8593–8594, 31487 | DATA-ONLY | S | C-XML |
| bat decoration · 6492, 6495 | DATA-ONLY | S | C-XML |
| bath tub · 26087 | DATA-ONLY | S | C-XML |
| battering ram · 7896–7899 | DATA-ONLY | S | C-XML |
| beach chair · 620–621, 623–624 | DATA-ONLY | S | C-XML |
| beam · 11829–11830 | DATA-ONLY | S | C-XML |
| beams · 17652–17657, 17832–17833 | DATA-ONLY | S | C-XML |
| bear · 7174 | DATA-ONLY | S | C-XML |
| bear doll · 3001 | DATA-ONLY | S | C-XML |
| bearded hedgehog mushroom · 15116–15117 | DATA-ONLY | S | C-XML |
| beautiful ice flowers · 39580 | DATA-ONLY | S | C-XML |
| beaver of wisdom · 38677, 38704 | DATA-ONLY | S | C-XML |
| beaver of wisdom · 53633 | DATA-ONLY | S | C-APP |
| bed · 114–115, 21415, 31916–31919 | DATA-ONLY | S | C-XML |
| bed chamber · 20091 | DATA-ONLY | S | C-XML |
| beech · 3621, 25468–25475 | DATA-ONLY | S | C-XML |
| beer cask · 2520 | DATA-ONLY | S | C-XML |
| beer mug · 32072 | DATA-ONLY | S | C-XML |
| bees ballroom · 3877 | DATA-ONLY | S | C-XML |
| behemoth taming stone · 22871 | DATA-ONLY | S | C-XML |
| behemoth trophy · 2675–2676 | DATA-ONLY | S | C-XML |
| Bella Bonecrusher&#x27;s doll · 37054, 37056 | DATA-ONLY | S | C-XML |
| bellow · 7841–7842, 9120–9121 | DATA-ONLY | S | C-XML |
| bench · 2370–2373, 12636–12639, 25240 | DATA-ONLY | S | C-XML |
| big fern · 3751 | DATA-ONLY | S | C-XML |
| big fly agaric · 25385–25386 | DATA-ONLY | S | C-XML |
| big mud lump · 16391–16394 | DATA-ONLY | S | C-XML |
| big mushroom · 9870 | DATA-ONLY | S | C-XML |
| big naga statue · 38233–38266, 38537–38613 | DATA-ONLY | S | C-XML |
| big rose · 25505–25506, 25641–25642 | DATA-ONLY | S | C-XML |
| big table · 2302–2313 | DATA-ONLY | S | C-XML |
| big toe of the Colossus · 12014, 12017 | DATA-ONLY | S | C-XML |
| big twilight morel · 25391–25392 | DATA-ONLY | S | C-XML |
| big venorean table · 17374–17376, 17380–17382 | DATA-ONLY | S | C-XML |
| big wine cask · 2527–2534 | DATA-ONLY | S | C-XML |
| bioluminescent root end · 48118 | DATA-ONLY | S | C-APP |
| birch · 957 | DATA-ONLY | S | C-XML |
| bird nest · 22885 | DATA-ONLY | S | C-XML |
| bird&#x27;s nest · 12676–12677 | DATA-ONLY | S | C-XML |
| birdcage · 39572 | DATA-ONLY | S | C-XML |
| birthday banner · 37268–37271 | DATA-ONLY | S | C-XML |
| birthday card · 30200 | DATA-ONLY | S | C-XML |
| birthday cup · 30201 | DATA-ONLY | S | C-XML |
| black bishop · 3544 | DATA-ONLY | S | C-XML |
| black castle · 3542 | DATA-ONLY | S | C-XML |
| black crystal shards · 21934 | DATA-ONLY | S | C-XML |
| black crystals · 10847 | DATA-ONLY | S | C-XML |
| black heart · 45350–45351 | DATA-ONLY | S | C-APP |
| black knight doll · 21435 | DATA-ONLY | S | C-XML |
| black marble floor · 410, 7351, 19145, 19147, 31298, 31311 | DATA-ONLY | S | C-XML |
| black pawn · 3541 | DATA-ONLY | S | C-XML |
| black pit demon · 23492 | DATA-ONLY | S | C-XML |
| black token · 3533 | DATA-ONLY | S | C-XML |
| black wooden chair · 27898–27899 | DATA-ONLY | S | C-XML |
| blackboard · 2597, 2602 | DATA-ONLY | S | C-XML |
| blackened hand mirror · 36876 | DATA-ONLY | S | C-XML |
| blade of carving · 23303–23306, 23605, 23609, 23614 | DATA-ONLY | S | C-XML |
| blade of mayhem · 23223, 23233, 23243, 23253, 23577–23579 | DATA-ONLY | S | C-XML |
| blade of remedy · 23263–23266, 23596, 23599–23600 | DATA-ONLY | S | C-XML |
| blade trap · 23369, 23371 | DATA-ONLY | S | C-XML |
| bladespark figurine · 35592 | DATA-ONLY | S | C-XML |
| blank poetry parchment · 172 | DATA-ONLY | S | C-XML |
| blazing altar basin · 19092–19095 | DATA-ONLY | S | C-XML |
| blazing bonfire · 30252, 31150 | DATA-ONLY | S | C-XML |
| blessed pound · 39146, 39173–39175 | DATA-ONLY | S | C-XML |
| blessed water · 39145 | DATA-ONLY | S | C-XML |
| blister egg plant · 19765–19766, 20108, 20115 | DATA-ONLY | S | C-XML |
| blob · 11319–11327 | DATA-ONLY | S | C-XML |
| block of wood · 2743 | DATA-ONLY | S | C-XML |
| blood · 18615–18620, 22278–22282, 32688–32693 | DATA-ONLY | S | C-XML |
| blood basin · 8525 | DATA-ONLY | S | C-XML |
| blood coin · 50053 | DATA-ONLY | S | C-APP |
| blood crask · 10980 | DATA-ONLY | S | C-XML |
| blood crown · 51483 | DATA-ONLY | S | X-XML |
| blood goblet · 8531 | DATA-ONLY | S | C-XML |
| blood herb · 9228 | DATA-ONLY | S | C-XML |
| blood orb · 3251 | DATA-ONLY | S | C-XML |
| blood pagoda · 19134, 34227 | DATA-ONLY | S | C-XML |
| blood trickle · 18603–18608 | DATA-ONLY | S | C-XML |
| blood well · 18912–18915 | DATA-ONLY | S | C-XML |
| bloodgong statue · 19112 | DATA-ONLY | S | C-XML |
| bloodspot · 8816–8817 | DATA-ONLY | S | C-XML |
| bloodstain · 2693–2698, 7137–7139 | DATA-ONLY | S | C-XML |
| bloodstained crystal · 21572 | DATA-ONLY | S | C-XML |
| blooming birch · 23815 | DATA-ONLY | S | C-XML |
| blooming griffinclaw · 5658 | DATA-ONLY | S | C-XML |
| blooming purple nightshade · 22064 | DATA-ONLY | S | C-XML |
| blooming sequoia tree · 30419 | DATA-ONLY | S | C-XML |
| blossom bag · 25780 | DATA-ONLY | S | C-XML |
| blossom bed · 45506–45516 | DATA-ONLY | S | C-APP |
| blossom cabinet · 45504 | DATA-ONLY | S | C-APP |
| blossom chair · 45494–45496 | DATA-ONLY | S | C-APP |
| blossom chest · 45498–45500 | DATA-ONLY | S | C-APP |
| blue balloon · 37213 | DATA-ONLY | S | C-XML |
| blue butterfly · 45529 | DATA-ONLY | S | C-APP |
| blue cake carpet · 37290 | DATA-ONLY | S | C-XML |
| blue carpet · 5568–5576 | DATA-ONLY | S | C-XML |
| blue crystal · 29287 | DATA-ONLY | S | C-XML |
| blue crystal rods · 14956 | DATA-ONLY | S | C-XML |
| blue crystals · 14957, 14959–14960 | DATA-ONLY | S | C-XML |
| blue dome · 30651–30654 | DATA-ONLY | S | C-XML |
| blue ectoplasmic residue · 30085 | DATA-ONLY | S | C-XML |
| blue fireworks · 37258–37259 | DATA-ONLY | S | C-XML |
| blue fireworks rocket · 30212 | DATA-ONLY | S | C-XML |
| blue flowers · 38025–38026 | DATA-ONLY | S | C-XML |
| blue gingerbread heart · 32067 | DATA-ONLY | S | C-XML |
| blue glowing mushroom · 15127 | DATA-ONLY | S | C-XML |
| blue lava · 43903 | DATA-ONLY | S | X-XML |
| blue pit demon · 23491 | DATA-ONLY | S | C-XML |
| blue powder · 6551 | DATA-ONLY | S | C-XML |
| blue rubber duck · 53177 | DATA-ONLY | S | G-APP |
| blue snail · 25444 | DATA-ONLY | S | C-XML |
| blue spectacles · 27522 | DATA-ONLY | S | C-XML |
| blue sphere · 23541 | DATA-ONLY | S | C-XML |
| blue tapestry · 2657–2658, 6433 | DATA-ONLY | S | C-XML |
| blue Tibia carpet · 37297 | DATA-ONLY | S | C-XML |
| blue worm-away · 52997 | DATA-ONLY | S | G-APP |
| bluish tide veil · 53542 | DATA-ONLY | S | X-XML |
| bluish whisper reed · 53532 | DATA-ONLY | S | X-XML |
| boat · 12037–12038, 12054–12055 | DATA-ONLY | S | C-XML |
| boat ticket · 51568 | DATA-ONLY | S | X-XML |
| bog fingers plant · 3691 | DATA-ONLY | S | C-XML |
| bog wart · 16311–16332 | DATA-ONLY | S | C-XML |
| bog water · 12721 | DATA-ONLY | S | C-XML |
| boiler · 8433–8434 | DATA-ONLY | S | C-XML |
| Bolfrim&#x27;s golden bug trophy · 14672 | DATA-ONLY | S | C-XML |
| bollard · 4972 | DATA-ONLY | S | C-XML |
| bone · 1047–1048, 7556–7557, 7559–7562, 7564–7567, 7571, 7573, 7758–7759, 7799–7802, 31970 | DATA-ONLY | S | C-XML |
| bone claw · 7570, 7572 | DATA-ONLY | S | C-XML |
| bone lever · 27848–27849 | DATA-ONLY | S | C-XML |
| bone pile · 30339 | DATA-ONLY | S | C-XML |
| bone pillar · 6412 | DATA-ONLY | S | C-XML |
| bone spiked club · 22324, 22326 | DATA-ONLY | S | C-XML |
| bone totem · 6972 | DATA-ONLY | S | C-XML |
| bonelord balloon · 37222 | DATA-ONLY | S | C-XML |
| bonelord statue · 27986–27989, 28539 | DATA-ONLY | S | C-XML |
| bonelord tome · 37052–37053 | DATA-ONLY | S | C-XML |
| bonelord tome · 53635 | DATA-ONLY | S | C-APP |
| bones · 6394–6411, 6413–6421, 7576–7585, 11188–11192, 15786–15789, 22159 | DATA-ONLY | S | C-XML |
| bonfire amulet · 9301 | DATA-ONLY | S | C-XML |
| book · 2837, 12276, 21419–21424, 27924–27925, 27929–27931 | DATA-ONLY | S | C-XML |
| book · 51759 | DATA-ONLY | S | C-APP |
| book of faith · 54357 | DATA-ONLY | S | X-XML |
| book of orc language · 12675 | DATA-ONLY | S | C-XML |
| book shelves · 28193–28198, 28380–28411 | DATA-ONLY | S | C-XML |
| book with old legends · 25239 | DATA-ONLY | S | C-XML |
| book with transcripts · 40517 | DATA-ONLY | S | C-APP |
| bookcase · 2435, 2437, 2439–2440, 17870–17873, 18482–18485, 21874, 27448 | DATA-ONLY | S | C-XML |
| bookworm doll · 18343–18344 | DATA-ONLY | S | C-XML |
| botanist&#x27;s container · 22704 | DATA-ONLY | S | C-XML |
| bottle of airtight gloo · 21876 | DATA-ONLY | S | C-XML |
| bottle of enhanced Raubritter Lager · 52789 | DATA-ONLY | S | X-XML |
| bottle of sun fruit juice · 30003, 30006 | DATA-ONLY | S | C-XML |
| bottle of vinegar · 31976 | DATA-ONLY | S | C-XML |
| bottle of whisper beer · 6106 | DATA-ONLY | S | C-XML |
| bow of carving · 23327–23330, 23650–23652 | DATA-ONLY | S | C-XML |
| bow of destruction TEST · 28465 | DATA-ONLY | S | C-XML |
| bow of mayhem · 23229, 23239, 23250, 23259, 23595, 23597–23598 | DATA-ONLY | S | C-XML |
| bow of remedy · 23287–23290, 23629–23630, 23632 | DATA-ONLY | S | C-XML |
| bowl · 3474–3476 | DATA-ONLY | S | C-XML |
| bowl of evergreen flowers · 8763 | DATA-ONLY | S | C-XML |
| bowl of tea leaves · 20190 | DATA-ONLY | S | C-XML |
| bowl with sacred water · 11333 | DATA-ONLY | S | C-XML |
| box · 119 | DATA-ONLY | S | C-XML |
| box ramp · 8830–8831 | DATA-ONLY | S | C-XML |
| box with balm · 31726 | DATA-ONLY | S | C-XML |
| box with waterproof balm · 31261, 31634 | DATA-ONLY | S | C-XML |
| brain head · 32418 | DATA-ONLY | S | C-XML |
| Brain Head&#x27;s brain · 32581 | DATA-ONLY | S | C-XML |
| brain heater machine · 19161–19163, 19165 | DATA-ONLY | S | C-XML |
| branch fence · 12619–12623 | DATA-ONLY | S | C-XML |
| branches · 12650–12651, 18454–18458, 18470–18480, 18814 | DATA-ONLY | S | C-XML |
| brass throne · 8529–8530 | DATA-ONLY | S | C-XML |
| brass-shod chest · 23740–23741 | DATA-ONLY | S | C-XML |
| brass-shod chest · 52828 | DATA-ONLY | S | X-XML |
| brick wall · 1270–1280, 17201–17202, 17205–17206, 17209–17211, 17213–17216, 17222 | DATA-ONLY | S | C-XML |
| brick window · 1736–1737, 7777–7784 | DATA-ONLY | S | C-XML |
| bridal black skull · 37342 | DATA-ONLY | S | C-XML |
| bridal wreath · 37336 | DATA-ONLY | S | C-XML |
| bridge · 10900–10951, 39041–39042, 39047–39049, 39052–39053, 39055–39059, 39082, 39084–39085, 39088–39091 | DATA-ONLY | S | C-XML |
| brightly burning flames · 39138 | DATA-ONLY | S | C-XML |
| broken amphora · 31125 | DATA-ONLY | S | C-XML |
| broken amulet · 3080 | DATA-ONLY | S | C-XML |
| broken apparatus · 8972, 8977, 8980 | DATA-ONLY | S | C-XML |
| broken arrow · 54356 | DATA-ONLY | S | X-XML |
| broken azure crystal · 24120–24131 | DATA-ONLY | S | C-XML |
| broken bars · 20596–20621, 20640–20641 | DATA-ONLY | S | C-XML |
| broken bottle · 2892 | DATA-ONLY | S | C-XML |
| broken brick wall · 6280–6283 | DATA-ONLY | S | C-XML |
| broken brown glass · 3117, 21426 | DATA-ONLY | S | C-XML |
| broken column · 23997–24000 | DATA-ONLY | S | C-XML |
| broken control switch · 20780–20783 | DATA-ONLY | S | C-XML |
| broken flask · 2878 | DATA-ONLY | S | C-XML |
| broken generator · 20784–20786 | DATA-ONLY | S | C-XML |
| broken idol · 15895–15896, 28738–28741 | DATA-ONLY | S | C-XML |
| broken insectoid eggs · 13301, 13303–13311 | DATA-ONLY | S | C-XML |
| broken limestone wall · 9270–9271 | DATA-ONLY | S | C-XML |
| broken lizard statue · 2066–2069 | DATA-ONLY | S | C-XML |
| broken machine · 8983, 8986, 8989, 8992 | DATA-ONLY | S | C-XML |
| broken mirror · 33785 | DATA-ONLY | S | C-XML |
| broken nacre altar · 21787 | DATA-ONLY | S | C-XML |
| broken obelisk · 2200, 23987–23990 | DATA-ONLY | S | C-XML |
| broken opticorder forge · 21296 | DATA-ONLY | S | C-XML |
| broken piggy bank · 2996 | DATA-ONLY | S | C-XML |
| broken pottery · 3113, 7180, 20185–20186 | DATA-ONLY | S | C-XML |
| broken pressure gauge · 20772–20775 | DATA-ONLY | S | C-XML |
| broken some shells · 5681 | DATA-ONLY | S | C-XML |
| broken stone pillar · 2264, 2290, 8389 | DATA-ONLY | S | C-XML |
| broken stone tile · 573–588, 21660–21675 | DATA-ONLY | S | C-XML |
| broken stone wall · 1573–1584, 8378–8383 | DATA-ONLY | S | C-XML |
| broken sword · 3119 | DATA-ONLY | S | C-XML |
| broken wall · 12183–12185, 37971–37980 | DATA-ONLY | S | C-XML |
| broken wedding ring · 9593 | DATA-ONLY | S | C-XML |
| broken wooden cone · 24230–24233 | DATA-ONLY | S | C-XML |
| broken wooden shield · 21429 | DATA-ONLY | S | C-XML |
| bronze goblet · 7371 | DATA-ONLY | S | C-XML |
| bronze hand · 38651 | DATA-ONLY | S | C-XML |
| bronze necklace · 3009 | DATA-ONLY | S | C-XML |
| brooch · 51895 | DATA-ONLY | S | X-XML |
| brown bear fur · 2587–2590 | DATA-ONLY | S | C-XML |
| brown carpet · 5586–5594 | DATA-ONLY | S | C-XML |
| brown marble floor · 20756–20759 | DATA-ONLY | S | C-XML |
| brown pavement · 7593, 7595–7601 | DATA-ONLY | S | C-XML |
| brown pit demon · 23489 | DATA-ONLY | S | C-XML |
| brown sea floor · 13805–13810 | DATA-ONLY | S | C-XML |
| brown stone wall · 17052–17073 | DATA-ONLY | S | C-XML |
| brown vortex · 25717 | DATA-ONLY | S | C-XML |
| bubbles · 5418–5419, 13689–13692, 39557 | DATA-ONLY | S | C-XML |
| bucket · 7142, 31128 | DATA-ONLY | S | C-XML |
| bucket filled with chalk · 20054, 28468 | DATA-ONLY | S | C-XML |
| bucket filled with gravel · 20053 | DATA-ONLY | S | C-XML |
| bucket full of mortar · 20170 | DATA-ONLY | S | C-XML |
| bucket full of sparkles · 39244 | DATA-ONLY | S | C-XML |
| bucket full of water · 39243 | DATA-ONLY | S | C-XML |
| bucket full of water · 52992 | DATA-ONLY | S | G-APP |
| bucket of bog water · 12722 | DATA-ONLY | S | C-XML |
| bucket of scrolls · 27896 | DATA-ONLY | S | C-XML |
| buffer stop · 7133–7136 | DATA-ONLY | S | C-XML |
| bug tral · 1069 | DATA-ONLY | S | C-XML |
| bulb of garlic · 31974 | DATA-ONLY | S | C-XML |
| bulbostone · 19784–19789 | DATA-ONLY | S | C-XML |
| bunch of winterberries · 12252 | DATA-ONLY | S | C-XML |
| bundle of letters · 21141 | DATA-ONLY | S | C-XML |
| bundle of rags · 9191 | DATA-ONLY | S | C-XML |
| bundle of reed · 30973 | DATA-ONLY | S | C-XML |
| bunting · 24491 | DATA-ONLY | S | C-XML |
| buoy · 220 | DATA-ONLY | S | C-XML |
| buoy line · 221–226 | DATA-ONLY | S | C-XML |
| burial case · 30990–30991 | DATA-ONLY | S | C-XML |
| buried coffin · 1988–1989 | DATA-ONLY | S | C-XML |
| burn out bonfire · 30253 | DATA-ONLY | S | C-XML |
| burning skull · 5019–5020 | DATA-ONLY | S | C-XML |
| burning splint · 39137 | DATA-ONLY | S | C-XML |
| burning wall · 232, 5061–5067, 6288–6289, 7803, 19096, 32021 | DATA-ONLY | S | C-XML |
| burnt coral vow flower · 39239 | DATA-ONLY | S | C-XML |
| burnt down firewood · 3131 | DATA-ONLY | S | C-XML |
| burnt out devourer core · 23687 | DATA-ONLY | S | C-XML |
| burnt soil · 38852–38874, 38980–39002 | DATA-ONLY | S | C-XML |
| burnt wall · 8793–8798 | DATA-ONLY | S | C-XML |
| burried coffin · 7875 | DATA-ONLY | S | C-XML |
| bursa obscura · 49160 | DATA-ONLY | S | C-APP |
| burst arrow · 22119 | DATA-ONLY | S | C-XML |
| bush · 3681, 9952–9954 | DATA-ONLY | S | C-XML |
| butterfly conservation kit · 5089, 39340 | DATA-ONLY | S | C-XML |
| buttress · 1636–1637, 7143–7144, 7704–7707, 20425–20440, 20480–20485, 20662–20668, 33121–33130, 33169–33173, 33198–33202, 33227–33231, 33250–33254, 33267–33270, 33280–33283, 33623–33627, 35095, 36430–36433, 36440, 36466 | DATA-ONLY | S | C-XML |
| cabinet · 11812–11813, 17353–17354 | DATA-ONLY | S | C-XML |
| cactus · 3637–3638, 3641–3646, 3648–3650 | DATA-ONLY | S | C-XML |
| cactus tree · 22290–22291 | DATA-ONLY | S | C-XML |
| cage · 27948–27949, 28649 | DATA-ONLY | S | C-XML |
| cage with a victim · 27950–27951 | DATA-ONLY | S | C-XML |
| cake · 12150–12151 | DATA-ONLY | S | C-XML |
| cake tile · 12096–12104, 12106, 12108, 12110, 12112–12113 | DATA-ONLY | S | C-XML |
| cake with a cherry · 12149 | DATA-ONLY | S | C-XML |
| calamary · 31486 | DATA-ONLY | S | C-XML |
| campfire · 1996–2000, 2002–2003 | DATA-ONLY | S | C-XML |
| can · 24485 | DATA-ONLY | S | C-XML |
| can of grease · 28463, 28855 | DATA-ONLY | S | C-XML |
| canary feather · 39571 | DATA-ONLY | S | C-XML |
| candelabra · 17413–17414 | DATA-ONLY | S | C-XML |
| candied fruit · 24489, 24493 | DATA-ONLY | S | C-XML |
| candle · 8595–8596, 17416–17417, 20501–20504 | DATA-ONLY | S | C-XML |
| candles · 28168 | DATA-ONLY | S | C-XML |
| candy cane beam · 48359 | DATA-ONLY | S | C-APP |
| candy canes · 24494 | DATA-ONLY | S | C-XML |
| candy cushion · 48457 | DATA-ONLY | S | X-XML |
| candy lipstick · 48241 | DATA-ONLY | S | C-APP |
| canopic jar · 4995 | DATA-ONLY | S | C-XML |
| canopy bed · 17906–17909 | DATA-ONLY | S | C-XML |
| captain&#x27;s hat · 53191 | DATA-ONLY | S | G-APP |
| captain&#x27;s sabre · 53190 | DATA-ONLY | S | G-APP |
| carafe of water binding · 22692 | DATA-ONLY | S | C-XML |
| Carlin banner · 9292 | DATA-ONLY | S | C-XML |
| Carlin shield · 9512–9513 | DATA-ONLY | S | C-XML |
| carpet · 11159–11168, 30928–30955 | DATA-ONLY | S | C-XML |
| carrot · 15634, 15636–15638 | DATA-ONLY | S | C-XML |
| carrots · 15635 | DATA-ONLY | S | C-XML |
| cart · 5543, 5545–5547 | DATA-ONLY | S | C-XML |
| carved stone tile · 513–519 | DATA-ONLY | S | C-XML |
| carving of a battle · 12453–12455, 12458–12460 | DATA-ONLY | S | C-XML |
| carving of a scorpion · 12447–12450 | DATA-ONLY | S | C-XML |
| case of rust bugs · 350 | DATA-ONLY | S | C-XML |
| cask · 33931, 33939–33942, 33948, 34078 | DATA-ONLY | S | C-XML |
| cask of brown ale · 5538, 8774 | DATA-ONLY | S | C-XML |
| castle flag · 2019 | DATA-ONLY | S | C-XML |
| cat basket · 122 | DATA-ONLY | S | C-XML |
| cat&#x27;s food mushroom · 3916 | DATA-ONLY | S | C-XML |
| cat&#x27;s food mushrooms · 3917 | DATA-ONLY | S | C-XML |
| catapult · 5597–5612 | DATA-ONLY | S | C-XML |
| Cateroide&#x27;s doll · 22151–22152 | DATA-ONLY | S | C-XML |
| cauldron · 43671–43673 | DATA-ONLY | S | C-APP |
| cave bed · 44099–44109 | DATA-ONLY | S | C-APP |
| cave bench · 44074–44076 | DATA-ONLY | S | C-APP |
| cave bones · 44121 | DATA-ONLY | S | C-APP |
| cave cabinet · 44084–44086 | DATA-ONLY | S | C-APP |
| cave chair · 44182 | DATA-ONLY | S | C-APP |
| cave chest · 44079–44081 | DATA-ONLY | S | C-APP |
| cave entrance · 877, 7182, 7476–7479, 17807–17808, 23735 | DATA-ONLY | S | C-XML |
| cave fence · 44131 | DATA-ONLY | S | C-APP |
| cave fence border · 44143 | DATA-ONLY | S | C-APP |
| cave fireplace · 44147 | DATA-ONLY | S | C-APP |
| cave firewood · 44117 | DATA-ONLY | S | C-APP |
| cave floor lamp · 44088, 44148–44149 | DATA-ONLY | S | C-APP |
| cave mural · 44123 | DATA-ONLY | S | C-APP |
| cave painting · 15518–15527 | DATA-ONLY | S | C-XML |
| cave panel · 44127 | DATA-ONLY | S | C-APP |
| cave panel border · 44141 | DATA-ONLY | S | C-APP |
| cave rampart · 44135 | DATA-ONLY | S | C-APP |
| cave rampart border · 44145 | DATA-ONLY | S | C-APP |
| cave rat · 33946 | DATA-ONLY | S | C-XML |
| cave remains · 44119 | DATA-ONLY | S | C-APP |
| cave wall border · 44139 | DATA-ONLY | S | C-APP |
| cave wall lamp · 44090 | DATA-ONLY | S | C-APP |
| cave wall panel · 44111–44113 | DATA-ONLY | S | C-APP |
| celestial chart · 39136 | DATA-ONLY | S | C-XML |
| celestial map · 752–755 | DATA-ONLY | S | C-XML |
| celestial torch · 49176 | DATA-ONLY | S | C-APP |
| cerebellum · 32572 | DATA-ONLY | S | C-XML |
| ceremonial bowl · 54358 | DATA-ONLY | S | X-XML |
| cerulean abyss · 39039 | DATA-ONLY | S | C-XML |
| chair · 10978–10979, 11010–11013 | DATA-ONLY | S | C-XML |
| chalk · 20125 | DATA-ONLY | S | C-XML |
| chalk board · 851–854, 8070–8071 | DATA-ONLY | S | C-XML |
| chaos critical dice · 35909 | DATA-ONLY | S | C-XML |
| charged compass · 29292–29294 | DATA-ONLY | S | C-XML |
| cheese · 31988 | DATA-ONLY | S | C-XML |
| cheese cookie · 11685 | DATA-ONLY | S | C-XML |
| cherry blossom tree · 9225 | DATA-ONLY | S | C-XML |
| chess board · 1210–1211 | DATA-ONLY | S | C-XML |
| chest · 28905, 29433, 29435–29436, 36980 | DATA-ONLY | S | C-XML |
| chest full of witchcraft · 43678–43680 | DATA-ONLY | S | C-APP |
| chill nettle · 3870 | DATA-ONLY | S | C-XML |
| chiller · 21433 | DATA-ONLY | S | C-XML |
| chimney · 7856–7859, 19649–19650, 19704–19705, 19738, 20890–20894, 22338–22339 | DATA-ONLY | S | C-XML |
| chimney ladder · 20895–20896 | DATA-ONLY | S | C-XML |
| choking swamp gnarl · 16381–16382, 16384 | DATA-ONLY | S | C-XML |
| chopper of carving · 23315–23318, 23631, 23634, 23637 | DATA-ONLY | S | C-XML |
| chopper of mayhem · 23226, 23236, 23246, 23256, 23586–23588 | DATA-ONLY | S | C-XML |
| chopper of remedy · 23275–23278, 23613, 23615, 23617 | DATA-ONLY | S | C-XML |
| christmas garland · 6513–6514, 6517–6518 | DATA-ONLY | S | C-XML |
| christmas tree · 2986 | DATA-ONLY | S | C-XML |
| christmas wreath · 6512, 6516 | DATA-ONLY | S | C-XML |
| Citizen Doll · 27845–27846 | DATA-ONLY | S | C-XML |
| city foundation · 20419–20422, 20478–20479 | DATA-ONLY | S | C-XML |
| city wall · 20486–20487 | DATA-ONLY | S | C-XML |
| clay hut · 22334–22335 | DATA-ONLY | S | C-XML |
| clay hut entrance · 22336–22337 | DATA-ONLY | S | C-XML |
| clay pot · 22642 | DATA-ONLY | S | C-XML |
| clay statue · 10424 | DATA-ONLY | S | C-XML |
| cleansed dead man&#x27;s saddle · 19121 | DATA-ONLY | S | C-XML |
| cleansed moss cap mushroom · 19122–19123 | DATA-ONLY | S | C-XML |
| cleansed soul splinter · 31160 | DATA-ONLY | S | C-XML |
| cleat · 4987–4988 | DATA-ONLY | S | C-XML |
| clinker wall · 37929–37950, 37987–37991, 39574 | DATA-ONLY | S | C-XML |
| clock · 12024–12031 | DATA-ONLY | S | C-XML |
| closed door · 1650, 1653, 1668, 1671, 1682, 1691, 4912–4913, 5006–5007, 5115, 5124, 5133–5134, 5136, 5139–5140, 5142–5143, 5277, 5280, 5732, 5735, 5749, 6191, 6194, 6891, 6900, 7042, 7941, 8249–8250, 8252–8253, 8351–8355, 9351, 9354, 9361, 9551, 9560, 9858, 9867, 10520–10521, 11136–11137, 11143–11144, 11148, 11232–11233, 11241–11242, 12249, 13135–13136, 13142–13143, 17560, 17567, 17569, 17576, 17700, 17707, 17709, 17716, 17993–17994, 17996, 18000, 18002–18003, 18005, 18009, 20443, 20452, 21970, 23873–23876, 28364–28367, 28519, 28658–28659, 29327, 29987, 30043, 30057, 30772–30775, 33335–33336, 33767, 37981–37984, 38851, 39351–39352, 44913–44915, 48521, 48523 | DATA-ONLY | S | C-XML |
| closed door · 49746–49747, 53380, 54613–54614 | DATA-ONLY | S | X-XML |
| closed gate · 50138, 50281–50284 | DATA-ONLY | S | C-XML |
| closed trap · 31925 | DATA-ONLY | S | C-XML |
| closed trapdoor · 475, 8708, 21374 | DATA-ONLY | S | C-XML |
| closed window · 23855–23856 | DATA-ONLY | S | C-XML |
| closet · 11430–11431 | DATA-ONLY | S | C-XML |
| cloud of Earth energy · 21811 | DATA-ONLY | S | C-XML |
| cloud tile · 53873, 53879–53884 | DATA-ONLY | S | X-XML |
| cluster of blue crystals · 14955 | DATA-ONLY | S | C-XML |
| cluster of green crystals · 14949 | DATA-ONLY | S | C-XML |
| cluster of red crystals · 14961 | DATA-ONLY | S | C-XML |
| CM token · 14670 | DATA-ONLY | S | C-XML |
| coal · 27273–27276, 27870–27873 | DATA-ONLY | S | C-XML |
| coal basin · 171, 2110–2113, 3511–3513, 22875–22876, 31315 | DATA-ONLY | S | C-XML |
| cobbled pavement · 870, 7605–7616, 17316 | DATA-ONLY | S | C-XML |
| cobblestone · 17464–17492 | DATA-ONLY | S | C-XML |
| cobra statue · 2050–2051, 2053–2055, 2057, 30613 | DATA-ONLY | S | C-XML |
| cobwebs · 2699–2701 | DATA-ONLY | S | C-XML |
| cocktail glass · 9232 | DATA-ONLY | S | C-XML |
| coconut palm · 3640, 5095 | DATA-ONLY | S | C-XML |
| colossal savant statue · 27994–27995 | DATA-ONLY | S | C-XML |
| coloured glooth · 21190–21191 | DATA-ONLY | S | C-XML |
| colourful balloons · 37221 | DATA-ONLY | S | C-XML |
| colourful bunting · 24442–24449 | DATA-ONLY | S | C-XML |
| colourful fireworks rocket · 30213 | DATA-ONLY | S | C-XML |
| colourful ribbons · 37240–37248 | DATA-ONLY | S | C-XML |
| column · 23993–23996, 24001–24012, 36012–36018, 36541–36542, 37999–38000, 38002–38003, 38008–38009, 38011–38012 | DATA-ONLY | S | C-XML |
| column of tournament heroes · 32913 | DATA-ONLY | S | C-XML |
| comb · 5946 | DATA-ONLY | S | C-XML |
| comfy cushion · 50248 | DATA-ONLY | S | X-XML |
| commemorative platinum coin · 37410 | DATA-ONLY | S | C-XML |
| conch shell · 43861 | DATA-ONLY | S | C-APP |
| confetti · 37273–37274 | DATA-ONLY | S | C-XML |
| confetti cannon · 37272 | DATA-ONLY | S | C-XML |
| contract · 129 | DATA-ONLY | S | C-XML |
| control switch · 20705–20708 | DATA-ONLY | S | C-XML |
| cookbook · 51424 | DATA-ONLY | S | X-XML |
| cooking pillar · 22259–22270 | DATA-ONLY | S | C-XML |
| cool bottle of Raubritter Lager · 52785 | DATA-ONLY | S | X-XML |
| cooled crystal · 39169 | DATA-ONLY | S | C-XML |
| copied research notes · 40515 | DATA-ONLY | S | C-APP |
| copper lock pedestal · 20300–20307 | DATA-ONLY | S | C-XML |
| copper pipe · 8435–8436 | DATA-ONLY | S | C-XML |
| copper pipes · 8336–8346, 8411–8414, 8427–8430 | DATA-ONLY | S | C-XML |
| copper roof · 17339, 17834–17835 | DATA-ONLY | S | C-XML |
| copper token · 22722 | DATA-ONLY | S | C-XML |
| copper wheel · 8431–8432 | DATA-ONLY | S | C-XML |
| coral · 5412–5415, 5421–5422 | DATA-ONLY | S | C-XML |
| coral powder · 39397 | DATA-ONLY | S | C-XML |
| coral stone · 21508–21553, 21559–21563 | DATA-ONLY | S | C-XML |
| coral vow flower · 39140–39141 | DATA-ONLY | S | C-XML |
| cord · 17963–17966 | DATA-ONLY | S | C-XML |
| core dispenser · 9250, 9253 | DATA-ONLY | S | C-XML |
| corkscrew stairs · 8657–8658, 8932 | DATA-ONLY | S | C-XML |
| cormo dementi · 19768, 20107, 20114 | DATA-ONLY | S | C-XML |
| corms · 12655 | DATA-ONLY | S | C-XML |
| cornerstone · 33182, 33211, 33240, 33264 | DATA-ONLY | S | C-XML |
| cornucopia · 3257 | DATA-ONLY | S | C-XML |
| corrupted plantation · 11336–11337, 11349–11359, 11373–11377 | DATA-ONLY | S | C-XML |
| corrupted wall · 10877–10899, 10952–10953, 10955–10958, 10981–10983, 10985, 10987–10988, 10990, 10993–10996, 11117–11123, 11202–11208, 11342–11343 | DATA-ONLY | S | C-XML |
| couch · 2402–2409 | DATA-ONLY | S | C-XML |
| council certificate · 19072–19073 | DATA-ONLY | S | C-XML |
| counter · 2317–2318, 2320–2321, 2342–2345, 17377–17379, 17383–17393 | DATA-ONLY | S | C-XML |
| covered wagon · 7906–7909 | DATA-ONLY | S | C-XML |
| crack · 43902 | DATA-ONLY | S | C-XML |
| cracked sewer pipe · 21008–21011 | DATA-ONLY | S | C-XML |
| cracked stone wall · 22567–22570, 22579–22584 | DATA-ONLY | S | C-XML |
| cracked temple floor · 13457–13493 | DATA-ONLY | S | C-XML |
| cracked tube · 21012–21033 | DATA-ONLY | S | C-XML |
| cracked wall · 20905–20908, 20921–20929, 20931–20934, 20949–20952 | DATA-ONLY | S | C-XML |
| crackling energy · 23095–23096 | DATA-ONLY | S | C-XML |
| crane · 3493–3496, 17407–17408, 17523–17524 | DATA-ONLY | S | C-XML |
| crane plant · 3873 | DATA-ONLY | S | C-XML |
| crate · 116–118, 8745, 8771, 12763–12764, 14166, 19079, 25243 | DATA-ONLY | S | C-XML |
| crate full of coral · 14165 | DATA-ONLY | S | C-XML |
| crater · 23140, 23343–23344, 23349–23351, 23360, 23362 | DATA-ONLY | S | C-XML |
| creatures in jars · 50218 | DATA-ONLY | S | C-APP |
| crenellations · 17884–17885, 17895 | DATA-ONLY | S | C-XML |
| crimson fin · 19771, 20106, 20113 | DATA-ONLY | S | C-XML |
| crossbow of carving · 23331–23334, 23653–23655 | DATA-ONLY | S | C-XML |
| crossbow of mayhem · 23230, 23240, 23249, 23260, 23608, 23610, 23612 | DATA-ONLY | S | C-XML |
| crossbow of remedy · 23291–23294, 23633, 23635–23636 | DATA-ONLY | S | C-XML |
| crossed weapons · 5595–5596 | DATA-ONLY | S | C-XML |
| crown · 3011 | DATA-ONLY | S | C-XML |
| crucible · 7813–7814, 9119, 9122–9124 | DATA-ONLY | S | C-XML |
| crude horn of bone · 20055 | DATA-ONLY | S | C-XML |
| crude horn with mouthpiece · 20056 | DATA-ONLY | S | C-XML |
| crude lava pump · 27500 | DATA-ONLY | S | C-XML |
| crude primitive printout · 21301 | DATA-ONLY | S | C-XML |
| crude treadmill · 22683 | DATA-ONLY | S | C-XML |
| crude water conveyor · 18429–18430, 22696 | DATA-ONLY | S | C-XML |
| crumbled diary page · 40602 | DATA-ONLY | S | C-APP |
| crumpled paper · 19158 | DATA-ONLY | S | C-XML |
| crumpled piece of paper · 643 | DATA-ONLY | S | C-XML |
| Crunor&#x27;s heart · 30183 | DATA-ONLY | S | C-XML |
| crushed stone · 20134 | DATA-ONLY | S | C-XML |
| Cryana · 30364 | DATA-ONLY | S | C-XML |
| crystal · 7809–7812, 9102, 19304–19309 | DATA-ONLY | S | C-XML |
| crystal apparatus · 53514 | DATA-ONLY | S | X-XML |
| crystal ball · 9105, 11114–11116, 22196 | DATA-ONLY | S | C-XML |
| crystal bed · 44546–44556 | DATA-ONLY | S | C-APP |
| crystal box · 38756 | DATA-ONLY | S | C-XML |
| crystal cabinet · 44459 | DATA-ONLY | S | C-APP |
| crystal cannon · 15709 | DATA-ONLY | S | C-XML |
| crystal chair · 44450–44452 | DATA-ONLY | S | C-APP |
| crystal chest · 44454–44456 | DATA-ONLY | S | C-APP |
| crystal column · 8865, 8870–8877, 19246 | DATA-ONLY | S | C-XML |
| crystal desk · 38751 | DATA-ONLY | S | C-XML |
| crystal flask with blessed blue lava · 54566 | DATA-ONLY | S | X-XML |
| crystal flask with blue lava · 54564 | DATA-ONLY | S | X-XML |
| crystal floor · 14770–14801, 18917–18923 | DATA-ONLY | S | C-XML |
| crystal floor lamp · 44461–44463 | DATA-ONLY | S | C-APP |
| crystal geode · 14967–14971 | DATA-ONLY | S | C-XML |
| crystal glass floor · 15468–15472, 16174 | DATA-ONLY | S | C-XML |
| crystal glass shrine · 29298 | DATA-ONLY | S | C-XML |
| crystal handcart · 38754 | DATA-ONLY | S | C-XML |
| crystal plinth · 54515 | DATA-ONLY | S | X-XML |
| crystal statue · 11427–11428 | DATA-ONLY | S | C-XML |
| crystal stool · 38752–38753 | DATA-ONLY | S | C-XML |
| crystal table kit · 9061 | DATA-ONLY | S | C-XML |
| crystal trail · 15016–15021, 22703 | DATA-ONLY | S | C-XML |
| crystal wall · 14158–14161, 15221–15224, 15229–15231, 15237–15240, 15251, 15260–15266, 15269–15274, 15290–15292, 15296 | DATA-ONLY | S | C-XML |
| crystal wall lamp · 44516 | DATA-ONLY | S | C-APP |
| crystal-resonator · 27476–27477 | DATA-ONLY | S | C-XML |
| crystallised blood · 44752 | DATA-ONLY | S | C-XML |
| crystallized salt · 22695 | DATA-ONLY | S | C-XML |
| crystals · 14863–14866, 14870–14872, 14878, 15333–15344, 15466 | DATA-ONLY | S | C-XML |
| cuckoo clock · 2668 | DATA-ONLY | S | C-XML |
| culled clomp · 22740–22741 | DATA-ONLY | S | C-XML |
| cult object · 25648–25649, 25767, 25794 | DATA-ONLY | S | C-XML |
| cult symbol · 25654–25659, 25682–25684, 25769–25772 | DATA-ONLY | S | C-XML |
| cure for sick beavers · 39398 | DATA-ONLY | S | C-XML |
| cursed coin · 53423 | DATA-ONLY | S | G-APP |
| cut grass · 24089–24107, 24317 | DATA-ONLY | S | C-XML |
| cutlery · 11819–11820 | DATA-ONLY | S | C-XML |
| cyclops baby · 53610–53613 | DATA-ONLY | S | C-APP |
| cyclops balloon · 37223 | DATA-ONLY | S | C-XML |
| cyclops head balloon · 37224 | DATA-ONLY | S | C-XML |
| cyclops steel bed · 53574–53584 | DATA-ONLY | S | C-APP |
| cyclops trophy · 2679–2680 | DATA-ONLY | S | C-XML |
| damaged crystal · 15712, 15796 | DATA-ONLY | S | C-XML |
| damselfly eye · 39337 | DATA-ONLY | S | C-XML |
| damselfly wing · 39336 | DATA-ONLY | S | C-XML |
| dancing dawn maiden · 25381 | DATA-ONLY | S | C-XML |
| dancing fairy · 25796 | DATA-ONLY | S | C-XML |
| dancing tree · 25479–25480 | DATA-ONLY | S | C-XML |
| dark blue mushroom · 15126 | DATA-ONLY | S | C-XML |
| dark cypress · 19671, 19675 | DATA-ONLY | S | C-XML |
| dark floor · 49330–49359 | DATA-ONLY | S | C-XML |
| dark framework room divider · 53618 | DATA-ONLY | S | C-APP |
| dark mage statue · 19131 | DATA-ONLY | S | C-XML |
| dark mosaic floor · 53587–53588 | DATA-ONLY | S | C-APP |
| dark oracle · 37749–37750 | DATA-ONLY | S | C-XML |
| dark rock · 7075–7090 | DATA-ONLY | S | C-XML |
| dark rubber duck · 53184 | DATA-ONLY | S | G-APP |
| dark sand · 9539–9550, 12214–12225 | DATA-ONLY | S | C-XML |
| dark sandy floor · 12202 | DATA-ONLY | S | C-XML |
| dark spikes · 10462–10467 | DATA-ONLY | S | C-XML |
| dark stone · 24952, 24981–24992 | DATA-ONLY | S | C-XML |
| dark stone pile · 27325–27329 | DATA-ONLY | S | C-XML |
| dark stone totem · 27323–27324 | DATA-ONLY | S | C-XML |
| dark wall · 49282–49285, 49288–49290, 49293–49294, 49297–49301, 49318–49321, 49651, 49655 | DATA-ONLY | S | C-XML |
| dark wizard&#x27;s crown · 22153–22154 | DATA-ONLY | S | C-XML |
| darklight heart · 43855 | DATA-ONLY | S | X-XML |
| dawn bush · 30424 | DATA-ONLY | S | C-XML |
| dawn singer · 3875 | DATA-ONLY | S | C-XML |
| dawnfire derb plant · 21377 | DATA-ONLY | S | C-XML |
| dawnfire flowers · 38641, 38644 | DATA-ONLY | S | C-XML |
| dead bamboo · 10606–10614 | DATA-ONLY | S | C-XML |
| dead body of Quandon · 21123 | DATA-ONLY | S | C-XML |
| dead cyclops · 4092–4093 | DATA-ONLY | S | C-XML |
| dead djinn · 30105 | DATA-ONLY | S | C-XML |
| dead dog · 4283 | DATA-ONLY | S | C-XML |
| dead dragon · 4304–4309 | DATA-ONLY | S | C-XML |
| dead dwarf · 22864 | DATA-ONLY | S | C-XML |
| dead elephant · 4310 | DATA-ONLY | S | C-XML |
| dead elf · 4129 | DATA-ONLY | S | C-XML |
| dead explorer · 21412 | DATA-ONLY | S | C-XML |
| dead goblin · 21398–21399, 22686–22687, 22691 | DATA-ONLY | S | C-XML |
| dead gryphon · 31587 | DATA-ONLY | S | C-XML |
| dead human · 835, 3204, 4244–4245, 5965, 6022, 6080, 6082–6083 | DATA-ONLY | S | C-XML |
| dead lava · 25703 | DATA-ONLY | S | C-XML |
| dead man&#x27;s saddle · 3903–3906, 7742 | DATA-ONLY | S | C-XML |
| dead man&#x27;s saddles · 3907 | DATA-ONLY | S | C-XML |
| dead peeing orc · 12791 | DATA-ONLY | S | C-XML |
| dead quara constrictor · 5762 | DATA-ONLY | S | C-XML |
| dead rat · 21850 | DATA-ONLY | S | C-XML |
| dead spider · 4264–4265 | DATA-ONLY | S | C-XML |
| dead sugar cube · 50102 | DATA-ONLY | S | C-XML |
| dead tree · 958, 3623–3624, 3627–3634, 7753, 8036, 9584, 9588–9589, 32640–32658 | DATA-ONLY | S | C-XML |
| dead war wolf · 25241 | DATA-ONLY | S | C-XML |
| dead wolf · 4108 | DATA-ONLY | S | C-XML |
| death portal · 25047–25048 | DATA-ONLY | S | C-XML |
| death root · 9813 | DATA-ONLY | S | C-XML |
| debris · 1794–1821, 1823–1839, 1893–1894, 1896–1897, 6383–6384, 6484, 6487, 21858, 25710 | DATA-ONLY | S | C-XML |
| decorated fence · 37249–37255 | DATA-ONLY | S | C-XML |
| decorative axe · 11090, 11095 | DATA-ONLY | S | C-XML |
| decorative axe&#x27;s · 11091–11092, 11096–11097 | DATA-ONLY | S | C-XML |
| decorative shield · 10967–10968 | DATA-ONLY | S | C-XML |
| decorative spear · 11182–11185 | DATA-ONLY | S | C-XML |
| decorative spear&#x27;s · 10965–10966 | DATA-ONLY | S | C-XML |
| deep black gap · 13775, 14226 | DATA-ONLY | S | C-XML |
| deepling spawn · 13513–13531, 13667–13669, 14167 | DATA-ONLY | S | C-XML |
| deer antlers · 11789–11790 | DATA-ONLY | S | C-XML |
| deer fur brush · 51623 | DATA-ONLY | S | X-XML |
| deer trophy · 2677–2678 | DATA-ONLY | S | C-XML |
| defense construction · 9963–9966 | DATA-ONLY | S | C-XML |
| Delany&#x27;s golden bug trophy · 14671 | DATA-ONLY | S | C-XML |
| delicate vase · 12478, 39107 | DATA-ONLY | S | C-XML |
| demon claw mark · 49633–49650 | DATA-ONLY | S | C-XML |
| demon in a red box · 50062 | DATA-ONLY | S | C-APP |
| demon infant · 12178–12182 | DATA-ONLY | S | C-XML |
| demon mist · 49504–49518 | DATA-ONLY | S | C-XML |
| demon oak · 914–917, 7942–7948 | DATA-ONLY | S | C-XML |
| demon oak wood · 22869 | DATA-ONLY | S | C-XML |
| demon rubber duck · 53186 | DATA-ONLY | S | G-APP |
| demon trophy · 2669–2670, 6434 | DATA-ONLY | S | C-XML |
| demonbunny statue · 15633 | DATA-ONLY | S | C-XML |
| demonic residue · 10140 | DATA-ONLY | S | C-XML |
| demonic ritual · 49453–49472 | DATA-ONLY | S | C-XML |
| demonic summoning circle · 49376–49379, 49388–49395 | DATA-ONLY | S | C-XML |
| demonic trench · 49396–49403 | DATA-ONLY | S | C-XML |
| depot box I · 22797 | DATA-ONLY | S | C-XML |
| depot box II · 22798 | DATA-ONLY | S | C-XML |
| depot box III · 22799 | DATA-ONLY | S | C-XML |
| depot box IV · 22800 | DATA-ONLY | S | C-XML |
| depot box IX · 22805 | DATA-ONLY | S | C-XML |
| depot box V · 22801 | DATA-ONLY | S | C-XML |
| depot box VI · 22802 | DATA-ONLY | S | C-XML |
| depot box VII · 22803 | DATA-ONLY | S | C-XML |
| depot box VIII · 22804 | DATA-ONLY | S | C-XML |
| depot box X · 22806 | DATA-ONLY | S | C-XML |
| depot box XI · 22807 | DATA-ONLY | S | C-XML |
| depot box XII · 22808 | DATA-ONLY | S | C-XML |
| depot box XIII · 22809 | DATA-ONLY | S | C-XML |
| depot box XIV · 22810 | DATA-ONLY | S | C-XML |
| depot box XIX · 39723 | DATA-ONLY | S | C-XML |
| depot box XV · 22811 | DATA-ONLY | S | C-XML |
| depot box XVI · 22812 | DATA-ONLY | S | C-XML |
| depot box XVII · 22813 | DATA-ONLY | S | C-XML |
| depot box XVIII · 31915 | DATA-ONLY | S | C-XML |
| depot box XX · 39724 | DATA-ONLY | S | C-XML |
| depot chest · 3502 | DATA-ONLY | S | C-XML |
| devil&#x27;s tongue plant · 3899 | DATA-ONLY | S | C-XML |
| dew kisser flower · 3894 | DATA-ONLY | S | C-XML |
| dewberries · 43892 | DATA-ONLY | S | C-APP |
| dewberry palm leaf · 43894 | DATA-ONLY | S | C-APP |
| diabolic&#x27;s hedge · 9835–9842 | DATA-ONLY | S | C-XML |
| diamond necklace · 35607 | DATA-ONLY | S | C-XML |
| dimensional portal · 10840, 10842 | DATA-ONLY | S | C-XML |
| dinky moss floret · 21851–21853 | DATA-ONLY | S | C-XML |
| dinky moss floret garland · 21856 | DATA-ONLY | S | C-XML |
| dip pen · 51376 | DATA-ONLY | S | C-APP |
| dip pen with ink · 51377 | DATA-ONLY | S | C-APP |
| dirt · 103, 194, 305, 317–320, 322–323, 756–760, 950, 952, 4656–4679, 4785–4808, 4821–4822, 7352, 7764, 9258, 9442, 9445 | DATA-ONLY | S | C-XML |
| dirt floor · 351–355, 386, 7756, 7762, 10480, 10522–10537, 10539–10547, 21501 | DATA-ONLY | S | C-XML |
| dirt mud · 9700–9719 | DATA-ONLY | S | C-XML |
| dirt wall · 356–367, 5630–5637, 5646, 5648–5650, 5683, 5685 | DATA-ONLY | S | C-XML |
| dirty water · 12558–12563, 12583–12594 | DATA-ONLY | S | C-XML |
| distilling machine · 5468–5469 | DATA-ONLY | S | C-XML |
| distorted astral source · 24229 | DATA-ONLY | S | C-XML |
| divining rod · 37603 | DATA-ONLY | S | C-XML |
| djinn&#x27;s lamp · 3247 | DATA-ONLY | S | C-XML |
| document · 22794, 25687 | DATA-ONLY | S | C-XML |
| door casing · 30636–30645 | DATA-ONLY | S | C-XML |
| dracoyle statue · 9035, 9040 | DATA-ONLY | S | C-XML |
| dragon · 25146–25155 | DATA-ONLY | S | C-XML |
| dragon banner · 10035–10036, 10039–10040, 10046–10047 | DATA-ONLY | S | C-XML |
| dragon basin · 10959–10960 | DATA-ONLY | S | C-XML |
| dragon carpet · 37278 | DATA-ONLY | S | C-XML |
| dragon chest · 24875, 24877 | DATA-ONLY | S | C-XML |
| dragon claw · 9611 | DATA-ONLY | S | C-XML |
| dragon eye · 16262–16263 | DATA-ONLY | S | C-XML |
| dragon flag · 2018 | DATA-ONLY | S | C-XML |
| dragon fountain · 11086–11087 | DATA-ONLY | S | C-XML |
| dragon goblet · 10477, 12572 | DATA-ONLY | S | C-XML |
| dragon lair wall · 24993–25010, 25037, 25105–25111, 25124–25129, 25142, 25166–25173 | DATA-ONLY | S | C-XML |
| dragon lord carpet · 37279 | DATA-ONLY | S | C-XML |
| dragon rubber duck · 53189 | DATA-ONLY | S | G-APP |
| dragon scales · 11921–11924 | DATA-ONLY | S | C-XML |
| dragon spike · 11153–11155 | DATA-ONLY | S | C-XML |
| dragon spikes · 11152 | DATA-ONLY | S | C-XML |
| dragon statue · 747, 9794–9795, 10029–10032, 10082–10089, 10172–10179, 11043–11046, 11210, 11265–11271 | DATA-ONLY | S | C-XML |
| dragon tapestry · 10347 | DATA-ONLY | S | C-XML |
| dragon trophy · 2681–2682 | DATA-ONLY | S | C-XML |
| dragon&#x27;s nest · 14098–14099, 14757, 22676 | DATA-ONLY | S | C-XML |
| dragonbone tree · 9811 | DATA-ONLY | S | C-XML |
| dragonfruit tree · 22292 | DATA-ONLY | S | C-XML |
| dragonhead · 7499–7502 | DATA-ONLY | S | C-XML |
| dragons nest tree · 3752 | DATA-ONLY | S | C-XML |
| draken doll · 12043–12044 | DATA-ONLY | S | C-XML |
| draptor doll · 37743, 37745 | DATA-ONLY | S | C-XML |
| draw well · 1930–1931 | DATA-ONLY | S | C-XML |
| drawbar · 7902, 7905 | DATA-ONLY | S | C-XML |
| drawbars · 7910–7911 | DATA-ONLY | S | C-XML |
| drawbridge · 1771, 5768–5770, 8766–8769 | DATA-ONLY | S | C-XML |
| drawer · 17357–17358 | DATA-ONLY | S | C-XML |
| drawn archway · 30844–30846 | DATA-ONLY | S | C-XML |
| dread doll · 12904–12905 | DATA-ONLY | S | C-XML |
| dread doll · 51468 | DATA-ONLY | S | X-XML |
| dreadcoil · 10727 | DATA-ONLY | S | C-XML |
| dream beech · 25403–25404 | DATA-ONLY | S | C-XML |
| dream bird tree · 25491–25494 | DATA-ONLY | S | C-XML |
| dream catcher pole · 29274–29275 | DATA-ONLY | S | C-XML |
| dream garlic · 25395–25396 | DATA-ONLY | S | C-XML |
| dream junk · 20320–20322 | DATA-ONLY | S | C-XML |
| dreamcatcher device · 19925–19931, 20283–20294 | DATA-ONLY | S | C-XML |
| dried fur · 2689–2692 | DATA-ONLY | S | C-XML |
| dried grass · 970–978, 992–993 | DATA-ONLY | S | C-XML |
| dried grass roof · 1197–1209 | DATA-ONLY | S | C-XML |
| dried well · 2094–2097 | DATA-ONLY | S | C-XML |
| drinks · 13908–13909 | DATA-ONLY | S | C-XML |
| dripping candles · 19033–19040, 19130, 19174–19178 | DATA-ONLY | S | C-XML |
| druid pedestal · 44641 | DATA-ONLY | S | C-XML |
| druid pedestal · 54393 | DATA-ONLY | S | X-XML |
| druid statue · 7592 | DATA-ONLY | S | C-XML |
| drum · 2952 | DATA-ONLY | S | C-XML |
| dry bush · 3698 | DATA-ONLY | S | C-XML |
| dry floor · 22355–22360, 22386–22409, 22542–22543, 22709 | DATA-ONLY | S | C-XML |
| dry flower · 24840 | DATA-ONLY | S | C-XML |
| dry grass · 994–1005, 9820–9823, 22881 | DATA-ONLY | S | C-XML |
| dry griffinclaw · 5687 | DATA-ONLY | S | C-XML |
| dry mangrove · 5393, 5395, 5397 | DATA-ONLY | S | C-XML |
| dry solstice tree · 9996 | DATA-ONLY | S | C-XML |
| duality doll · 44051–44054 | DATA-ONLY | S | C-APP |
| Durin The Almighty · 14764–14765 | DATA-ONLY | S | C-XML |
| dusk beech · 25401–25402 | DATA-ONLY | S | C-XML |
| dusk catcher · 3690 | DATA-ONLY | S | C-XML |
| dusky cypress · 19689–19690 | DATA-ONLY | S | C-XML |
| dustbin · 2526 | DATA-ONLY | S | C-XML |
| dusty amphora · 19075 | DATA-ONLY | S | C-XML |
| dusty box · 9168 | DATA-ONLY | S | C-XML |
| dwarf balloon · 37225 | DATA-ONLY | S | C-XML |
| dwarf tree · 3625 | DATA-ONLY | S | C-XML |
| dwarven beard · 5900 | DATA-ONLY | S | C-XML |
| dwarven statue · 2032, 7787–7788, 7797–7798, 7949–7950 | DATA-ONLY | S | C-XML |
| earth · 101, 372, 1007–1011, 1020–1021, 1025–1046, 1053, 1087–1089, 1724–1733, 2727, 2731, 3993, 4411–4427, 4429–4432, 4747–4748, 5711–5726, 7541, 7594, 7602–7604, 7617–7628, 7630–7641, 8085–8089, 8878–8885, 9246, 18998–19017 | DATA-ONLY | S | C-XML |
| earth · 19018–19031 | DATA-ONLY | S | C-XML |
| earth ground · 280, 368, 918, 30225, 32351–32381 | DATA-ONLY | S | C-XML |
| earth pile · 5747, 5750–5754 | DATA-ONLY | S | C-XML |
| earth portal · 25049–25050 | DATA-ONLY | S | C-XML |
| earth shrine · 11276–11278, 12242–12245 | DATA-ONLY | S | C-XML |
| easel kit · 14741 | DATA-ONLY | S | C-XML |
| eaves gutter · 8544–8549 | DATA-ONLY | S | C-XML |
| echo warden portal · 54133 | DATA-ONLY | S | X-XML |
| edged book column · 28014–28015 | DATA-ONLY | S | C-XML |
| edged column · 28013, 28016–28017 | DATA-ONLY | S | C-XML |
| edible rock fungi · 21842 | DATA-ONLY | S | C-XML |
| edible rock fungus · 21836 | DATA-ONLY | S | C-XML |
| egg · 25077, 25087, 31990 | DATA-ONLY | S | C-XML |
| egg cracker · 40596 | DATA-ONLY | S | C-APP |
| eight cans · 24478 | DATA-ONLY | S | C-XML |
| Eighty outfit · 14259 | DATA-ONLY | S | C-XML |
| eldritch casket · 36836 | DATA-ONLY | S | C-XML |
| eldritch floor · 36276–36293, 36363, 36564–36583 | DATA-ONLY | S | C-XML |
| electric sparks · 5068–5070, 6116–6117 | DATA-ONLY | S | C-XML |
| elemental carpet · 37280 | DATA-ONLY | S | C-XML |
| elevator · 17938–17939, 17942, 17946–17947, 17981, 21050–21051, 21053–21058, 21060–21063 | DATA-ONLY | S | C-XML |
| elite orc guard · 12792 | DATA-ONLY | S | C-XML |
| Eloise balloon · 37230 | DATA-ONLY | S | C-XML |
| elven brooch · 3005 | DATA-ONLY | S | C-XML |
| elven statue · 29311–29318 | DATA-ONLY | S | C-XML |
| ember bed · 49247–49257 | DATA-ONLY | S | C-APP |
| ember bench · 49235–49237 | DATA-ONLY | S | C-APP |
| ember cabinet · 49245 | DATA-ONLY | S | C-APP |
| ember chair · 49231–49233 | DATA-ONLY | S | C-APP |
| ember chest · 49239–49241 | DATA-ONLY | S | C-APP |
| ember fissure · 49269 | DATA-ONLY | S | C-APP |
| ember floor crack · 49263 | DATA-ONLY | S | C-APP |
| ember table · 49243 | DATA-ONLY | S | C-APP |
| ember veins · 49261 | DATA-ONLY | S | C-APP |
| emberwing figurine · 51752 | DATA-ONLY | S | C-APP |
| emblem · 2607–2611, 13916, 13920, 24450–24457 | DATA-ONLY | S | C-XML |
| emblems · 13915, 13919 | DATA-ONLY | S | C-XML |
| emerald necklace · 35605 | DATA-ONLY | S | C-XML |
| emerald sign · 25727–25728 | DATA-ONLY | S | C-XML |
| empowered stake · 51031, 51034 | DATA-ONLY | S | C-APP |
| empty barrel · 30303 | DATA-ONLY | S | C-XML |
| empty basin · 25661 | DATA-ONLY | S | C-XML |
| empty basket · 38878 | DATA-ONLY | S | C-XML |
| empty beer mug · 32071 | DATA-ONLY | S | C-XML |
| empty bucket · 39242 | DATA-ONLY | S | C-XML |
| empty bucket · 52991 | DATA-ONLY | S | G-APP |
| empty coal basin · 3514, 31316 | DATA-ONLY | S | C-XML |
| empty crystal flask · 53696 | DATA-ONLY | S | X-XML |
| empty essence flask · 44045–44046 | DATA-ONLY | S | C-APP |
| empty fire bowl · 30964 | DATA-ONLY | S | C-XML |
| empty flask · 40599 | DATA-ONLY | S | C-APP |
| empty pipe · 7825–7834 | DATA-ONLY | S | C-XML |
| empty plant tub · 24052–24059, 24245 | DATA-ONLY | S | C-XML |
| empty ritual flask · 31297 | DATA-ONLY | S | C-XML |
| empty ruined plant tub · 24068–24075, 24247 | DATA-ONLY | S | C-XML |
| empty waterway · 24138–24143 | DATA-ONLY | S | C-XML |
| enchanted ballista bolt · 44352 | DATA-ONLY | S | C-APP |
| enchanted flamingo amulet of destruction · 53202 | DATA-ONLY | S | X-APP |
| enchanted flamingo amulet of nature · 53204 | DATA-ONLY | S | X-APP |
| enchanted flamingo amulet of precision · 53200 | DATA-ONLY | S | X-APP |
| enchanted flamingo amulet of valor · 53198 | DATA-ONLY | S | X-APP |
| enchanted swan amulet of balance · 53206 | DATA-ONLY | S | X-APP |
| eneneus&#x27; book of cerebremancy · 31710 | DATA-ONLY | S | C-XML |
| energized tile · 25756 | DATA-ONLY | S | C-XML |
| energy barrier · 25798–25800 | DATA-ONLY | S | C-XML |
| energy cannon · 53678–53681 | DATA-ONLY | S | X-XML |
| energy fence · 5071–5073, 8033–8034 | DATA-ONLY | S | C-XML |
| energy field · 9630, 31380 | DATA-ONLY | S | C-XML |
| energy generator · 9167 | DATA-ONLY | S | C-XML |
| energy portal · 12796, 25051–25052, 27658 | DATA-ONLY | S | C-XML |
| energy prison · 20239–20242, 20268–20269 | DATA-ONLY | S | C-XML |
| energy shrine · 11272–11275, 12238–12241, 28703–28706 | DATA-ONLY | S | C-XML |
| energy trap · 23366 | DATA-ONLY | S | C-XML |
| energy vein · 39547 | DATA-ONLY | S | C-XML |
| energy wall · 22585–22618 | DATA-ONLY | S | C-XML |
| enhanced guarded crystal sphere · 50310 | DATA-ONLY | S | X-XML |
| enormous glowing fruit · 18862–18865 | DATA-ONLY | S | C-XML |
| enormous ink well · 28182 | DATA-ONLY | S | C-XML |
| enormous statue · 13823–13840 | DATA-ONLY | S | C-XML |
| enormous tree · 18578–18590, 18817, 18875–18879 | DATA-ONLY | S | C-XML |
| entrance · 6792, 6795–6803, 6968–6969 | DATA-ONLY | S | C-XML |
| Epaminondas doll · 9144–9145 | DATA-ONLY | S | C-XML |
| essence of dread · 20138 | DATA-ONLY | S | C-XML |
| essence of wishful thinking · 20139 | DATA-ONLY | S | C-XML |
| ether captor · 19769, 20103, 20111 | DATA-ONLY | S | C-XML |
| event item · 31963, 31965, 31967, 31969, 31971, 31973, 31975, 31977, 31979, 31981, 31983, 31985, 31987, 31989, 31991, 31993, 31995, 31997, 31999, 32001, 32003–32005, 32007–32008 | DATA-ONLY | S | C-XML |
| Evilina · 12578, 12582 | DATA-ONLY | S | C-XML |
| Evora · 37061, 37063 | DATA-ONLY | S | C-XML |
| exaltation forge · 37115–37159 | DATA-ONLY | S | C-XML |
| exalted seal · 44750 | DATA-ONLY | S | C-XML |
| exercise dummy · 28558, 28565 | DATA-ONLY | S | C-XML |
| exotic flowers · 9229 | DATA-ONLY | S | C-XML |
| explosive barrel · 23485–23486, 27491–27492 | DATA-ONLY | S | C-XML |
| extended promotion scroll · 43949 | DATA-ONLY | S | C-APP |
| eye of the chasm · 32633 | DATA-ONLY | S | C-XML |
| eye-shaped frame · 36707 | DATA-ONLY | S | C-XML |
| fairy · 25747, 25750 | DATA-ONLY | S | C-XML |
| fairy fountain · 25411 | DATA-ONLY | S | C-XML |
| fairy queen · 3872 | DATA-ONLY | S | C-XML |
| fairy tree · 25466–25467 | DATA-ONLY | S | C-XML |
| fake rabbit&#x27;s foot · 12174 | DATA-ONLY | S | C-XML |
| faked label · 6086 | DATA-ONLY | S | C-XML |
| falcon knight soul core · 47899 | DATA-ONLY | S | C-XML |
| falcon order flag · 27840 | DATA-ONLY | S | C-XML |
| fallen tree · 3922–3937, 3946–3951, 3975–3986, 8185–8190 | DATA-ONLY | S | C-XML |
| family banner · 8526 | DATA-ONLY | S | C-XML |
| fan doll of King Tibianus · 9389 | DATA-ONLY | S | C-XML |
| fan doll of Queen Eloise · 12570–12571 | DATA-ONLY | S | C-XML |
| feather and inkwell · 40516 | DATA-ONLY | S | C-APP |
| feather decoration · 2687–2688 | DATA-ONLY | S | C-XML |
| fence · 2171–2176, 2181–2183, 38845 | DATA-ONLY | S | C-XML |
| ferns · 18866–18874 | DATA-ONLY | S | C-XML |
| fertile soil · 23814 | DATA-ONLY | S | C-XML |
| ferumbras doll · 10798 | DATA-ONLY | S | C-XML |
| ferumbras rubber duck · 53182 | DATA-ONLY | S | G-APP |
| Ferumbras&#x27; mana keg · 22770 | DATA-ONLY | S | C-XML |
| festive structure · 37275 | DATA-ONLY | S | C-XML |
| ficus benjamina · 17372 | DATA-ONLY | S | C-XML |
| fiery gnomish stonesmasher · 36599 | DATA-ONLY | S | C-XML |
| fiery metal eye · 28199–28200, 28205–28206, 28431–28460, 28652–28653, 28879 | DATA-ONLY | S | C-XML |
| figurehead · 7228–7231, 7262–7263 | DATA-ONLY | S | C-XML |
| filigree statue · 17723–17724 | DATA-ONLY | S | C-XML |
| fine gravel · 20133 | DATA-ONLY | S | C-XML |
| finely crafted ornament · 13439–13440 | DATA-ONLY | S | C-XML |
| fir tree · 3614 | DATA-ONLY | S | C-XML |
| fire basin · 8524 | DATA-ONLY | S | C-XML |
| fire bowl · 30965, 31283 | DATA-ONLY | S | C-XML |
| fire field · 10069–10071, 21462 | DATA-ONLY | S | C-XML |
| fire portal · 25053–25054 | DATA-ONLY | S | C-XML |
| fire trap · 23365 | DATA-ONLY | S | C-XML |
| firefly · 6497 | DATA-ONLY | S | C-XML |
| fireplace · 28166–28167, 28215–28216 | DATA-ONLY | S | C-XML |
| firestorm arrow · 53169 | DATA-ONLY | S | X-XML |
| firework rockets · 24495 | DATA-ONLY | S | C-XML |
| fireworks in shape of &#x27;0&#x27; · 30258 | DATA-ONLY | S | C-XML |
| fireworks in shape of &#x27;1&#x27; · 30259 | DATA-ONLY | S | C-XML |
| fireworks in shape of &#x27;2&#x27; · 30260 | DATA-ONLY | S | C-XML |
| fireworks in shape of &#x27;3&#x27; · 30261 | DATA-ONLY | S | C-XML |
| fireworks in shape of &#x27;4&#x27; · 30262 | DATA-ONLY | S | C-XML |
| fireworks in shape of &#x27;5&#x27; · 30263 | DATA-ONLY | S | C-XML |
| fireworks in shape of &#x27;6&#x27; · 30264 | DATA-ONLY | S | C-XML |
| fireworks in shape of &#x27;7&#x27; · 30265 | DATA-ONLY | S | C-XML |
| fireworks in shape of &#x27;8&#x27; · 30266 | DATA-ONLY | S | C-XML |
| fireworks in shape of &#x27;9&#x27; · 30267 | DATA-ONLY | S | C-XML |
| Firlefanz · 896 | DATA-ONLY | S | C-XML |
| fish · 6984–6985, 7885, 10245–10246, 31972 | DATA-ONLY | S | C-XML |
| fish swarm · 14240 | DATA-ONLY | S | C-XML |
| fish tail · 11543 | DATA-ONLY | S | C-XML |
| fishing net · 2745–2752 | DATA-ONLY | S | C-XML |
| fitting · 30879–30902 | DATA-ONLY | S | C-XML |
| Fitzwilliam · 28863–28864 | DATA-ONLY | S | C-XML |
| Fitzwilliam&#x27;s Special Reserve · 34209 | DATA-ONLY | S | C-XML |
| five cans · 24481 | DATA-ONLY | S | C-XML |
| flag of Tibia · 2020 | DATA-ONLY | S | C-XML |
| flags · 33731–33732 | DATA-ONLY | S | C-XML |
| flask of greasy red oil · 22661 | DATA-ONLY | S | C-XML |
| flask of hallucinogen · 31350 | DATA-ONLY | S | C-XML |
| flask of mango honey juice · 39339 | DATA-ONLY | S | C-XML |
| flask of mango juice · 39338 | DATA-ONLY | S | C-XML |
| flask of plant poison · 11364 | DATA-ONLY | S | C-XML |
| flask of wasp poison · 12784 | DATA-ONLY | S | C-XML |
| flask with lamp oil · 31367–31368 | DATA-ONLY | S | C-XML |
| flask with lemon sirup · 48196 | DATA-ONLY | S | C-APP |
| flask with magical oil · 9112 | DATA-ONLY | S | C-XML |
| flask with moon melon sirup · 48194 | DATA-ONLY | S | C-APP |
| flask with raspberry sirup · 48195 | DATA-ONLY | S | C-APP |
| flask with snake poison · 31296 | DATA-ONLY | S | C-XML |
| flat roof · 1152–1155, 5045, 5047–5054, 6562–6565 | DATA-ONLY | S | C-XML |
| flautist · 37232–37233 | DATA-ONLY | S | C-XML |
| flitter · 13901, 13904, 13913, 13917 | DATA-ONLY | S | C-XML |
| floanting paper · 28177 | DATA-ONLY | S | C-XML |
| floating barrel · 11516 | DATA-ONLY | S | C-XML |
| floating bone · 11533, 19097–19098 | DATA-ONLY | S | C-XML |
| floating bottle · 11531 | DATA-ONLY | S | C-XML |
| floating bucket · 11530 | DATA-ONLY | S | C-XML |
| floating cask · 11529 | DATA-ONLY | S | C-XML |
| floating chair · 11522–11523 | DATA-ONLY | S | C-XML |
| floating chest · 11520 | DATA-ONLY | S | C-XML |
| floating crate · 11521 | DATA-ONLY | S | C-XML |
| floating crate of turnips · 21159 | DATA-ONLY | S | C-XML |
| floating glass · 11532 | DATA-ONLY | S | C-XML |
| floating green flask · 22658 | DATA-ONLY | S | C-XML |
| floating junk · 11518–11519, 11524, 11527, 11534–11538 | DATA-ONLY | S | C-XML |
| floating ship parts · 11528 | DATA-ONLY | S | C-XML |
| floating stone · 12425 | DATA-ONLY | S | C-XML |
| floating table · 11517 | DATA-ONLY | S | C-XML |
| floating wagon · 11525 | DATA-ONLY | S | C-XML |
| floating wood · 11526 | DATA-ONLY | S | C-XML |
| flooded grass · 38157–38173, 38724–38735 | DATA-ONLY | S | C-XML |
| flooded sand · 38662–38664, 38666–38674 | DATA-ONLY | S | C-XML |
| flooded stone floor · 38382–38398, 38712–38723 | DATA-ONLY | S | C-XML |
| floor · 11027–11037 | DATA-ONLY | S | C-XML |
| flour · 31978 | DATA-ONLY | S | C-XML |
| flower bouquet · 9230 | DATA-ONLY | S | C-XML |
| flower bowl · 24841 | DATA-ONLY | S | C-XML |
| flower petals · 24845–24860 | DATA-ONLY | S | C-XML |
| flower pot · 316, 332, 334, 336, 338, 9070, 9074, 14033–14038 | DATA-ONLY | S | C-XML |
| flower tree · 9814 | DATA-ONLY | S | C-XML |
| flower-adorned statue · 21843 | DATA-ONLY | S | C-XML |
| flowering cactus · 22298–22299 | DATA-ONLY | S | C-XML |
| flowering log · 45528, 45530 | DATA-ONLY | S | C-APP |
| flowers · 108–109, 6225–6230 | DATA-ONLY | S | C-XML |
| flowery garland · 9671–9672 | DATA-ONLY | S | C-XML |
| flowery wall · 2702–2713 | DATA-ONLY | S | C-XML |
| flowing water · 19479–19490, 19970–19981, 20016–20025, 20137 | DATA-ONLY | S | C-XML |
| flute made of a single bone · 18932 | DATA-ONLY | S | C-XML |
| fly · 30326–30328 | DATA-ONLY | S | C-XML |
| fly agaric · 25631 | DATA-ONLY | S | C-XML |
| foam stalker spume · 39240 | DATA-ONLY | S | C-XML |
| focus of corrupted nature · 28951 | DATA-ONLY | S | C-XML |
| fog · 10871–10875 | DATA-ONLY | S | C-XML |
| fog portal · 32979, 33005–33007 | DATA-ONLY | S | C-XML |
| folded artefact carpet VII · 42085 | DATA-ONLY | S | C-APP |
| football · 2990, 9104 | DATA-ONLY | S | C-XML |
| forest floor · 18459–18464, 18796–18807 | DATA-ONLY | S | C-XML |
| forest pincer · 18448 | DATA-ONLY | S | C-XML |
| forged glowing key · 27268 | DATA-ONLY | S | C-XML |
| forged key · 27269 | DATA-ONLY | S | C-XML |
| fork · 3467 | DATA-ONLY | S | C-XML |
| forlorn shovel · 21373 | DATA-ONLY | S | C-XML |
| formula for a memory potion · 9188 | DATA-ONLY | S | C-XML |
| fossil shell · 13335–13340 | DATA-ONLY | S | C-XML |
| fossile skull · 38757, 38822 | DATA-ONLY | S | C-XML |
| fossilised bones · 14847, 14855, 14887 | DATA-ONLY | S | C-XML |
| fossilised spine · 14975–14986 | DATA-ONLY | S | C-XML |
| fossilised spine parts · 14987–14999 | DATA-ONLY | S | C-XML |
| fountain · 1922–1925, 21438, 22166–22169, 25509, 29277–29285, 29960–29967 | DATA-ONLY | S | C-XML |
| four cans · 24482 | DATA-ONLY | S | C-XML |
| fragile lava funnel · 27501–27502 | DATA-ONLY | S | C-XML |
| fragile torch bearer · 25773 | DATA-ONLY | S | C-XML |
| fragment of an ancient disc · 40526 | DATA-ONLY | S | C-APP |
| framed birthday card · 24950 | DATA-ONLY | S | C-XML |
| framework room divider · 53616 | DATA-ONLY | S | C-APP |
| framework wall · 1281–1293, 2170, 5145–5154, 9309–9331 | DATA-ONLY | S | C-XML |
| framework window · 1734–1735 | DATA-ONLY | S | C-XML |
| framework window · 9345–9346 | DATA-ONLY | S | X-XML |
| free fairy · 25748, 25797 | DATA-ONLY | S | C-XML |
| friendship amulet · 9802 | DATA-ONLY | S | C-XML |
| frog leaf · 3693 | DATA-ONLY | S | C-XML |
| frost cannon · 9132 | DATA-ONLY | S | C-XML |
| frostflowers · 38647–38648 | DATA-ONLY | S | C-XML |
| froststorm arrow · 53171 | DATA-ONLY | S | C-APP |
| frozen behemoth · 7297–7298 | DATA-ONLY | S | C-XML |
| frozen chair · 7163–7166 | DATA-ONLY | S | C-XML |
| frozen chest · 7160–7161, 30145 | DATA-ONLY | S | C-XML |
| frozen claw · 7301–7302 | DATA-ONLY | S | C-XML |
| frozen column · 29170–29177 | DATA-ONLY | S | C-XML |
| frozen demon · 7291–7292 | DATA-ONLY | S | C-XML |
| frozen dragon · 7295–7296 | DATA-ONLY | S | C-XML |
| frozen drawers · 7162 | DATA-ONLY | S | C-XML |
| frozen floor · 29022–29043 | DATA-ONLY | S | C-XML |
| frozen heart · 12041–12042 | DATA-ONLY | S | C-XML |
| frozen human · 7303–7312, 30216 | DATA-ONLY | S | C-XML |
| frozen mammoth · 7293–7294 | DATA-ONLY | S | C-XML |
| frozen pendulum clock · 7167–7168 | DATA-ONLY | S | C-XML |
| frozen plaguesmith · 7299–7300 | DATA-ONLY | S | C-XML |
| frozen pound · 39123–39126 | DATA-ONLY | S | C-XML |
| frozen railing · 6953–6965 | DATA-ONLY | S | C-XML |
| frozen rubber duck · 53188 | DATA-ONLY | S | G-APP |
| frozen table · 28904 | DATA-ONLY | S | C-XML |
| frozen trough · 7169–7170 | DATA-ONLY | S | C-XML |
| frozen ursagrodon · 20358–20360 | DATA-ONLY | S | C-XML |
| frozen wall · 6739–6749, 6822–6837, 29116–29135, 29146–29147, 29166–29169, 30002 | DATA-ONLY | S | C-XML |
| frozen willow · 29333 | DATA-ONLY | S | C-XML |
| fryclops axe · 44525 | DATA-ONLY | S | C-APP |
| full honey glass · 48280 | DATA-ONLY | S | C-APP |
| fungal blister · 39385 | DATA-ONLY | S | C-XML |
| funnel · 9424–9425 | DATA-ONLY | S | C-XML |
| fur · 6804–6821 | DATA-ONLY | S | C-XML |
| fur pillar · 6775 | DATA-ONLY | S | C-XML |
| fur wall · 6773–6774, 6776–6787 | DATA-ONLY | S | C-XML |
| fury gate · 19135 | DATA-ONLY | S | C-XML |
| galthen&#x27;s chestplate · 31482 | DATA-ONLY | S | C-XML |
| Galthen&#x27;s satchel · 36813 | DATA-ONLY | S | C-XML |
| gardener mushroom · 19215 | DATA-ONLY | S | C-XML |
| gargoyle statue · 2035–2038 | DATA-ONLY | S | C-XML |
| garnet necklace · 35606 | DATA-ONLY | S | C-XML |
| gate · 8555–8570, 8616–8617, 9025–9026, 9029–9033, 9036–9038, 10141–10144, 17913–17914 | DATA-ONLY | S | C-XML |
| gate of expertise · 1664–1667, 1687–1688, 1696–1697, 5129–5130, 5293–5294, 6205–6208, 6896–6897, 6905–6906, 7038–7039, 7047–7048, 7725–7728, 8263–8266, 8365–8368, 9365–9368, 9556–9557, 9863–9864, 9872–9873, 11139–11140, 11146–11147, 11237–11238, 11246–11247, 17565–17566, 17574–17575, 17705–17706, 17714–17715, 17998–17999, 18007–18008, 20448–20449, 20457–20458, 30033–30034, 30037–30038 | DATA-ONLY | S | C-XML |
| gaunt briar · 19757–19758 | DATA-ONLY | S | C-XML |
| gear wheels · 20505–20508 | DATA-ONLY | S | C-XML |
| gem · 7696–7703 | DATA-ONLY | S | C-XML |
| gemmed lotus brooch · 39573 | DATA-ONLY | S | C-XML |
| generator · 20709–20711, 21035–21043 | DATA-ONLY | S | C-XML |
| genesis serenity legs · 51299 | DATA-ONLY | S | C-XML |
| geyser · 7108–7109, 20361–20363 | DATA-ONLY | S | C-XML |
| ghastly eye · 17987–17991 | DATA-ONLY | S | C-XML |
| Ghazbaran carpet · 37282 | DATA-ONLY | S | C-XML |
| ghost pacifier · 19208 | DATA-ONLY | S | C-XML |
| ghost&#x27;s tear · 8746 | DATA-ONLY | S | C-XML |
| ghostly water · 32613 | DATA-ONLY | S | C-XML |
| giant cake · 12087–12089, 12105, 12107, 12109, 12111 | DATA-ONLY | S | C-XML |
| giant carrot · 15632, 15639–15640 | DATA-ONLY | S | C-XML |
| giant face · 19791–19796, 19885–19898 | DATA-ONLY | S | C-XML |
| giant footprint · 2753–2766 | DATA-ONLY | S | C-XML |
| giant glimmer cap mushroom · 3920 | DATA-ONLY | S | C-XML |
| giant hand · 19797–19798 | DATA-ONLY | S | C-XML |
| giant insectoid eggs · 13343–13351 | DATA-ONLY | S | C-XML |
| giant jungle rose · 3878 | DATA-ONLY | S | C-XML |
| giant lizard claw · 2088–2091 | DATA-ONLY | S | C-XML |
| giant lizard head · 2080–2087 | DATA-ONLY | S | C-XML |
| giant mud lump · 16387–16390 | DATA-ONLY | S | C-XML |
| giant tree · 3771–3803, 3849–3869, 3952–3958 | DATA-ONLY | S | C-XML |
| giant tree root · 3959–3974 | DATA-ONLY | S | C-XML |
| giggle mushroom · 3914 | DATA-ONLY | S | C-XML |
| giggle mushrooms · 3915 | DATA-ONLY | S | C-XML |
| gilded bell · 54362 | DATA-ONLY | S | X-XML |
| gilded birthday cup · 24951 | DATA-ONLY | S | C-XML |
| gill necklace · 16108 | DATA-ONLY | S | C-XML |
| gingerbread key · 48178, 48198–48200 | DATA-ONLY | S | C-APP |
| gingerbread key recipe · 48102 | DATA-ONLY | S | C-APP |
| gingerbread recipe · 6522 | DATA-ONLY | S | C-XML |
| girl&#x27;s dress · 8048 | DATA-ONLY | S | C-XML |
| glass floor · 53874–53878, 53897 | DATA-ONLY | S | X-XML |
| glass lens · 39241 | DATA-ONLY | S | C-XML |
| glass tile · 36814–36819, 36824–36826 | DATA-ONLY | S | C-XML |
| glimmer cap mushroom · 3918 | DATA-ONLY | S | C-XML |
| glimmer cap mushrooms · 3919 | DATA-ONLY | S | C-XML |
| glistening stone · 19808–19810 | DATA-ONLY | S | C-XML |
| glistening stone floor · 25427–25439 | DATA-ONLY | S | C-XML |
| glistening wall · 25440–25443 | DATA-ONLY | S | C-XML |
| glob of grease · 9147 | DATA-ONLY | S | C-XML |
| globe · 4056 | DATA-ONLY | S | C-XML |
| globe of the Tibian world · 21503 | DATA-ONLY | S | C-XML |
| gloomy cy press · 19729 | DATA-ONLY | S | C-XML |
| gloomy cypress · 19737 | DATA-ONLY | S | C-XML |
| glooth data machine · 21846–21849 | DATA-ONLY | S | C-XML |
| glooth extractor · 21817 | DATA-ONLY | S | C-XML |
| glowing · 23214–23222 | DATA-ONLY | S | C-XML |
| glowing dirt · 23154–23162 | DATA-ONLY | S | C-XML |
| glowing fruit · 18895–18898 | DATA-ONLY | S | C-XML |
| glowing ice cube · 19247 | DATA-ONLY | S | C-XML |
| glowing key fragment · 27265–27266 | DATA-ONLY | S | C-XML |
| glowing mushroom · 16097 | DATA-ONLY | S | C-XML |
| glowing rubbish amulet · 25297 | DATA-ONLY | S | C-XML |
| glowing sign · 51782–51785 | DATA-ONLY | S | X-XML |
| glowing skull pillar · 7059 | DATA-ONLY | S | C-XML |
| glowing switch · 10145–10146 | DATA-ONLY | S | C-XML |
| glue dispenser · 9161 | DATA-ONLY | S | C-XML |
| gnome baby · 44518–44520 | DATA-ONLY | S | C-APP |
| gnome pick · 36715 | DATA-ONLY | S | C-XML |
| gnome shovel · 36981 | DATA-ONLY | S | C-XML |
| gnomish lava fishing rod · 36605 | DATA-ONLY | S | C-XML |
| gnomish sanitizer · 36703–36705 | DATA-ONLY | S | C-XML |
| gnomish spore gatherer · 15817–15821 | DATA-ONLY | S | C-XML |
| gnomish stonesmasher · 36600 | DATA-ONLY | S | C-XML |
| goblin bone key · 22682 | DATA-ONLY | S | C-XML |
| god flowers · 9231 | DATA-ONLY | S | C-XML |
| goddess statue · 9448–9451 | DATA-ONLY | S | C-XML |
| gold blossom · 3886–3887 | DATA-ONLY | S | C-XML |
| gold nugget · 27488 | DATA-ONLY | S | C-XML |
| gold vein · 27277–27282 | DATA-ONLY | S | C-XML |
| golden anchor · 13941–13942 | DATA-ONLY | S | C-XML |
| golden belt · 54359 | DATA-ONLY | S | X-XML |
| golden blessed shield · 36994 | DATA-ONLY | S | C-XML |
| golden crown · 32925 | DATA-ONLY | S | C-XML |
| golden dome · 30647–30650 | DATA-ONLY | S | C-XML |
| golden Fafnar trophy · 9626 | DATA-ONLY | S | C-XML |
| golden falcon · 8148, 8175 | DATA-ONLY | S | C-XML |
| golden goblet · 7369, 22868 | DATA-ONLY | S | C-XML |
| golden hand · 38650 | DATA-ONLY | S | C-XML |
| golden hand mirror · 36875 | DATA-ONLY | S | C-XML |
| golden horned helmet · 37164 | DATA-ONLY | S | C-XML |
| golden idol of Tukh · 30206, 31164 | DATA-ONLY | S | C-XML |
| golden idol of Tukh that is brand-new · 29300 | DATA-ONLY | S | C-XML |
| golden magic longsword · 34331 | DATA-ONLY | S | C-XML |
| golden newspaper · 8153 | DATA-ONLY | S | C-XML |
| golden ornament · 8333–8335, 8391–8403, 8421–8424, 8437–8452, 12439–12440 | DATA-ONLY | S | C-XML |
| golden path · 24042 | DATA-ONLY | S | C-XML |
| golden quartzes · 22361 | DATA-ONLY | S | C-XML |
| golden raid token · 19082 | DATA-ONLY | S | C-XML |
| golden rune emblem · 11604, 11606, 11608, 11610, 11612, 11614, 11616, 11618, 11620, 11622, 11624, 11626, 11628, 11630, 11632, 11634, 11636, 11638, 11640, 11642, 11644, 11646, 11648, 11650 | DATA-ONLY | S | C-XML |
| golden scorpion · 12467–12468 | DATA-ONLY | S | C-XML |
| golden scorpion pendant · 12542 | DATA-ONLY | S | C-XML |
| golden statue · 17341–17344 | DATA-ONLY | S | C-XML |
| golden sun · 29338–29339, 30118–30119 | DATA-ONLY | S | C-XML |
| golden symbol of Suon · 27499 | DATA-ONLY | S | C-XML |
| golden tiger coin · 43735 | DATA-ONLY | S | C-XML |
| golden warlord sword · 38642 | DATA-ONLY | S | C-XML |
| goldfish bowl · 7938 | DATA-ONLY | S | C-XML |
| golem part · 9233 | DATA-ONLY | S | C-XML |
| gong · 25768 | DATA-ONLY | S | C-XML |
| Goromaphone · 26085–26086 | DATA-ONLY | S | C-XML |
| gothic stone room divider · 53628 | DATA-ONLY | S | C-APP |
| gourd · 22651 | DATA-ONLY | S | C-XML |
| grained stone · 22271–22277 | DATA-ONLY | S | C-XML |
| granite pillar · 30625, 30646 | DATA-ONLY | S | C-XML |
| grappling hook · 5800 | DATA-ONLY | S | C-XML |
| grass · 106, 293, 304, 307–315, 407, 618, 937, 4434–4456, 4515–4542, 4556–4558, 4603–4608, 4745–4746, 4773–4784, 6215, 6218, 7761, 16865, 21967, 22348–22354, 22362–22385, 22874, 22880, 24839, 31326, 31337–31338 | DATA-ONLY | S | C-XML |
| grass archway · 1593–1594 | DATA-ONLY | S | C-XML |
| grass mat · 2511–2518 | DATA-ONLY | S | C-XML |
| grass roof · 6159–6171 | DATA-ONLY | S | C-XML |
| grass wall · 1585–1587, 1589–1590, 1592 | DATA-ONLY | S | C-XML |
| grass wall window · 1588, 1591 | DATA-ONLY | S | C-XML |
| grave · 134, 30007 | DATA-ONLY | S | C-XML |
| grave flower extract · 32603 | DATA-ONLY | S | C-XML |
| grave flowers · 22873 | DATA-ONLY | S | C-XML |
| grave stone · 1980–1982, 19140–19141 | DATA-ONLY | S | C-XML |
| gravel · 4543–4555, 4559–4568, 4584 | DATA-ONLY | S | C-XML |
| gravel and chalk in a bucket · 20169 | DATA-ONLY | S | C-XML |
| gravestone chair · 45319–45321 | DATA-ONLY | S | C-APP |
| gravestone table · 45329–45330 | DATA-ONLY | S | C-APP |
| gray sand · 19271–19302, 19550–19557 | DATA-ONLY | S | C-XML |
| greasy stone · 12421, 12727, 22684 | DATA-ONLY | S | C-XML |
| greasy wool · 31725 | DATA-ONLY | S | C-XML |
| greedy maw · 33890 | DATA-ONLY | S | C-XML |
| green 25 years balloon · 37350 | DATA-ONLY | S | C-XML |
| green balloon · 37214 | DATA-ONLY | S | C-XML |
| green cake carpet · 37288 | DATA-ONLY | S | C-XML |
| green carpet · 5577–5585 | DATA-ONLY | S | C-XML |
| green crystal rods · 14950 | DATA-ONLY | S | C-XML |
| green crystal stalagmite · 14940–14942, 16168 | DATA-ONLY | S | C-XML |
| green crystals · 14951, 14953–14954 | DATA-ONLY | S | C-XML |
| green fireworks · 37260–37261 | DATA-ONLY | S | C-XML |
| green fireworks rocket · 30211 | DATA-ONLY | S | C-XML |
| green fountain bush · 3750 | DATA-ONLY | S | C-XML |
| green gingerbread heart · 32066 | DATA-ONLY | S | C-XML |
| green leaves · 25339–25347 | DATA-ONLY | S | C-XML |
| green lever · 21127 | DATA-ONLY | S | C-XML |
| green light · 21217 | DATA-ONLY | S | C-XML |
| green pit demon · 23490 | DATA-ONLY | S | C-XML |
| green powder · 6549 | DATA-ONLY | S | C-XML |
| green rubber duck · 53176 | DATA-ONLY | S | G-APP |
| green seating area · 28146–28165 | DATA-ONLY | S | C-XML |
| green skull · 37341 | DATA-ONLY | S | C-XML |
| green tapestry · 2645–2646 | DATA-ONLY | S | C-XML |
| green Tibia carpet · 37295 | DATA-ONLY | S | C-XML |
| green tome · 2849 | DATA-ONLY | S | C-XML |
| green wig bush · 3747 | DATA-ONLY | S | C-XML |
| green worm-away · 52996 | DATA-ONLY | S | G-APP |
| grey stones · 25112–25113 | DATA-ONLY | S | C-XML |
| grey tome · 2851 | DATA-ONLY | S | C-XML |
| grille · 22750 | DATA-ONLY | S | C-XML |
| grime · 20624–20628, 20636–20639, 20901–20904, 20917–20920 | DATA-ONLY | S | C-XML |
| grimy wooden plank · 16484–16497, 16622–16637, 34220 | DATA-ONLY | S | C-XML |
| Grodrik&#x27;s favourite axe · 9142 | DATA-ONLY | S | C-XML |
| grotto · 13594, 13596–13645 | DATA-ONLY | S | C-XML |
| groud · 10180 | DATA-ONLY | S | C-XML |
| ground · 10548–10577, 10773–10796, 10819–10822, 33740–33751 | DATA-ONLY | S | C-XML |
| grovebeast figurine · 51754 | DATA-ONLY | S | C-APP |
| growing birch · 23816 | DATA-ONLY | S | C-XML |
| gryphon egg shell · 31363 | DATA-ONLY | S | C-XML |
| gryphon nest · 31626–31630 | DATA-ONLY | S | C-XML |
| guarded crystal sphere · 49948, 50227 | DATA-ONLY | S | X-XML |
| guidon · 29342–29343 | DATA-ONLY | S | C-XML |
| guilt · 25774 | DATA-ONLY | S | C-XML |
| hairy violet · 10865 | DATA-ONLY | S | C-XML |
| half burnt scroll · 31365 | DATA-ONLY | S | C-XML |
| half empty picture album · 37303–37305 | DATA-ONLY | S | C-XML |
| half-buried face · 20031–20032, 20035–20036, 20039, 20041, 20043–20044, 27302–27305 | DATA-ONLY | S | C-XML |
| hallowed bonepile · 19087 | DATA-ONLY | S | C-XML |
| Halls of Hope picture · 37321 | DATA-ONLY | S | C-XML |
| ham · 31980 | DATA-ONLY | S | C-XML |
| hammer of carving · 23323–23326, 23647–23649 | DATA-ONLY | S | C-XML |
| hammer of mayhem · 23228, 23238, 23248, 23258, 23592–23594 | DATA-ONLY | S | C-XML |
| hammer of remedy · 23283–23286, 23623, 23625, 23627 | DATA-ONLY | S | C-XML |
| hand · 33278–33279 | DATA-ONLY | S | C-XML |
| hand auger · 31334 | DATA-ONLY | S | C-XML |
| hand made stairs · 11707, 11709 | DATA-ONLY | S | C-XML |
| hand of odd · 28187 | DATA-ONLY | S | C-XML |
| hand plant · 9955–9956 | DATA-ONLY | S | C-XML |
| hand puppets · 9189 | DATA-ONLY | S | C-XML |
| handful of marzipan carrots · 48582 | DATA-ONLY | S | C-APP |
| handwritten message · 38934 | DATA-ONLY | S | C-XML |
| hanging deer · 11832, 11834 | DATA-ONLY | S | C-XML |
| hanging fur · 11835–11836 | DATA-ONLY | S | C-XML |
| hanging lamp · 30962 | DATA-ONLY | S | C-XML |
| hanging sabre · 30966, 31151 | DATA-ONLY | S | C-XML |
| hanging shield · 30967, 31152 | DATA-ONLY | S | C-XML |
| hanging Sun disk · 30968–30971, 31153–31156 | DATA-ONLY | S | C-XML |
| hanging wolf · 11831, 11833 | DATA-ONLY | S | C-XML |
| hard-boiled hydra egg · 33947 | DATA-ONLY | S | C-XML |
| hardened eldritch floor · 36344–36362 | DATA-ONLY | S | C-XML |
| harpist · 37234–37235 | DATA-ONLY | S | C-XML |
| harvestable crystals · 27505–27506 | DATA-ONLY | S | C-XML |
| hat for Eclesius · 9127–9129 | DATA-ONLY | S | C-XML |
| haunch of boar · 31996 | DATA-ONLY | S | C-XML |
| hawser · 4977–4986, 4997–5000, 6391 | DATA-ONLY | S | C-XML |
| head of Abyssador · 16231 | DATA-ONLY | S | C-XML |
| head of Deathstrike · 16235 | DATA-ONLY | S | C-XML |
| head of Gnomevil · 16239 | DATA-ONLY | S | C-XML |
| healing rune for druids · 17113 | DATA-ONLY | S | C-XML |
| heap of sand · 968–969, 7586–7587 | DATA-ONLY | S | C-XML |
| heated crystal · 39168 | DATA-ONLY | S | C-XML |
| heavily rusted helmet · 8906 | DATA-ONLY | S | C-XML |
| heavy anvil · 22308–22309 | DATA-ONLY | S | C-XML |
| heavy ball · 10340 | DATA-ONLY | S | C-XML |
| heavy wooden chair · 8519–8522 | DATA-ONLY | S | C-XML |
| hedge · 18436–18441, 18911 | DATA-ONLY | S | C-XML |
| Heliodor&#x27;s scrolls · 43969 | DATA-ONLY | S | C-APP |
| hero statue · 2027 | DATA-ONLY | S | C-XML |
| hieroglyph banner · 12435–12436 | DATA-ONLY | S | C-XML |
| hieroglyphs · 12443–12444 | DATA-ONLY | S | C-XML |
| high grass · 9997–9999, 10098 | DATA-ONLY | S | C-XML |
| hippo · 31361–31362 | DATA-ONLY | S | C-XML |
| hireling name change scroll · 29948 | DATA-ONLY | S | C-XML |
| hireling sex change rune · 29949 | DATA-ONLY | S | C-XML |
| hive claw · 13215–13218 | DATA-ONLY | S | C-XML |
| hive floor · 13227–13267, 13269–13271, 13978 | DATA-ONLY | S | C-XML |
| hive gate · 13273–13294 | DATA-ONLY | S | C-XML |
| hive pillar · 12926–12930 | DATA-ONLY | S | C-XML |
| hive pore · 14171 | DATA-ONLY | S | C-XML |
| hive structure · 12851–12877, 12880–12901, 12906–12925, 12931–12934, 12939–12960, 12962–12978, 12981–13018 | DATA-ONLY | S | C-XML |
| hive structure · 13019–13038, 13055–13082, 13170–13184, 13203–13214, 13219–13226 | DATA-ONLY | S | C-XML |
| hivecomb floor · 13324–13334, 13400, 13943–13953, 13955–13967 | DATA-ONLY | S | C-XML |
| hoard of cursed gold · 21750, 21914–21931 | DATA-ONLY | S | C-XML |
| hoard of dragon gold · 21964 | DATA-ONLY | S | C-XML |
| hoard of gold · 13499–13512, 13551–13554 | DATA-ONLY | S | C-XML |
| hoe · 3455 | DATA-ONLY | S | C-XML |
| hole · 385, 595, 610, 967, 5731, 7515–7518, 7520–7521, 7737, 12203, 12728, 16172–16173, 17239, 19143, 19220, 20344, 21344, 21380, 28655, 43372 | DATA-ONLY | S | C-XML |
| hollow geode · 27510 | DATA-ONLY | S | C-XML |
| holy portal · 25055–25056 | DATA-ONLY | S | C-XML |
| holy soil · 943 | DATA-ONLY | S | C-XML |
| honey flower · 9226 | DATA-ONLY | S | C-XML |
| honey palm · 30418, 31375–31376 | DATA-ONLY | S | C-XML |
| honey palm bark · 31329 | DATA-ONLY | S | C-XML |
| Hopgoblin&#x27;s broken staff · 22712 | DATA-ONLY | S | C-XML |
| horn · 15827 | DATA-ONLY | S | C-XML |
| horn decoration · 9992–9994, 10022–10024 | DATA-ONLY | S | C-XML |
| hot cauldron · 9176 | DATA-ONLY | S | C-XML |
| hot geyser · 21741 | DATA-ONLY | S | C-XML |
| hourglass · 17722 | DATA-ONLY | S | C-XML |
| House Silversun&#x27;s signet ring · 22170 | DATA-ONLY | S | C-XML |
| hovering shelf · 28178–28181 | DATA-ONLY | S | C-XML |
| huge ancient stone sphere · 50131 | DATA-ONLY | S | X-XML |
| huge brown mushroom · 15137–15140, 16248 | DATA-ONLY | S | C-XML |
| huge cauldron · 12114–12122, 12139, 12301–12302 | DATA-ONLY | S | C-XML |
| huge fly agaric · 25383–25384 | DATA-ONLY | S | C-XML |
| huge lily pad · 38174–38227 | DATA-ONLY | S | C-XML |
| huge lilypad · 39763 | DATA-ONLY | S | C-XML |
| huge red crystal · 15165–15188 | DATA-ONLY | S | C-XML |
| huge telescope · 750 | DATA-ONLY | S | C-XML |
| huge twilight morel · 25389–25390 | DATA-ONLY | S | C-XML |
| human remains · 3133 | DATA-ONLY | S | C-XML |
| huntress statue · 2104–2107 | DATA-ONLY | S | C-XML |
| husky · 7268–7271 | DATA-ONLY | S | C-XML |
| hyaena statue · 12465–12466 | DATA-ONLY | S | C-XML |
| hydra balloon · 37226 | DATA-ONLY | S | C-XML |
| hydra statue · 7588–7591 | DATA-ONLY | S | C-XML |
| hydra&#x27;s nest · 5676 | DATA-ONLY | S | C-XML |
| ice · 800, 6683–6686, 6695–6718, 6763–6767, 6869–6881, 6925–6937, 6939–6952, 7060–7061, 7107, 7110–7120, 7145–7157, 7740, 30215, 30218, 30273 | DATA-ONLY | S | C-XML |
| ice cube · 7741 | DATA-ONLY | S | C-XML |
| ice floor · 6967, 29000–29021 | DATA-ONLY | S | C-XML |
| ice flower · 29973–29974 | DATA-ONLY | S | C-XML |
| ice flowers · 29971–29972 | DATA-ONLY | S | C-XML |
| ice ground · 30222 | DATA-ONLY | S | C-XML |
| ice hut · 6750–6756 | DATA-ONLY | S | C-XML |
| ice portal · 25057–25058 | DATA-ONLY | S | C-XML |
| ice stone · 30220–30221 | DATA-ONLY | S | C-XML |
| ice stone floor · 15785, 15834–15845 | DATA-ONLY | S | C-XML |
| ice wall · 6728–6738 | DATA-ONLY | S | C-XML |
| ice-covered certificate of ancestry · 52586 | DATA-ONLY | S | X-XML |
| ichor thistle · 19772 | DATA-ONLY | S | C-XML |
| icicle chisel · 39578 | DATA-ONLY | S | C-XML |
| icicles · 6966 | DATA-ONLY | S | C-XML |
| icy bone claw · 15767–15770 | DATA-ONLY | S | C-XML |
| icy bone railing · 15747–15751 | DATA-ONLY | S | C-XML |
| icy bones · 15719–15741, 15754–15757, 15759–15766, 15790–15791 | DATA-ONLY | S | C-XML |
| icy mammoth ear · 15778–15779 | DATA-ONLY | S | C-XML |
| icy mammoth head · 15780–15781 | DATA-ONLY | S | C-XML |
| icy mammoth horn · 15774–15777 | DATA-ONLY | S | C-XML |
| icy mammoth trunk · 15782–15784 | DATA-ONLY | S | C-XML |
| icy mountain · 6719–6727, 6761–6762, 6768–6772 | DATA-ONLY | S | C-XML |
| icy skull · 15752–15753 | DATA-ONLY | S | C-XML |
| icy wall · 15758, 15771–15773 | DATA-ONLY | S | C-XML |
| idol of Tukh · 44436 | DATA-ONLY | S | C-APP |
| ignited fireworks rocket · 30329–30331 | DATA-ONLY | S | C-XML |
| illuminated book page · 50979–50981 | DATA-ONLY | S | C-APP |
| imbuing shrine · 25060–25061, 25101–25102 | DATA-ONLY | S | C-XML |
| immensely powerful crystal · 44558 | DATA-ONLY | S | C-APP |
| imortus · 12811–12812 | DATA-ONLY | S | C-XML |
| imported water pipe · 21323 | DATA-ONLY | S | C-XML |
| Impward · 12577, 12581 | DATA-ONLY | S | C-XML |
| inactive geyser · 7106 | DATA-ONLY | S | C-XML |
| inactive lava hole · 7743 | DATA-ONLY | S | C-XML |
| incantation fragment · 18933 | DATA-ONLY | S | C-XML |
| incantation scroll · 18934 | DATA-ONLY | S | C-XML |
| inert dragon head · 52873 | DATA-ONLY | S | X-XML |
| infected throne · 9899 | DATA-ONLY | S | C-XML |
| inferniarch god&#x27;s head · 49970–49978 | DATA-ONLY | S | X-XML |
| infernoid blob soul core · 53152 | DATA-ONLY | S | C-APP |
| infernoid hound soul core · 53153 | DATA-ONLY | S | C-APP |
| infernoid soul soul core · 53154 | DATA-ONLY | S | C-APP |
| infernoid spiritual soul core · 53155 | DATA-ONLY | S | C-APP |
| ink blade · 51270 | DATA-ONLY | S | X-XML |
| ink brush · 51274 | DATA-ONLY | S | X-XML |
| ink claw · 51272 | DATA-ONLY | S | X-XML |
| ink quill · 51271 | DATA-ONLY | S | X-XML |
| ink vine · 51273 | DATA-ONLY | S | X-XML |
| ink-coated sword · 51440 | DATA-ONLY | S | C-APP |
| innocent target · 15711 | DATA-ONLY | S | C-XML |
| inoperative tin lizzard · 12319 | DATA-ONLY | S | C-XML |
| inoperative uniwheel · 12800 | DATA-ONLY | S | C-XML |
| inscribed blue heart · 32172 | DATA-ONLY | S | C-XML |
| inscribed green heart · 32171 | DATA-ONLY | S | C-XML |
| inscribed red heart · 32170 | DATA-ONLY | S | C-XML |
| inscription · 30662–30663 | DATA-ONLY | S | C-XML |
| insect tarsus · 48512 | DATA-ONLY | S | C-APP |
| insectoid antenna · 13295–13296 | DATA-ONLY | S | C-XML |
| insectoid cell · 12937–12938 | DATA-ONLY | S | C-XML |
| insectoid cocoon · 13969 | DATA-ONLY | S | C-XML |
| insectoid egg · 13297–13300, 13302 | DATA-ONLY | S | C-XML |
| insectoid hive · 12961, 13039–13054 | DATA-ONLY | S | C-XML |
| insectoid hivecomb · 13312–13323 | DATA-ONLY | S | C-XML |
| insectoid meatball · 13382–13388, 13390–13396 | DATA-ONLY | S | C-XML |
| insectoid monolith · 14075 | DATA-ONLY | S | C-XML |
| insectoid pore · 10748, 13352–13367 | DATA-ONLY | S | C-XML |
| insectoid queen · 14045–14049 | DATA-ONLY | S | C-XML |
| insertion slot · 37702 | DATA-ONLY | S | C-XML |
| instable vortex · 19799–19800, 20122 | DATA-ONLY | S | C-XML |
| intermediate state · 27267 | DATA-ONLY | S | C-XML |
| interwoven moss florets · 21857 | DATA-ONLY | S | C-XML |
| intricate bash scroll · 51724 | DATA-ONLY | S | C-XML |
| intricate blockade scroll · 51725 | DATA-ONLY | S | C-XML |
| intricate cage key · 48190 | DATA-ONLY | S | C-XML |
| intricate chop scroll · 51726 | DATA-ONLY | S | C-XML |
| intricate cloud fabric scroll · 51727 | DATA-ONLY | S | C-XML |
| intricate cobra shrine · 30989 | DATA-ONLY | S | C-XML |
| intricate demon presence scroll · 51728 | DATA-ONLY | S | C-XML |
| intricate dragon hide scroll · 51729 | DATA-ONLY | S | C-XML |
| intricate electrify scroll · 51730 | DATA-ONLY | S | C-XML |
| intricate epiphany scroll · 51731 | DATA-ONLY | S | C-XML |
| intricate featherweight scroll · 51732 | DATA-ONLY | S | C-XML |
| intricate frost scroll · 51733 | DATA-ONLY | S | C-XML |
| intricate lich shroud scroll · 51734 | DATA-ONLY | S | C-XML |
| intricate ornaments · 49916–49931 | DATA-ONLY | S | X-XML |
| intricate precision scroll · 51735 | DATA-ONLY | S | C-XML |
| intricate punch scroll · 51736 | DATA-ONLY | S | C-XML |
| intricate quara scale scroll · 51737 | DATA-ONLY | S | C-XML |
| intricate reap scroll · 51738 | DATA-ONLY | S | C-XML |
| intricate relief of a pine cone · 49818–49821 | DATA-ONLY | S | X-XML |
| intricate scorch scroll · 51739 | DATA-ONLY | S | C-XML |
| intricate slash scroll · 51740 | DATA-ONLY | S | C-XML |
| intricate snake skin scroll · 51741 | DATA-ONLY | S | C-XML |
| intricate strike scroll · 51742 | DATA-ONLY | S | C-XML |
| intricate swiftness scroll · 51743 | DATA-ONLY | S | C-XML |
| intricate vampirism scroll · 51744 | DATA-ONLY | S | C-XML |
| intricate venom scroll · 51745 | DATA-ONLY | S | C-XML |
| intricate vibrancy scroll · 51746 | DATA-ONLY | S | C-XML |
| intricate void scroll · 51747 | DATA-ONLY | S | C-XML |
| iron case · 11100 | DATA-ONLY | S | C-XML |
| iron construction · 5026 | DATA-ONLY | S | C-XML |
| iron floor · 8276–8290, 8886 | DATA-ONLY | S | C-XML |
| iron maiden · 5473–5474 | DATA-ONLY | S | C-XML |
| iron pillar · 5025 | DATA-ONLY | S | C-XML |
| iron ring · 20245–20246 | DATA-ONLY | S | C-XML |
| iron token · 22720 | DATA-ONLY | S | C-XML |
| iron wall · 8291–8307, 8347–8350, 31449, 37703 | DATA-ONLY | S | C-XML |
| irrigation funnel · 21833 | DATA-ONLY | S | C-XML |
| item pile · 27321–27322 | DATA-ONLY | S | C-XML |
| jade amulet · 20342 | DATA-ONLY | S | C-XML |
| jade dragon head · 51976, 52874 | DATA-ONLY | S | X-XML |
| jade ornament · 11038 | DATA-ONLY | S | C-XML |
| jade ornaments · 11016–11026 | DATA-ONLY | S | C-XML |
| jade plant · 9816 | DATA-ONLY | S | C-XML |
| jade spike plant · 9815 | DATA-ONLY | S | C-XML |
| jade Zaoan bishop · 18329, 31272 | DATA-ONLY | S | C-XML |
| jade Zaoan king · 18328, 31271 | DATA-ONLY | S | C-XML |
| jade Zaoan knight · 18330, 31273 | DATA-ONLY | S | C-XML |
| jade Zaoan pawn · 18332, 31275 | DATA-ONLY | S | C-XML |
| jade Zaoan queen · 18327, 31270 | DATA-ONLY | S | C-XML |
| jade Zaoan rook · 18331, 31274 | DATA-ONLY | S | C-XML |
| jagged stones · 1006, 1090, 7480–7492, 7503–7506 | DATA-ONLY | S | C-XML |
| jammed sewer grate · 21221 | DATA-ONLY | S | C-XML |
| jar of blue colour · 51079 | DATA-ONLY | S | C-APP |
| jar of honey · 31332 | DATA-ONLY | S | C-XML |
| jar of red colour · 51078 | DATA-ONLY | S | C-APP |
| jester staff · 895 | DATA-ONLY | S | C-XML |
| joss stick · 27839 | DATA-ONLY | S | C-XML |
| Journal Shield · 26948, 28887 | DATA-ONLY | S | C-XML |
| jug · 7244 | DATA-ONLY | S | C-XML |
| jug of embalming fluid · 8761 | DATA-ONLY | S | C-XML |
| jug of gold lye · 44435 | DATA-ONLY | S | C-APP |
| juice squeezer · 5865 | DATA-ONLY | S | C-XML |
| juicy root · 21104–21105 | DATA-ONLY | S | C-XML |
| Julius&#x27; map · 8200 | DATA-ONLY | S | C-XML |
| jungle crown plant · 3749 | DATA-ONLY | S | C-XML |
| jungle dweller bush · 3744 | DATA-ONLY | S | C-XML |
| jungle grass · 1019, 1054–1065, 7748, 10197 | DATA-ONLY | S | C-XML |
| jungle maw · 3944–3945 | DATA-ONLY | S | C-XML |
| jungle moa nest · 39133 | DATA-ONLY | S | C-XML |
| jungle rose · 3879 | DATA-ONLY | S | C-XML |
| jungle umbrella plant · 3755–3760 | DATA-ONLY | S | C-XML |
| jungle vines · 3804–3808 | DATA-ONLY | S | C-XML |
| juniper tree · 22293 | DATA-ONLY | S | C-XML |
| jutty · 8723–8730 | DATA-ONLY | S | C-XML |
| kelp · 5420 | DATA-ONLY | S | C-XML |
| key · 54262 | DATA-ONLY | S | X-XML |
| kidney table · 17367 | DATA-ONLY | S | C-XML |
| knight pedestal · 44638 | DATA-ONLY | S | C-XML |
| knight pedestal · 54390 | DATA-ONLY | S | X-XML |
| krailos · 21393 | DATA-ONLY | S | C-XML |
| label · 31321 | DATA-ONLY | S | C-XML |
| ladder · 433, 482–483, 1948, 1968, 7771, 9116, 12799, 28656, 31262, 33770, 34243, 48493–48494, 50122–50123 | DATA-ONLY | S | C-XML |
| ladder · 50564 | DATA-ONLY | S | X-XML |
| ladder rung · 20469–20475, 20488–20489 | DATA-ONLY | S | C-XML |
| lady in the fog plant · 3692 | DATA-ONLY | S | C-XML |
| lamassu statue · 30674–30683 | DATA-ONLY | S | C-XML |
| laminaria · 13680–13681 | DATA-ONLY | S | C-XML |
| lamp · 10478–10479, 10489–10493, 10507, 11051–11052, 12431–12434, 13651–13654, 13659–13666, 20095–20098, 20126, 20130 | DATA-ONLY | S | C-XML |
| lampion tree · 25408–25409 | DATA-ONLY | S | C-XML |
| lampions · 13897–13900, 13907, 13910–13912 | DATA-ONLY | S | C-XML |
| lance · 5854–5855, 10043–10045 | DATA-ONLY | S | C-XML |
| lapis-crested vase · 21936, 31259 | DATA-ONLY | S | C-XML |
| large amphora · 21945 | DATA-ONLY | S | C-XML |
| large berg crystals · 19310–19313 | DATA-ONLY | S | C-XML |
| large blue crystal · 14972–14973, 15319, 15467, 16169 | DATA-ONLY | S | C-XML |
| large boletus mushroom · 15130–15131 | DATA-ONLY | S | C-XML |
| large book · 11440–11442 | DATA-ONLY | S | C-XML |
| large branch · 6181–6188, 6422–6429 | DATA-ONLY | S | C-XML |
| large caldron · 31284–31287 | DATA-ONLY | S | C-XML |
| large candelabrum · 8523 | DATA-ONLY | S | C-XML |
| large canvas · 31053–31055, 31057–31059 | DATA-ONLY | S | C-XML |
| large cauldron · 2004–2011, 22255–22258 | DATA-ONLY | S | C-XML |
| large coral · 13688, 39560 | DATA-ONLY | S | C-XML |
| large crystal · 7805–7808, 8776, 15713–15716, 15809–15815, 19303 | DATA-ONLY | S | C-XML |
| large crystal plate · 39532 | DATA-ONLY | S | C-XML |
| large crystal teleporter · 19243, 19387 | DATA-ONLY | S | C-XML |
| large decorative mushroom · 15156–15157 | DATA-ONLY | S | C-XML |
| large fallen crystal · 14943–14948 | DATA-ONLY | S | C-XML |
| large fossil volute · 13155 | DATA-ONLY | S | C-XML |
| large fungus stipe · 15134 | DATA-ONLY | S | C-XML |
| large gem · 8646–8650 | DATA-ONLY | S | C-XML |
| large glowing amethyst · 24936 | DATA-ONLY | S | C-XML |
| large glowing emerald · 24933 | DATA-ONLY | S | C-XML |
| large glowing ruby · 24934 | DATA-ONLY | S | C-XML |
| large glowing sapphire · 24935 | DATA-ONLY | S | C-XML |
| large harvestable crystals · 27503–27504 | DATA-ONLY | S | C-XML |
| large hole · 874, 7522–7524, 8144 | DATA-ONLY | S | C-XML |
| large mouldered bench · 25672–25681 | DATA-ONLY | S | C-XML |
| large obelisk · 47367, 47379 | DATA-ONLY | S | C-XML |
| large obelisk · 49174–49175 | DATA-ONLY | S | C-APP |
| large pearl flower · 3901–3902, 3921 | DATA-ONLY | S | C-XML |
| large pile of bones · 10336, 10434–10437, 22626 | DATA-ONLY | S | C-XML |
| large pile of various bones · 20179–20180 | DATA-ONLY | S | C-XML |
| large pillar with a lock · 29352 | DATA-ONLY | S | C-XML |
| large seashell · 197, 21798–21799, 39127–39130 | DATA-ONLY | S | C-XML |
| large seashell · 43810 | DATA-ONLY | S | X-XML |
| large snowball · 30219 | DATA-ONLY | S | C-XML |
| large spider web · 12747–12762, 12765–12781 | DATA-ONLY | S | C-XML |
| large spongy mushroom · 15136 | DATA-ONLY | S | C-XML |
| large sticky mushroom · 15133, 15135 | DATA-ONLY | S | C-XML |
| large stone carving · 505–512 | DATA-ONLY | S | C-XML |
| large throne · 5915–5916 | DATA-ONLY | S | C-XML |
| large totem pole · 2300, 22328–22333 | DATA-ONLY | S | C-XML |
| large training log · 50143 | DATA-ONLY | S | X-XML |
| large trunk · 6085 | DATA-ONLY | S | C-XML |
| large used amphora kit · 23460 | DATA-ONLY | S | C-XML |
| large vortex · 19803 | DATA-ONLY | S | C-XML |
| large weathered bench · 25662–25671 | DATA-ONLY | S | C-XML |
| large well · 8672–8679, 8685–8688 | DATA-ONLY | S | C-XML |
| large window · 8805–8811 | DATA-ONLY | S | C-XML |
| large wooden cone · 24084–24087 | DATA-ONLY | S | C-XML |
| Last Planegazer · 27617 | DATA-ONLY | S | C-XML |
| lattice · 20941–20948 | DATA-ONLY | S | C-XML |
| lava · 727–730, 2144, 8969, 14100–14111, 14141, 21477–21482, 21484–21499, 22675, 27727, 39195–39200 | DATA-ONLY | S | C-XML |
| lava fountain · 5074–5075 | DATA-ONLY | S | C-XML |
| lava hole · 390–391, 20237–20238, 39563, 39565 | DATA-ONLY | S | C-XML |
| lava stream · 14113–14132, 14144–14151, 15690–15691 | DATA-ONLY | S | C-XML |
| lava wall · 1441–1449, 5011–5012 | DATA-ONLY | S | C-XML |
| lazyfairy · 39537 | DATA-ONLY | S | C-XML |
| leaf basket · 12645 | DATA-ONLY | S | C-XML |
| leaf wreath · 9675 | DATA-ONLY | S | C-XML |
| leaves · 10195, 11770–11785, 12632–12634, 13754–13769, 18515–18532, 19061–19062, 38023–38024 | DATA-ONLY | S | C-XML |
| lederhosen · 32097 | DATA-ONLY | S | C-XML |
| leech jar · 50222 | DATA-ONLY | S | C-APP |
| leech terrarium · 50224 | DATA-ONLY | S | C-APP |
| leechbloom · 10864 | DATA-ONLY | S | C-XML |
| legs of Deathstrike · 16233 | DATA-ONLY | S | C-XML |
| legs of Gnomevil · 16237 | DATA-ONLY | S | C-XML |
| lemonade cask · 2522 | DATA-ONLY | S | C-XML |
| letter · 40518 | DATA-ONLY | S | C-APP |
| letter to Eremo · 6113 | DATA-ONLY | S | C-XML |
| lever · 2772–2773, 8911–8914, 9110–9111, 9125–9126, 21290, 27493, 30408–30415, 36709–36710, 39511–39512 | DATA-ONLY | S | C-XML |
| ley triangulator · 44677 | DATA-ONLY | S | C-APP |
| liana · 3809–3848 | DATA-ONLY | S | C-XML |
| lianas · 38675–38676, 38678, 38681–38703 | DATA-ONLY | S | C-XML |
| liane · 1595–1596 | DATA-ONLY | S | C-XML |
| lift · 19200 | DATA-ONLY | S | C-XML |
| light stone shower rune · 21434 | DATA-ONLY | S | C-XML |
| lightest missile rune · 21432 | DATA-ONLY | S | C-XML |
| lightsource · 15528–15531 | DATA-ONLY | S | C-XML |
| lily pads · 38055–38060, 38108–38111, 38228–38232, 38504–38521, 38881–38894 | DATA-ONLY | S | C-XML |
| lilypad table · 45502 | DATA-ONLY | S | C-APP |
| limb tree · 38824 | DATA-ONLY | S | C-XML |
| limestone pedestal · 9296–9300, 9592 | DATA-ONLY | S | C-XML |
| limestone pillar · 9280–9285 | DATA-ONLY | S | C-XML |
| limestone railing · 9272–9273, 9276, 9279, 9624 | DATA-ONLY | S | C-XML |
| limestone wall · 9259–9269, 9286–9289, 9293–9295 | DATA-ONLY | S | C-XML |
| limestone window · 9569–9570 | DATA-ONLY | S | C-XML |
| linen · 240–252, 267 | DATA-ONLY | S | C-XML |
| lion flags · 34171–34172 | DATA-ONLY | S | C-XML |
| lion mosaic · 34217–34218 | DATA-ONLY | S | C-XML |
| lion ring · 34080 | DATA-ONLY | S | C-XML |
| lion statue · 33093–33096, 34015, 34081, 34256–34257 | DATA-ONLY | S | C-XML |
| lion trophy · 2683–2684 | DATA-ONLY | S | C-XML |
| lion&#x27;s mane flower · 21388 | DATA-ONLY | S | C-XML |
| lit candelabrum · 2927 | DATA-ONLY | S | C-XML |
| lit candle · 17415, 17418 | DATA-ONLY | S | C-XML |
| lit candlestick · 52830 | DATA-ONLY | S | X-XML |
| lit crystal lamp · 16095 | DATA-ONLY | S | C-XML |
| lit glowing mushroom · 16098 | DATA-ONLY | S | C-XML |
| lit hanging lamp · 30963 | DATA-ONLY | S | C-XML |
| lit rift lamp · 22735 | DATA-ONLY | S | C-XML |
| lit small lamp · 9060 | DATA-ONLY | S | C-XML |
| lit torch · 34016 | DATA-ONLY | S | C-XML |
| lit torch · 54610 | DATA-ONLY | S | X-XML |
| lit torch bearer · 2929, 2931, 2941, 2943 | DATA-ONLY | S | C-XML |
| lit wall lamp · 8832–8835, 30961, 31158 | DATA-ONLY | S | C-XML |
| little adventurer doll · 22120–22121 | DATA-ONLY | S | C-XML |
| lizard commander soul core · 53151 | DATA-ONLY | S | C-APP |
| lizard executioner soul core · 53150 | DATA-ONLY | S | C-APP |
| lizard henchman soul core · 53147 | DATA-ONLY | S | C-APP |
| lizard magician soul core · 53148 | DATA-ONLY | S | C-APP |
| lizard statue · 2070–2073, 9807–9808 | DATA-ONLY | S | C-XML |
| lizard swordmaster soul core · 53149 | DATA-ONLY | S | C-APP |
| lizard weapon rack · 10062–10067 | DATA-ONLY | S | C-XML |
| lizard weapon rack kit · 10209 | DATA-ONLY | S | C-XML |
| lizards tongue bush · 3748 | DATA-ONLY | S | C-XML |
| locker · 3497–3500 | DATA-ONLY | S | C-XML |
| loom · 32588 | DATA-ONLY | S | C-XML |
| loose prayer beads · 54360 | DATA-ONLY | S | X-XML |
| loose stone pile · 7749, 19157 | DATA-ONLY | S | C-XML |
| loot bag · 11698 | DATA-ONLY | S | C-XML |
| loremaster doll · 25632–25634 | DATA-ONLY | S | C-XML |
| lost rope · 21375 | DATA-ONLY | S | C-XML |
| lots · 32096 | DATA-ONLY | S | C-XML |
| love elixir · 33892–33893 | DATA-ONLY | S | C-XML |
| love flower · 3662 | DATA-ONLY | S | C-XML |
| low cave fence · 44133 | DATA-ONLY | S | C-APP |
| low cave mural · 44125 | DATA-ONLY | S | C-APP |
| low cave panel · 44129 | DATA-ONLY | S | C-APP |
| low cave rampart · 44137 | DATA-ONLY | S | C-APP |
| low stone wall · 17860–17861, 17886–17887 | DATA-ONLY | S | C-XML |
| lucky clover amulet · 10476 | DATA-ONLY | S | C-XML |
| lucky dragon kit · 39695 | DATA-ONLY | S | C-XML |
| lump of clay · 11329 | DATA-ONLY | S | C-XML |
| lump of holy water dough · 8195 | DATA-ONLY | S | C-XML |
| lump of reed flour dough · 31914 | DATA-ONLY | S | C-XML |
| lump of sacred clay · 11344 | DATA-ONLY | S | C-XML |
| Luna · 36996, 36998 | DATA-ONLY | S | C-XML |
| lurking tree · 18442 | DATA-ONLY | S | C-XML |
| lush grass · 11711–11713, 11715, 11717–11730, 11740–11751, 11793–11796 | DATA-ONLY | S | C-XML |
| lush meadow · 25046, 25269–25294 | DATA-ONLY | S | C-XML |
| lush roof · 25412–25426 | DATA-ONLY | S | C-XML |
| lutenist · 37236–37237 | DATA-ONLY | S | C-XML |
| luxurious couch · 2410–2417 | DATA-ONLY | S | C-XML |
| mace of carving · 23319–23322, 23640, 23642, 23644 | DATA-ONLY | S | C-XML |
| mace of mayhem · 23227, 23237, 23247, 23257, 23589–23591 | DATA-ONLY | S | C-XML |
| mace of remedy · 23279–23282, 23619–23620, 23622 | DATA-ONLY | S | C-XML |
| maddening mushroom · 44180 | DATA-ONLY | S | C-APP |
| maelstrom of darkness · 21810 | DATA-ONLY | S | C-XML |
| magic bag of magic chests · 48475 | DATA-ONLY | S | C-APP |
| magic bookmark · 50975 | DATA-ONLY | S | C-APP |
| magic door · 17318–17321 | DATA-ONLY | S | C-XML |
| magic field · 21463 | DATA-ONLY | S | C-XML |
| magic forcefield · 5022–5023, 36973, 37065 | DATA-ONLY | S | C-XML |
| magic hat · 36978–36979 | DATA-ONLY | S | C-XML |
| magic hat · 51314 | DATA-ONLY | S | C-APP |
| magic portal · 11553–11554, 29301–29302, 35502 | DATA-ONLY | S | C-XML |
| magic portal · 35500 | DATA-ONLY | S | X-XML |
| magic sphere · 28207–28208, 28222–28226, 28713 | DATA-ONLY | S | C-XML |
| magic tree · 3613 | DATA-ONLY | S | C-XML |
| magic wall · 2129 | DATA-ONLY | S | C-XML |
| magical gas lamp · 28189 | DATA-ONLY | S | C-XML |
| magical inkwell · 127 | DATA-ONLY | S | C-XML |
| magical tree · 25397–25398 | DATA-ONLY | S | C-XML |
| magnetic monolith · 19217 | DATA-ONLY | S | C-XML |
| mailbox · 3501, 3508 | DATA-ONLY | S | C-XML |
| majestic shield · 14766–14767 | DATA-ONLY | S | C-XML |
| makeshift home · 27354–27357, 27366 | DATA-ONLY | S | C-XML |
| mammoth · 7176 | DATA-ONLY | S | C-XML |
| mammoth fur · 6978–6980 | DATA-ONLY | S | C-XML |
| mammoth skull · 6970–6971, 6974–6977 | DATA-ONLY | S | C-XML |
| mammoth totem · 6973 | DATA-ONLY | S | C-XML |
| mango · 31966 | DATA-ONLY | S | C-XML |
| mango tree · 5155–5156 | DATA-ONLY | S | C-XML |
| mangrove · 5391–5392, 5394, 5396, 5398, 38328–38330, 38435–38437, 39632–39637, 39648–39659 | DATA-ONLY | S | C-XML |
| mangrove branches · 38452–38461, 38614–38622, 39638–39641 | DATA-ONLY | S | C-XML |
| mangrove roots · 38331–38347, 38438–38451 | DATA-ONLY | S | C-XML |
| map · 5654–5657 | DATA-ONLY | S | C-XML |
| map of Tibia · 28260–28263 | DATA-ONLY | S | C-XML |
| map to the unknown · 10011 | DATA-ONLY | S | C-XML |
| marble floor · 10986, 10989, 10991, 10997–11002, 20888 | DATA-ONLY | S | C-XML |
| marble fountain · 1936–1939 | DATA-ONLY | S | C-XML |
| marble well · 1932–1935 | DATA-ONLY | S | C-XML |
| mariner&#x27;s anchor · 53288 | DATA-ONLY | S | G-APP |
| mariner&#x27;s fishing rod · 53287 | DATA-ONLY | S | G-APP |
| market · 12903 | DATA-ONLY | S | C-XML |
| market stand · 24458–24475 | DATA-ONLY | S | C-XML |
| marquee · 5205–5252 | DATA-ONLY | S | C-XML |
| marvelous ice flowers · 39579 | DATA-ONLY | S | C-XML |
| marzipan carrot · 48586 | DATA-ONLY | S | C-APP |
| mask of the defiler · 44031–44035 | DATA-ONLY | S | C-APP |
| massive metal statue · 20642–20651 | DATA-ONLY | S | C-XML |
| mast · 1748, 1769–1770, 4940–4952, 4974–4975 | DATA-ONLY | S | C-XML |
| masterpiece of a gozzler · 14695–14696 | DATA-ONLY | S | C-XML |
| masterpiece of a muse · 14691–14692 | DATA-ONLY | S | C-XML |
| matcha turtle · 48239 | DATA-ONLY | S | C-APP |
| matcha turtle recipe · 48481 | DATA-ONLY | S | C-APP |
| mathmaster shield · 14760–14761 | DATA-ONLY | S | C-XML |
| meadow star · 3888–3890 | DATA-ONLY | S | C-XML |
| meal from the beak of a night harpy · 52788 | DATA-ONLY | S | X-XML |
| Meandi · 12576, 12580 | DATA-ONLY | S | C-XML |
| meat hammer · 32010 | DATA-ONLY | S | C-XML |
| mechanism · 8615, 8618 | DATA-ONLY | S | C-XML |
| medusa skull · 14762–14763 | DATA-ONLY | S | C-XML |
| memorial · 31518–31523 | DATA-ONLY | S | C-XML |
| memory box · 19397–19398 | DATA-ONLY | S | C-XML |
| memory englitener · 31357–31360 | DATA-ONLY | S | C-XML |
| menhir · 18450–18451, 18453 | DATA-ONLY | S | C-XML |
| mermaid · 5811 | DATA-ONLY | S | C-XML |
| mermaid rubber duck · 53181 | DATA-ONLY | S | G-APP |
| Merudri grave · 50246–50247 | DATA-ONLY | S | X-XML |
| merudri writing easel · 50249 | DATA-ONLY | S | X-XML |
| message in a bottle · 5802, 20168, 28912 | DATA-ONLY | S | C-XML |
| metal fitting · 9115 | DATA-ONLY | S | C-XML |
| metal fittings · 5771–5774 | DATA-ONLY | S | C-XML |
| metal grate · 22795, 22877–22878, 31735 | DATA-ONLY | S | C-XML |
| metal hand · 8655–8656 | DATA-ONLY | S | C-XML |
| metal locker · 9160 | DATA-ONLY | S | C-XML |
| metal piece · 8715 | DATA-ONLY | S | C-XML |
| metal statue · 20728–20745, 21134–21136, 21149 | DATA-ONLY | S | C-XML |
| metal trash · 6266 | DATA-ONLY | S | C-XML |
| metal wall · 1334–1338, 1340–1344 | DATA-ONLY | S | C-XML |
| midnight dancer · 54711–54716 | DATA-ONLY | S | X-APP |
| midnight flowers · 38849–38850 | DATA-ONLY | S | C-XML |
| midnight panther doll · 21947–21948 | DATA-ONLY | S | C-XML |
| mighty demonic core essence · 50312 | DATA-ONLY | S | C-APP |
| milky azure crystal · 24108–24119 | DATA-ONLY | S | C-XML |
| mill board · 1212–1260 | DATA-ONLY | S | C-XML |
| mini NabBot · 32760–32761 | DATA-ONLY | S | C-XML |
| miniature of a domestikion · 36922 | DATA-ONLY | S | C-XML |
| miniature of a hoodinion · 36920 | DATA-ONLY | S | C-XML |
| miniature of a mearidion · 36921 | DATA-ONLY | S | C-XML |
| miniature of a murmillion · 36918 | DATA-ONLY | S | C-XML |
| miniature of a scissorion · 36919 | DATA-ONLY | S | C-XML |
| mining conveyor belt · 18431–18434 | DATA-ONLY | S | C-XML |
| mining crane · 18427–18428 | DATA-ONLY | S | C-XML |
| minotaur statue · 25300–25301, 25871–25874 | DATA-ONLY | S | C-XML |
| minotaur trophy · 2685–2686 | DATA-ONLY | S | C-XML |
| mire bough · 16383 | DATA-ONLY | S | C-XML |
| mire sprout · 3685 | DATA-ONLY | S | C-XML |
| mirror · 11251, 33782, 33784 | DATA-ONLY | S | C-XML |
| mirror image spell · 48192 | DATA-ONLY | S | C-APP |
| mirror neuron · 31349 | DATA-ONLY | S | C-XML |
| moist pillar · 13776 | DATA-ONLY | S | C-XML |
| moist stones · 13157–13160, 13647 | DATA-ONLY | S | C-XML |
| moist wall · 13083, 13085–13121, 16180–16181 | DATA-ONLY | S | C-XML |
| mold floor · 15022–15039, 15829 | DATA-ONLY | S | C-XML |
| mole hammer · 52987 | DATA-ONLY | S | G-APP |
| molten lava well · 11494–11509 | DATA-ONLY | S | C-XML |
| monk pedestal · 50308 | DATA-ONLY | S | C-XML |
| monk pedestal · 50309, 54394 | DATA-ONLY | S | X-XML |
| monkey tail · 3871 | DATA-ONLY | S | C-XML |
| monster nest · 19209 | DATA-ONLY | S | C-XML |
| monument · 2028, 19142, 24013–24014, 24926 | DATA-ONLY | S | C-XML |
| monument broken · 25198–25199 | DATA-ONLY | S | C-XML |
| monument broken wall · 23865–23872 | DATA-ONLY | S | C-XML |
| monument wall · 23981–23984, 24192 | DATA-ONLY | S | C-XML |
| moon flower · 22643 | DATA-ONLY | S | C-XML |
| moon flowers · 3654 | DATA-ONLY | S | C-XML |
| moon herb · 3686 | DATA-ONLY | S | C-XML |
| moon melon · 48197 | DATA-ONLY | S | C-APP |
| moon melon slice · 48179 | DATA-ONLY | S | C-APP |
| moon mint · 39131–39132 | DATA-ONLY | S | C-XML |
| moon sculpture · 25495–25498 | DATA-ONLY | S | C-XML |
| moon-touched dewberries · 43893 | DATA-ONLY | S | C-APP |
| moonhunter figurine · 50233 | DATA-ONLY | S | X-XML |
| moonlight ipomea&#x27;s stamen · 44008 | DATA-ONLY | S | C-APP |
| moonshine bells · 18446 | DATA-ONLY | S | C-XML |
| moonshine pearl · 39134 | DATA-ONLY | S | C-XML |
| moonsilver drift · 54235 | DATA-ONLY | S | X-XML |
| mootant armor rack · 21163 | DATA-ONLY | S | C-XML |
| morbid floor lamp · 45346–45348 | DATA-ONLY | S | C-APP |
| Morgaroth carpet · 37281 | DATA-ONLY | S | C-XML |
| mosaic · 30655–30660, 30670–30673, 36078–36083 | DATA-ONLY | S | C-XML |
| mosaik · 8799–8804 | DATA-ONLY | S | C-XML |
| moss · 8499–8500 | DATA-ONLY | S | C-XML |
| moss cap mushroom · 3908–3909 | DATA-ONLY | S | C-XML |
| mossmasher figurine · 35591 | DATA-ONLY | S | C-XML |
| mossy floor · 15040–15059, 15620–15631, 39369–39371 | DATA-ONLY | S | C-XML |
| mossy spots · 4569–4583, 15393–15398 | DATA-ONLY | S | C-XML |
| mossy stone · 1840, 1847–1850, 1876–1891 | DATA-ONLY | S | C-XML |
| mossy wall · 2714–2726, 2728–2730, 2732–2737, 5556–5559, 15060–15066, 15068–15074, 15076–15087, 15091–15097, 15101–15107, 15267–15268, 15347–15350, 15355–15389, 15392, 15408–15419, 15454–15465, 24150–24161, 24163–24168 | DATA-ONLY | S | C-XML |
| mossy wall · 24169–24186, 24188–24191 | DATA-ONLY | S | C-XML |
| mossy window · 15067, 15075 | DATA-ONLY | S | C-XML |
| mould · 7815–7820, 18591–18592 | DATA-ONLY | S | C-XML |
| mountain · 1081–1086, 1127–1128, 4457–4502, 4815–4816, 7526, 18762–18795, 20367–20372 | DATA-ONLY | S | C-XML |
| mountain ground · 9257 | DATA-ONLY | S | C-XML |
| mourning mushroom · 9896 | DATA-ONLY | S | C-XML |
| mouthpiece for a horn · 20057 | DATA-ONLY | S | C-XML |
| mucus plug · 16102 | DATA-ONLY | S | C-XML |
| mud · 10605, 12935–12936, 14238 | DATA-ONLY | S | C-XML |
| mud ball · 16402–16403 | DATA-ONLY | S | C-XML |
| mud clot · 16395, 16399, 16416–16417 | DATA-ONLY | S | C-XML |
| mud nugget · 16407–16410 | DATA-ONLY | S | C-XML |
| mud pile · 17226–17227 | DATA-ONLY | S | C-XML |
| mud sand · 10099–10110 | DATA-ONLY | S | C-XML |
| mud sand grass · 10112 | DATA-ONLY | S | C-XML |
| mud stain · 1066 | DATA-ONLY | S | C-XML |
| mud whip · 3687 | DATA-ONLY | S | C-XML |
| muddy brick wall · 17203–17204, 17207–17208, 17212, 17217–17221, 17223–17224 | DATA-ONLY | S | C-XML |
| muddy floor · 10829–10836, 16280–16299, 17238, 17666 | DATA-ONLY | S | C-XML |
| muddy mountain · 16638–16664, 16827–16861, 16863, 16869, 17260–17271, 17315 | DATA-ONLY | S | C-XML |
| muddy stone wall · 16333–16376 | DATA-ONLY | S | C-XML |
| muddy water · 10494 | DATA-ONLY | S | C-XML |
| muggy border · 25851–25862 | DATA-ONLY | S | C-XML |
| mushroom · 15700 | DATA-ONLY | S | C-XML |
| mushroom corkscrew stairs · 15144–15150 | DATA-ONLY | S | C-XML |
| mushroom house · 25331–25332, 38758–38821 | DATA-ONLY | S | C-XML |
| mushroom lamp · 38827–38828 | DATA-ONLY | S | C-XML |
| mushroom plant · 38829–38830 | DATA-ONLY | S | C-XML |
| mushroom sponge · 15532–15534, 15584–15595 | DATA-ONLY | S | C-XML |
| mushroom table · 15155 | DATA-ONLY | S | C-XML |
| mushrooms · 15088–15090, 15100, 15205–15216 | DATA-ONLY | S | C-XML |
| mushrooms growing on a pillar · 15141 | DATA-ONLY | S | C-XML |
| mutated egg · 29305–29306 | DATA-ONLY | S | C-XML |
| muzzle · 7846–7849 | DATA-ONLY | S | C-XML |
| mysterious ground · 32805–32825 | DATA-ONLY | S | C-XML |
| mysterious machine · 842–849, 8066–8069 | DATA-ONLY | S | C-XML |
| mysterious ornate chest · 19068 | DATA-ONLY | S | C-XML |
| mysterious package · 897–899 | DATA-ONLY | S | C-XML |
| mysterious thing · 23494–23500 | DATA-ONLY | S | C-XML |
| mysterious wall · 32826–32858 | DATA-ONLY | S | C-XML |
| mystic flame · 775, 1959, 9100, 9371 | DATA-ONLY | S | C-XML |
| nacre altar · 21749, 21796 | DATA-ONLY | S | C-XML |
| naga boat · 38846, 39756 | DATA-ONLY | S | C-XML |
| naga lamp · 38522–38525 | DATA-ONLY | S | C-XML |
| naga nest · 38879–38880, 39568–39569 | DATA-ONLY | S | C-XML |
| naga sleeping basket · 39117–39120 | DATA-ONLY | S | C-XML |
| nails · 8329–8332, 16578, 16588–16594 | DATA-ONLY | S | C-XML |
| Narsai&#x27;s list · 31717 | DATA-ONLY | S | C-XML |
| nautical map · 9308 | DATA-ONLY | S | C-XML |
| necrotic grass · 9890–9892 | DATA-ONLY | S | C-XML |
| nestled crystals · 14886 | DATA-ONLY | S | C-XML |
| neutral matter · 954 | DATA-ONLY | S | C-XML |
| niche · 214–215, 218–219, 12445–12446 | DATA-ONLY | S | C-XML |
| night grasp · 19763–19764 | DATA-ONLY | S | C-XML |
| nightmare beacon · 20281 | DATA-ONLY | S | C-XML |
| nightsky cupcake · 48240 | DATA-ONLY | S | C-APP |
| nightsky cupcake recipe · 48482 | DATA-ONLY | S | C-APP |
| Nilsor&#x27;s waterskin · 7246, 7286 | DATA-ONLY | S | C-XML |
| nine cans · 24477 | DATA-ONLY | S | C-XML |
| noble bath tub kit · 54755 | DATA-ONLY | S | G-APP |
| noble sword · 16275–16276 | DATA-ONLY | S | C-XML |
| norcferatu talisman · 51714 | DATA-ONLY | S | X-XML |
| norseman doll · 8154 | DATA-ONLY | S | C-XML |
| note about two souls · 31676 | DATA-ONLY | S | C-XML |
| note pinned on the wall · 6121–6122, 7872, 21293 | DATA-ONLY | S | C-XML |
| nothing · 31381 | DATA-ONLY | S | C-XML |
| nothing special · 2187, 29407 | DATA-ONLY | S | C-XML |
| noxious catnip · 54236 | DATA-ONLY | S | X-XML |
| nozzle for cowcoa · 21185 | DATA-ONLY | S | C-XML |
| oak wood · 52634 | DATA-ONLY | S | X-XML |
| obelisk · 2199, 23991–23992, 30626–30635, 31131–31133 | DATA-ONLY | S | C-XML |
| observer tapestry · 38706 | DATA-ONLY | S | C-XML |
| obsidian pipes · 27466–27473 | DATA-ONLY | S | C-XML |
| obsidian statue · 746 | DATA-ONLY | S | C-XML |
| obsidian Zaoan bishop · 18335, 31278 | DATA-ONLY | S | C-XML |
| obsidian Zaoan king · 18334, 31277 | DATA-ONLY | S | C-XML |
| obsidian Zaoan knight · 18336, 31279 | DATA-ONLY | S | C-XML |
| obsidian Zaoan pawn · 18338, 31281 | DATA-ONLY | S | C-XML |
| obsidian Zaoan queen · 18333, 31276 | DATA-ONLY | S | C-XML |
| obsidian Zaoan rook · 18337, 31280 | DATA-ONLY | S | C-XML |
| ocarina · 43585 | DATA-ONLY | S | C-APP |
| ocean floor · 5405–5409, 5426–5437, 9291, 21575–21580, 21586–21597, 21968 | DATA-ONLY | S | C-XML |
| oculus · 17525–17526 | DATA-ONLY | S | C-XML |
| ogre rune stone · 22667 | DATA-ONLY | S | C-XML |
| ogre rune stones · 22665–22666, 22668–22669 | DATA-ONLY | S | C-XML |
| oil lamp · 2932 | DATA-ONLY | S | C-XML |
| old carpet · 8695–8702, 8704–8707, 8710–8714, 8919–8920 | DATA-ONLY | S | C-XML |
| old crate · 9169 | DATA-ONLY | S | C-XML |
| old desk · 23730, 29981–29986 | DATA-ONLY | S | C-XML |
| old encrypted text · 9186 | DATA-ONLY | S | C-XML |
| old flying carpet · 20323 | DATA-ONLY | S | C-XML |
| old health potion · 37708 | DATA-ONLY | S | C-XML |
| old map · 24947 | DATA-ONLY | S | C-XML |
| old mountain tile · 24822–24838 | DATA-ONLY | S | C-XML |
| old parchment · 19132, 21413, 36586 | DATA-ONLY | S | C-XML |
| old piece of paper · 8749–8752 | DATA-ONLY | S | C-XML |
| old radio · 12813–12814 | DATA-ONLY | S | C-XML |
| old ramp · 24806–24813 | DATA-ONLY | S | C-XML |
| old rush wood · 3635 | DATA-ONLY | S | C-XML |
| old steering wheel · 5425, 5438–5440 | DATA-ONLY | S | C-XML |
| old stone wall · 24803–24805, 24814–24821 | DATA-ONLY | S | C-XML |
| old tibia item · 24498–24503, 24506–24524, 24529–24540, 24545–24656, 24665 | DATA-ONLY | S | C-XML |
| old tibia item · 24666–24695, 24697–24802, 24866–24872 | DATA-ONLY | S | C-XML |
| old tome · 23985 | DATA-ONLY | S | C-XML |
| old treasure map · 53158 | DATA-ONLY | S | X-XML |
| old tree · 3636 | DATA-ONLY | S | C-XML |
| ominous flask · 40022–40085 | DATA-ONLY | S | C-XML |
| ominous flasks · 40086–40103 | DATA-ONLY | S | C-XML |
| Ominous mound · 19211 | DATA-ONLY | S | C-XML |
| omnious device · 39531 | DATA-ONLY | S | C-XML |
| omniphant figurine · 51755 | DATA-ONLY | S | C-APP |
| Omniscient Owl · 31674 | DATA-ONLY | S | C-XML |
| onyx · 29353 | DATA-ONLY | S | C-XML |
| open branch fence · 12618 | DATA-ONLY | S | C-XML |
| open door · 4911, 4914, 5135, 5141, 5144, 5748, 8251, 8254, 8356, 9362, 11138, 11145, 11149, 11234, 11243, 12250, 13137, 13144, 17568, 17577, 17708, 17717, 17995, 17997, 18001, 18004, 18006, 18010, 23877–23878, 28368–28369, 28885–28886, 30044, 30776–30777, 33652–33653, 37985–37986, 39353–39354, 44918, 48525, 48527 | DATA-ONLY | S | C-XML |
| open door · 49748–49749, 54615–54616 | DATA-ONLY | S | X-XML |
| open gate · 50285–50288 | DATA-ONLY | S | C-XML |
| open window · 23853–23854 | DATA-ONLY | S | C-XML |
| opticorder analyser · 22678–22679, 24924–24925 | DATA-ONLY | S | C-XML |
| opticorder forge · 19388–19389 | DATA-ONLY | S | C-XML |
| opticorder rectifier · 27547, 27588 | DATA-ONLY | S | C-XML |
| oracle figurine · 8146 | DATA-ONLY | S | C-XML |
| orange 25 years balloon · 37351 | DATA-ONLY | S | C-XML |
| orange balloon · 37215 | DATA-ONLY | S | C-XML |
| orange cake carpet · 37286 | DATA-ONLY | S | C-XML |
| orange dankshroom · 15132 | DATA-ONLY | S | C-XML |
| orange fireworks · 37262–37263 | DATA-ONLY | S | C-XML |
| orange fireworks rocket · 30255 | DATA-ONLY | S | C-XML |
| orange maple · 18445 | DATA-ONLY | S | C-XML |
| orange shade · 18449 | DATA-ONLY | S | C-XML |
| orange skull · 37340 | DATA-ONLY | S | C-XML |
| orange star · 3673 | DATA-ONLY | S | C-XML |
| orange tapestry · 2651–2652 | DATA-ONLY | S | C-XML |
| orange Tibia carpet · 37293 | DATA-ONLY | S | C-XML |
| orange tree · 3742 | DATA-ONLY | S | C-XML |
| orb of Earth Everpresent · 21813 | DATA-ONLY | S | C-XML |
| orb of Life Everchanging · 21748 | DATA-ONLY | S | C-XML |
| orb of nature · 3064 | DATA-ONLY | S | C-XML |
| orc balloon · 37227 | DATA-ONLY | S | C-XML |
| orc head balloon · 37228 | DATA-ONLY | S | C-XML |
| orc rubber duck · 53185 | DATA-ONLY | S | G-APP |
| orc trophy · 8587–8588 | DATA-ONLY | S | C-XML |
| orc&#x27;s jaw shredder · 10800 | DATA-ONLY | S | C-XML |
| orchid · 3675 | DATA-ONLY | S | C-XML |
| orcish banner · 7789–7794 | DATA-ONLY | S | C-XML |
| orcish pole · 7796 | DATA-ONLY | S | C-XML |
| orcish totem pole · 7795 | DATA-ONLY | S | C-XML |
| ore wagon · 7131–7132 | DATA-ONLY | S | C-XML |
| oriel window · 17801–17802 | DATA-ONLY | S | C-XML |
| oriental carpet · 2581–2586 | DATA-ONLY | S | C-XML |
| oriental pillar · 2190 | DATA-ONLY | S | C-XML |
| ornament · 17330–17335 | DATA-ONLY | S | C-XML |
| ornamented chest · 39390, 39396 | DATA-ONLY | S | C-XML |
| ornamented floor · 520–528, 537–545, 29066–29087 | DATA-ONLY | S | C-XML |
| ornamented fountain · 6389 | DATA-ONLY | S | C-XML |
| ornamented scorpion table · 12469, 12472–12473, 12493 | DATA-ONLY | S | C-XML |
| ornamented stone floor · 21693–21694, 21696–21737 | DATA-ONLY | S | C-XML |
| ornamented stone pedestal · 21391 | DATA-ONLY | S | C-XML |
| ornamented stone pillar · 7507–7508 | DATA-ONLY | S | C-XML |
| ornamented stone table · 2353 | DATA-ONLY | S | C-XML |
| ornamented wall · 1373–1398, 1409–1414, 1421–1438, 6850, 6853, 29088–29107, 29144–29145, 29154–29165 | DATA-ONLY | S | C-XML |
| ornate candle · 50315 | DATA-ONLY | S | X-XML |
| ornate canopic jar · 12479, 12511 | DATA-ONLY | S | C-XML |
| ornate door with a keyhole · 19201 | DATA-ONLY | S | C-XML |
| ornate tapestry · 17346–17352 | DATA-ONLY | S | C-XML |
| ornate testtplate · 28475 | DATA-ONLY | S | C-XML |
| ornate tombstone · 11963–11964, 11969–11970 | DATA-ONLY | S | C-XML |
| ornate tome · 28820 | DATA-ONLY | S | C-XML |
| ornate wall · 13682–13687, 17074–17095, 32430–32434, 32436–32443, 32448–32449, 32457–32460, 32462–32472 | DATA-ONLY | S | C-XML |
| ornated sphere lamp · 23539–23540 | DATA-ONLY | S | C-XML |
| Orshabaal carpet · 37283 | DATA-ONLY | S | C-XML |
| ostentatious bookstand · 28137–28142, 28144, 28888–28891 | DATA-ONLY | S | C-XML |
| oven · 2536, 2538, 2540, 2542 | DATA-ONLY | S | C-XML |
| oven spatula · 3472 | DATA-ONLY | S | C-XML |
| overgrown column · 29148–29153 | DATA-ONLY | S | C-XML |
| overgrown floor lamp · 49212–49214 | DATA-ONLY | S | C-APP |
| overgrown hive pore · 14065 | DATA-ONLY | S | C-XML |
| overgrown monument · 24015–24016 | DATA-ONLY | S | C-XML |
| overgrown rift floor · 23097–23110 | DATA-ONLY | S | C-XML |
| owl · 25507–25508 | DATA-ONLY | S | C-XML |
| package of potions · 892 | DATA-ONLY | S | C-XML |
| paddle · 1767–1768 | DATA-ONLY | S | C-XML |
| page from a mystic book · 28461 | DATA-ONLY | S | C-XML |
| pagoda · 2102–2103 | DATA-ONLY | S | C-XML |
| painted arrow · 51380 | DATA-ONLY | S | C-APP |
| painted bandages · 51511 | DATA-ONLY | S | X-XML |
| painted bow · 51381 | DATA-ONLY | S | C-APP |
| painted gourd rattle · 22190 | DATA-ONLY | S | C-XML |
| painted healing herbs · 51510 | DATA-ONLY | S | X-XML |
| painted stone · 1915–1921 | DATA-ONLY | S | C-XML |
| painted stone floor · 27835–27838 | DATA-ONLY | S | C-XML |
| painted stone floor · 49595–49598 | DATA-ONLY | S | X-XML |
| painted torch · 51236 | DATA-ONLY | S | C-APP |
| painted tusks · 22340–22347, 22498–22501 | DATA-ONLY | S | C-XML |
| painter · 37399 | DATA-ONLY | S | C-XML |
| painting · 2596, 2601, 2612–2615, 2620–2621, 2624–2629, 8668–8669, 29996–29997 | DATA-ONLY | S | C-XML |
| painting booth · 37400–37405 | DATA-ONLY | S | C-XML |
| painting of a gozzler · 14697–14698 | DATA-ONLY | S | C-XML |
| painting of a muse · 14693–14694 | DATA-ONLY | S | C-XML |
| painting of Thais · 51749–51750 | DATA-ONLY | S | C-APP |
| painting of the two worlds · 28264–28267 | DATA-ONLY | S | C-XML |
| painting of Tibiasula · 28227–28243, 28249–28258 | DATA-ONLY | S | C-XML |
| paladin pedestal · 44639 | DATA-ONLY | S | C-XML |
| paladin pedestal · 54391 | DATA-ONLY | S | X-XML |
| paladin&#x27;s bow · 21427 | DATA-ONLY | S | C-XML |
| palette and brushes · 37313 | DATA-ONLY | S | C-XML |
| palisade · 1597–1621, 8554, 11555–11570, 11573–11581 | DATA-ONLY | S | C-XML |
| pallet · 12646–12649 | DATA-ONLY | S | C-XML |
| palm · 3639 | DATA-ONLY | S | C-XML |
| palm lettuce coral · 13676, 39556 | DATA-ONLY | S | C-XML |
| Pantibian Amphora · 39707 | DATA-ONLY | S | C-XML |
| paper · 34238 | DATA-ONLY | S | C-XML |
| paper light · 50318 | DATA-ONLY | S | X-XML |
| paper streamers · 24496 | DATA-ONLY | S | C-XML |
| papyrus scroll · 11961–11962, 11967–11968 | DATA-ONLY | S | C-XML |
| paralysed bully · 25298–25299 | DATA-ONLY | S | C-XML |
| paramedic demon · 50241 | DATA-ONLY | S | C-APP |
| parasol · 625–627, 39713–39720 | DATA-ONLY | S | C-XML |
| paravent · 1415–1420 | DATA-ONLY | S | C-XML |
| parchment · 9171, 21425 | DATA-ONLY | S | C-XML |
| parchment of dark knowledge · 28488 | DATA-ONLY | S | C-XML |
| parchment of interest · 28818 | DATA-ONLY | S | C-XML |
| parquet floor · 17516–17518, 17532–17543, 20652, 20713–20727, 21294 | DATA-ONLY | S | C-XML |
| parrot&#x27;s beak plant · 22644 | DATA-ONLY | S | C-XML |
| part of a giant stone dragon · 10468–10475 | DATA-ONLY | S | C-XML |
| part of a jester doll · 8781–8784 | DATA-ONLY | S | C-XML |
| part of an ancient disc · 40525 | DATA-ONLY | S | C-APP |
| part of an old map · 24943–24946 | DATA-ONLY | S | C-XML |
| part of the godbreaker · 22174–22180 | DATA-ONLY | S | C-XML |
| particle accelerator · 21147 | DATA-ONLY | S | C-XML |
| partly empty picture album · 37306–37308 | DATA-ONLY | S | C-XML |
| party lampions · 14025–14026 | DATA-ONLY | S | C-XML |
| party snake · 13902, 13905, 13914, 13918 | DATA-ONLY | S | C-XML |
| party wall snake · 14028 | DATA-ONLY | S | C-XML |
| pavement · 9481–9487, 9500–9511, 9575–9581 | DATA-ONLY | S | C-XML |
| paw amulet · 3102 | DATA-ONLY | S | C-XML |
| pawpaw tree · 5389–5390 | DATA-ONLY | S | C-XML |
| paxillus mushroom · 15124–15125 | DATA-ONLY | S | C-XML |
| peanut · 31986 | DATA-ONLY | S | C-XML |
| pear tree · 3619 | DATA-ONLY | S | C-XML |
| peas · 31998 | DATA-ONLY | S | C-XML |
| pedestal · 477, 2039–2042, 2049, 2052, 2056, 2058 | DATA-ONLY | S | C-XML |
| peeing orc · 12790 | DATA-ONLY | S | C-XML |
| pencil tower · 17336–17338 | DATA-ONLY | S | C-XML |
| pendulum clock · 17959–17962, 21502 | DATA-ONLY | S | C-XML |
| pepper grass · 10111 | DATA-ONLY | S | C-XML |
| pepper root grass · 9818–9819, 9846–9847 | DATA-ONLY | S | C-XML |
| peppermoon bells · 21088 | DATA-ONLY | S | C-XML |
| percht queen · 30340–30341 | DATA-ONLY | S | C-XML |
| pestbringer · 9900 | DATA-ONLY | S | C-XML |
| pester maws · 19770, 20105, 20109–20110 | DATA-ONLY | S | C-XML |
| pestilent fern · 9889 | DATA-ONLY | S | C-XML |
| petrified fanatic · 54475 | DATA-ONLY | S | X-XML |
| pharaoh banner · 12437–12438 | DATA-ONLY | S | C-XML |
| phial of fresh water · 23810 | DATA-ONLY | S | C-XML |
| phoenix feather quill · 51439 | DATA-ONLY | S | C-APP |
| phoenix statue · 4115, 4124 | DATA-ONLY | S | C-XML |
| pick · 31613, 31615 | DATA-ONLY | S | C-XML |
| picks · 18435 | DATA-ONLY | S | C-XML |
| picture · 2618–2619, 2622–2623, 2640–2641 | DATA-ONLY | S | C-XML |
| picture of a falcon banner · 37312 | DATA-ONLY | S | C-XML |
| picture of an elven house · 37407 | DATA-ONLY | S | C-XML |
| picture of Calcanea · 37408 | DATA-ONLY | S | C-XML |
| picture of the Carlin bank · 37406 | DATA-ONLY | S | C-XML |
| picture of the Colossus · 37334 | DATA-ONLY | S | C-XML |
| picture of Venore&#x27;s Statue · 37409 | DATA-ONLY | S | C-XML |
| piece of a shell · 5682 | DATA-ONLY | S | C-XML |
| piece of an ancient disc · 40524 | DATA-ONLY | S | C-APP |
| piece of cactus · 7245 | DATA-ONLY | S | C-XML |
| piece of parchment · 27371–27372, 27443 | DATA-ONLY | S | C-XML |
| piece of royal satin · 8762 | DATA-ONLY | S | C-XML |
| pieces of eldritch wax · 36712–36713 | DATA-ONLY | S | C-XML |
| piercing bolt · 22049 | DATA-ONLY | S | C-XML |
| pilaster · 32697 | DATA-ONLY | S | C-XML |
| pilchi with paint · 44434 | DATA-ONLY | S | C-APP |
| pile of bones · 4284–4285, 10205 | DATA-ONLY | S | C-XML |
| pile of books · 27900–27911, 27926–27928 | DATA-ONLY | S | C-XML |
| pile of chaos matter · 9159 | DATA-ONLY | S | C-XML |
| pile of chopped wood · 2742 | DATA-ONLY | S | C-XML |
| pile of ruddy ashlars · 30450–30451 | DATA-ONLY | S | C-XML |
| pile of scrolls · 27912–27919, 31364 | DATA-ONLY | S | C-XML |
| pile of sugar cane · 5548–5551 | DATA-ONLY | S | C-XML |
| pillar · 6986, 9428–9431, 10954, 11007–11008, 11047, 11053, 11057, 11883–11892, 11897, 25333–25338, 28412–28424, 31474–31477, 37995–37998, 39764–39766 | DATA-ONLY | S | C-XML |
| pillar · 49932–49933 | DATA-ONLY | S | X-XML |
| pillar growth · 10857 | DATA-ONLY | S | C-XML |
| pillar railing · 17323–17329, 17618–17621, 17696–17699, 17868–17869, 17992, 18029 | DATA-ONLY | S | C-XML |
| pillar vine · 10856 | DATA-ONLY | S | C-XML |
| pillory · 5475–5476 | DATA-ONLY | S | C-XML |
| Pinata Dragon · 25062 | DATA-ONLY | S | C-XML |
| pine · 3626, 7024 | DATA-ONLY | S | C-XML |
| pine cone · 49910 | DATA-ONLY | S | C-APP |
| pine tree · 49834–49844, 50197–50198 | DATA-ONLY | S | X-XML |
| pineapple fern · 38823 | DATA-ONLY | S | C-XML |
| pink 25 years balloon · 37352 | DATA-ONLY | S | C-XML |
| pink balloon · 37216 | DATA-ONLY | S | C-XML |
| pink blossom lamp · 45518–45520 | DATA-ONLY | S | C-APP |
| pink cake carpet · 37292 | DATA-ONLY | S | C-XML |
| pink Tibia carpet · 37299 | DATA-ONLY | S | C-XML |
| pint of glooth · 21215 | DATA-ONLY | S | C-XML |
| pirate cook soul core · 53144 | DATA-ONLY | S | C-APP |
| pirate flag · 4990, 5613–5614, 5616–5617 | DATA-ONLY | S | C-XML |
| pirate gunner soul core · 53143 | DATA-ONLY | S | C-APP |
| pirate navigator soul core · 53142 | DATA-ONLY | S | C-APP |
| pirate quartermaster soul core · 53145 | DATA-ONLY | S | C-APP |
| pirate rubber duck · 53187 | DATA-ONLY | S | G-APP |
| pirate statue · 5670–5673 | DATA-ONLY | S | C-XML |
| pirate tapestry · 5615 | DATA-ONLY | S | C-XML |
| pitch black gap · 10802 | DATA-ONLY | S | C-XML |
| pitfall · 1080, 33709 | DATA-ONLY | S | C-XML |
| plans for a strange device · 9696 | DATA-ONLY | S | C-XML |
| plant tub · 24060–24067, 24246 | DATA-ONLY | S | C-XML |
| plant&#x27;s hedge · 9827–9834 | DATA-ONLY | S | C-XML |
| plants · 1049–1052 | DATA-ONLY | S | C-XML |
| plaster · 17493–17510 | DATA-ONLY | S | C-XML |
| plate layered archway · 24398–24401, 24410–24413 | DATA-ONLY | S | C-XML |
| plate layered corner · 24407–24408 | DATA-ONLY | S | C-XML |
| plate layered wall · 24403, 24406 | DATA-ONLY | S | C-XML |
| platform rising from water · 24888, 24890, 24894–24897, 24900–24902 | DATA-ONLY | S | C-XML |
| platform rising into water · 24889, 24898–24899 | DATA-ONLY | S | C-XML |
| platform under water · 24891–24893 | DATA-ONLY | S | C-XML |
| platinum token · 22723 | DATA-ONLY | S | C-XML |
| plug · 20678, 20689 | DATA-ONLY | S | C-XML |
| plum tree · 3617 | DATA-ONLY | S | C-XML |
| plushie of a deepling · 32764 | DATA-ONLY | S | C-XML |
| plushie of a hydra · 32765 | DATA-ONLY | S | C-XML |
| plushie of Devovorga · 32075 | DATA-ONLY | S | C-XML |
| plushie of Gaz&#x27;haragoth · 32074 | DATA-ONLY | S | C-XML |
| plushie of King Tibianus · 32076 | DATA-ONLY | S | C-XML |
| plushie of lavaworm · 36837 | DATA-ONLY | S | C-XML |
| pocket sundial · 43738, 43930 | DATA-ONLY | S | C-APP |
| Podzilla&#x27;s Finest · 48419 | DATA-ONLY | S | C-APP |
| poison · 25740–25741 | DATA-ONLY | S | C-XML |
| poison field · 11378–11379 | DATA-ONLY | S | C-XML |
| poison spine · 19759–19762, 20191–20195, 20197 | DATA-ONLY | S | C-XML |
| poison trap · 23368 | DATA-ONLY | S | C-XML |
| poison trickle · 5869–5874 | DATA-ONLY | S | C-XML |
| poison well · 2098–2101 | DATA-ONLY | S | C-XML |
| polar bear fur · 2591–2594 | DATA-ONLY | S | C-XML |
| polished idol of Tukh · 44437 | DATA-ONLY | S | C-APP |
| polished key fragment · 27263–27264 | DATA-ONLY | S | C-XML |
| pool · 2895–2900, 33772–33774 | DATA-ONLY | S | C-XML |
| poplar · 3622 | DATA-ONLY | S | C-XML |
| portable hole · 3248 | DATA-ONLY | S | C-XML |
| portal · 29979–29980 | DATA-ONLY | S | C-XML |
| portal without energy · 39238 | DATA-ONLY | S | C-XML |
| portrait of a werewolf · 27358–27361 | DATA-ONLY | S | C-XML |
| portrait of the merchant · 17951–17956 | DATA-ONLY | S | C-XML |
| portrait with Ferumbras · 37539 | DATA-ONLY | S | C-XML |
| pot with sylvan earth · 36961 | DATA-ONLY | S | C-XML |
| potent dew · 48422 | DATA-ONLY | S | C-APP |
| potion stand · 871, 873 | DATA-ONLY | S | C-XML |
| potted flower · 2987, 9227 | DATA-ONLY | S | C-XML |
| potted palm tree · 30620 | DATA-ONLY | S | C-XML |
| potted plant · 30621–30622 | DATA-ONLY | S | C-XML |
| power bolt · 22047 | DATA-ONLY | S | C-XML |
| powerful bash scroll · 51444 | DATA-ONLY | S | C-XML |
| powerful blockade scroll · 51445 | DATA-ONLY | S | C-XML |
| powerful chop scroll · 51446 | DATA-ONLY | S | C-XML |
| powerful cloud fabric scroll · 51447 | DATA-ONLY | S | C-XML |
| powerful demon presence scroll · 51448 | DATA-ONLY | S | C-XML |
| powerful dragon hide scroll · 51449 | DATA-ONLY | S | C-XML |
| powerful electrify scroll · 51450 | DATA-ONLY | S | C-XML |
| powerful epiphany scroll · 51451 | DATA-ONLY | S | C-XML |
| powerful featherweight scroll · 51452 | DATA-ONLY | S | C-XML |
| powerful frost scroll · 51453 | DATA-ONLY | S | C-XML |
| powerful lich shroud scroll · 51454 | DATA-ONLY | S | C-XML |
| powerful light blue seed · 45648 | DATA-ONLY | S | C-APP |
| powerful pink seed · 45646 | DATA-ONLY | S | C-APP |
| powerful precision scroll · 51455 | DATA-ONLY | S | C-XML |
| powerful punch scroll · 51456 | DATA-ONLY | S | C-XML |
| powerful purple seed · 45650 | DATA-ONLY | S | C-APP |
| powerful quara scale scroll · 51457 | DATA-ONLY | S | C-XML |
| powerful reap scroll · 51458 | DATA-ONLY | S | C-XML |
| powerful red seed · 45647 | DATA-ONLY | S | C-APP |
| powerful scorch scroll · 51459 | DATA-ONLY | S | C-XML |
| powerful slash scroll · 51460 | DATA-ONLY | S | C-XML |
| powerful snake skin scroll · 51461 | DATA-ONLY | S | C-XML |
| powerful strike scroll · 51462 | DATA-ONLY | S | C-XML |
| powerful swiftness scroll · 51463 | DATA-ONLY | S | C-XML |
| powerful vampirism scroll · 51464 | DATA-ONLY | S | C-XML |
| powerful venom scroll · 51465 | DATA-ONLY | S | C-XML |
| powerful vibrancy scroll · 51466 | DATA-ONLY | S | C-XML |
| powerful violet seed · 45649 | DATA-ONLY | S | C-APP |
| powerful void scroll · 51467 | DATA-ONLY | S | C-XML |
| powerful yellow seed · 45651 | DATA-ONLY | S | C-APP |
| premium scroll · 14758 | DATA-ONLY | S | C-XML |
| present · 25302 | DATA-ONLY | S | C-XML |
| pressed winterberries · 12253–12258, 12277–12281 | DATA-ONLY | S | C-XML |
| pressure gauge · 20697–20700 | DATA-ONLY | S | C-XML |
| pretty clay statue · 10425 | DATA-ONLY | S | C-XML |
| pretty ice flower · 39581 | DATA-ONLY | S | C-XML |
| prismatic necklace · 16113 | DATA-ONLY | S | C-XML |
| prison wall · 20243–20244, 20266–20267 | DATA-ONLY | S | C-XML |
| processed blue tea leaves · 48420 | DATA-ONLY | S | C-APP |
| puffball mushroom · 15704 | DATA-ONLY | S | C-XML |
| pulley · 5504–5511 | DATA-ONLY | S | C-XML |
| pumpkinhead · 2978 | DATA-ONLY | S | C-XML |
| pungs in the wall · 21297 | DATA-ONLY | S | C-XML |
| puny ice flower · 39582 | DATA-ONLY | S | C-XML |
| purple balloon · 37217 | DATA-ONLY | S | C-XML |
| purple blossom lamp · 45522 | DATA-ONLY | S | C-APP |
| purple cake carpet · 37291 | DATA-ONLY | S | C-XML |
| purple cardinal · 3884 | DATA-ONLY | S | C-XML |
| purple curtain · 28169–28176 | DATA-ONLY | S | C-XML |
| purple fireworks · 37264–37265 | DATA-ONLY | S | C-XML |
| purple fireworks rocket · 30256 | DATA-ONLY | S | C-XML |
| purple flowers · 38027–38028 | DATA-ONLY | S | C-XML |
| purple inkweed · 30425 | DATA-ONLY | S | C-XML |
| purple kiss bush · 3753 | DATA-ONLY | S | C-XML |
| purple nightshade · 22063 | DATA-ONLY | S | C-XML |
| purple powder · 6548 | DATA-ONLY | S | C-XML |
| purple rubber duck · 53178 | DATA-ONLY | S | G-APP |
| purple tapestry · 2642–2643 | DATA-ONLY | S | C-XML |
| purple Tibia carpet · 37298 | DATA-ONLY | S | C-XML |
| purple wineberry · 25487–25490 | DATA-ONLY | S | C-XML |
| quagmire moss · 16587, 16616–16621 | DATA-ONLY | S | C-XML |
| quarry workplace · 38755 | DATA-ONLY | S | C-XML |
| raft · 7187–7188, 7190–7199, 7201–7212, 7272 | DATA-ONLY | S | C-XML |
| raft rudder · 7213–7218 | DATA-ONLY | S | C-XML |
| railing · 37955–37960, 37992–37994, 38403–38430, 38833–38834 | DATA-ONLY | S | C-XML |
| rails · 7121–7130 | DATA-ONLY | S | C-XML |
| rain barrel · 8550–8553 | DATA-ONLY | S | C-XML |
| rainbow opal · 39036 | DATA-ONLY | S | C-XML |
| rainbow torch · 39697, 39699, 39701 | DATA-ONLY | S | C-XML |
| rainbow waffles · 48248 | DATA-ONLY | S | C-APP |
| rainbow waffles recipe · 48483 | DATA-ONLY | S | C-APP |
| ramp · 600–601, 604–605, 612–613, 1950–1957, 1960–1967, 1969–1976, 2191–2198, 2218–2221, 6127–6130, 6909–6924, 7542–7549, 7729–7736, 7887, 11365, 13341–13342, 13558–13593, 13716–13723, 13777–13778, 13783–13786, 14932–14939, 15108–15115, 16680–16681 | DATA-ONLY | S | C-XML |
| ramp · 16682–16703, 16785–16792, 18642–18657, 21565, 21567, 21569, 21571, 22157, 22748, 23857–23864, 25015–25022, 27628–27629, 28356–28361, 28363, 29108–29115, 29136–29143, 30756–30763, 30819–30826, 30840–30843, 30903–30918, 33174–33181, 33203–33210, 33232–33236 | DATA-ONLY | S | C-XML |
| ramp · 33237–33239, 33255–33262, 34165, 36443–36450, 37963–37970, 38831–38832, 39721–39722, 44895–44902, 44941–44948, 45153–45160, 45394–45401, 49656–49661, 49937 | DATA-ONLY | S | C-XML |
| ramp · 49936, 49938–49943 | DATA-ONLY | S | X-XML |
| rattleleaf bush · 9960–9961 | DATA-ONLY | S | C-XML |
| rattling gourd · 22650 | DATA-ONLY | S | C-XML |
| raven herb · 31984 | DATA-ONLY | S | C-XML |
| raw crystal deposit · 32634 | DATA-ONLY | S | C-XML |
| raw eye of the chasm · 32632 | DATA-ONLY | S | C-XML |
| reaper clock · 45332 | DATA-ONLY | S | C-APP |
| receipt · 21932–21933 | DATA-ONLY | S | C-XML |
| recipe for magical paint · 30147 | DATA-ONLY | S | C-XML |
| red 25 years balloon · 37348 | DATA-ONLY | S | C-XML |
| red balloon · 37218 | DATA-ONLY | S | C-XML |
| red banner · 10048–10049 | DATA-ONLY | S | C-XML |
| red bladed agave · 24037 | DATA-ONLY | S | C-XML |
| red cake carpet · 37284 | DATA-ONLY | S | C-XML |
| red carpet · 4854–4862 | DATA-ONLY | S | C-XML |
| red chair · 4054 | DATA-ONLY | S | C-XML |
| red crystal rods · 14962 | DATA-ONLY | S | C-XML |
| red crystals · 14963, 14965–14966, 14974 | DATA-ONLY | S | C-XML |
| red ectoplasmic residue · 29344 | DATA-ONLY | S | C-XML |
| red fireworks rocket · 30209 | DATA-ONLY | S | C-XML |
| red gingerbread heart · 31961 | DATA-ONLY | S | C-XML |
| red heart · 45524–45525 | DATA-ONLY | S | C-APP |
| red lever · 21125 | DATA-ONLY | S | C-XML |
| red maple · 3618 | DATA-ONLY | S | C-XML |
| red mushroom · 31982 | DATA-ONLY | S | C-XML |
| red panda · 50488–50491 | DATA-ONLY | S | C-APP |
| red pit demon · 23493 | DATA-ONLY | S | C-XML |
| red powder · 6550 | DATA-ONLY | S | C-XML |
| red rubber duck · 53175 | DATA-ONLY | S | G-APP |
| red shrine stone · 1842 | DATA-ONLY | S | C-XML |
| red skull · 37338 | DATA-ONLY | S | C-XML |
| red tapestry · 2654–2655 | DATA-ONLY | S | C-XML |
| red Tibia carpet · 37285 | DATA-ONLY | S | C-XML |
| red worm-away · 52998 | DATA-ONLY | S | G-APP |
| reed · 30623–30624, 30701–30717, 30974, 30976, 31227–31238 | DATA-ONLY | S | C-XML |
| reed balls · 31685 | DATA-ONLY | S | C-XML |
| refiner of magic · 34338 | DATA-ONLY | S | X-XML |
| reflection of a Mage · 27615 | DATA-ONLY | S | C-XML |
| reflection of Mawhawk · 27614 | DATA-ONLY | S | C-XML |
| reflection of Obujos · 27616 | DATA-ONLY | S | C-XML |
| reinforced bridge · 21238–21252, 21261–21274 | DATA-ONLY | S | C-XML |
| reinforced crystal-resonators · 27474–27475 | DATA-ONLY | S | C-XML |
| reinforced pillar · 21222–21223, 21257–21258, 21275–21277 | DATA-ONLY | S | C-XML |
| reinforced wall · 21224–21237 | DATA-ONLY | S | C-XML |
| reinforced wheel · 21253–21256 | DATA-ONLY | S | C-XML |
| remains lapis vase · 31260 | DATA-ONLY | S | C-XML |
| remains of a canopic jar · 12506 | DATA-ONLY | S | C-XML |
| remains of a decaying soul · 25777 | DATA-ONLY | S | C-XML |
| remains of a lapis vase · 21937 | DATA-ONLY | S | C-XML |
| remains of a mast · 5441–5442, 5444–5448 | DATA-ONLY | S | C-XML |
| remains of a pirate · 9180 | DATA-ONLY | S | C-XML |
| remains of a spider egg · 180, 234 | DATA-ONLY | S | C-XML |
| remains of a withering soul · 25778 | DATA-ONLY | S | C-XML |
| remains of amphora · 21946 | DATA-ONLY | S | C-XML |
| remais of the Keeper · 11360 | DATA-ONLY | S | C-XML |
| replica of the sceptre · 11362 | DATA-ONLY | S | C-XML |
| Rerun&#x27;s ring · 8777 | DATA-ONLY | S | C-XML |
| research notes · 8764 | DATA-ONLY | S | C-XML |
| research records · 40514 | DATA-ONLY | S | C-APP |
| RESERVED SPRITE · 470, 2557, 4653, 9044, 9118, 9203, 12574, 12723, 12793, 12798, 16249, 16259–16261, 17970, 19477–19478, 20028, 21786, 21788–21790, 21793, 21807, 21938, 22065, 22117, 22173, 23361, 24441, 24912, 25139–25140, 25197, 25577–25579, 25583–25585, 25590–25624, 25626, 25628, 25755, 28711–28712, 31159, 31322, 31424–31427, 31429–31430, 31491, 31727–31731, 31912, 43845 | DATA-ONLY | S | C-XML |
| reserved sprite · 31928 | DATA-ONLY | S | C-XML |
| rest of life energy · 21808 | DATA-ONLY | S | C-XML |
| restorative goo · 43356 | DATA-ONLY | S | C-APP |
| revised promotion scroll · 43948 | DATA-ONLY | S | C-APP |
| reward chest · 19250 | DATA-ONLY | S | C-XML |
| reward container · 19202 | DATA-ONLY | S | C-XML |
| reward shrine · 25802–25803 | DATA-ONLY | S | C-XML |
| rhino hide · 22310–22317 | DATA-ONLY | S | C-XML |
| rhodolith necklace · 35608 | DATA-ONLY | S | C-XML |
| rice · 10126–10133 | DATA-ONLY | S | C-XML |
| richly ornamented floor · 51636 | DATA-ONLY | S | X-XML |
| rift archway · 23170–23177 | DATA-ONLY | S | C-XML |
| rift floor · 22893, 23048–23057, 23060, 23063, 23066, 23069, 23072, 23075, 23078, 23081, 23084, 23087, 23090, 23111–23113, 23363 | DATA-ONLY | S | C-XML |
| rift hole · 23364 | DATA-ONLY | S | C-XML |
| rift jag · 23178–23180, 23570 | DATA-ONLY | S | C-XML |
| rift lamp · 22725 | DATA-ONLY | S | C-XML |
| rift pinnacle · 23164–23169 | DATA-ONLY | S | C-XML |
| rift tapestry · 22732–22733 | DATA-ONLY | S | C-XML |
| rift wall · 23144–23153, 23189, 23191–23192, 23195–23213, 23354–23357 | DATA-ONLY | S | C-XML |
| rifty earth · 1091–1098, 1339, 1700–1702 | DATA-ONLY | S | C-XML |
| ring of ending · 20182 | DATA-ONLY | S | C-XML |
| Ring of Secret Thoughts · 31306 | DATA-ONLY | S | C-XML |
| ring of wishes · 3245 | DATA-ONLY | S | C-XML |
| Rita&#x27;s letter · 35291 | DATA-ONLY | S | C-XML |
| ritual notes · 36923 | DATA-ONLY | S | C-XML |
| ritual scissors · 31327 | DATA-ONLY | S | C-XML |
| roasted meat · 24492 | DATA-ONLY | S | C-XML |
| roc feather · 3254 | DATA-ONLY | S | C-XML |
| rock · 7062–7074, 7739, 21581–21585 | DATA-ONLY | S | C-XML |
| rock needles · 19778–19779 | DATA-ONLY | S | C-XML |
| rock soil · 290–292, 295–303, 4394–4410, 4503–4514, 5828–5839, 7356, 7880, 17667, 21966 | DATA-ONLY | S | C-XML |
| rockboy · 13413–13424 | DATA-ONLY | S | C-XML |
| rocking chair kit · 2778 | DATA-ONLY | S | C-XML |
| rocks · 602–603, 1100–1111 | DATA-ONLY | S | C-XML |
| rocks with moon paintings · 54261 | DATA-ONLY | S | X-XML |
| rocky archway · 12485–12486 | DATA-ONLY | S | C-XML |
| rocky floor · 12356–12367, 12379–12386 | DATA-ONLY | S | C-XML |
| rocky pillar · 12487–12488 | DATA-ONLY | S | C-XML |
| rocky wall · 12387–12402, 12406–12411, 12429–12430, 34211–34216 | DATA-ONLY | S | C-XML |
| rod · 11826, 11828 | DATA-ONLY | S | C-XML |
| rod of carving · 23339–23342, 23659–23661 | DATA-ONLY | S | C-XML |
| rod of mayhem · 23232, 23242, 23252, 23262, 23665–23667 | DATA-ONLY | S | C-XML |
| rod of remedy · 23299–23302, 23643, 23645–23646 | DATA-ONLY | S | C-XML |
| rods · 11825, 11827 | DATA-ONLY | S | C-XML |
| rolled-up parchment · 22706 | DATA-ONLY | S | C-XML |
| rolling pin · 12789 | DATA-ONLY | S | C-XML |
| roof · 5033–5044, 5401–5403, 8218, 8619–8644, 8844–8851, 9408–9423, 11169–11181, 11221–11231, 17578–17597, 17630–17651, 17658–17665, 17803–17806, 20801–20806 | DATA-ONLY | S | C-XML |
| roof · 20807–20887, 28700, 29178–29245 | DATA-ONLY | S | C-XML |
| roof · 29246–29249, 29251, 29253–29273, 33654–33683, 33692–33704 | DATA-ONLY | S | C-XML |
| root · 18533–18557 | DATA-ONLY | S | C-XML |
| root vegetable dish · 12656 | DATA-ONLY | S | C-XML |
| rooted evil · 19767, 20104, 20112 | DATA-ONLY | S | C-XML |
| rope · 6981–6983, 7895, 31366 | DATA-ONLY | S | C-XML |
| rope bridge · 2253–2254, 2259–2262, 6209–6214 | DATA-ONLY | S | C-XML |
| rope railing · 2265–2288 | DATA-ONLY | S | C-XML |
| rope-ladder · 5542 | DATA-ONLY | S | C-XML |
| rose arch · 25499–25504, 25635–25640 | DATA-ONLY | S | C-XML |
| rose milk cake · 48238 | DATA-ONLY | S | C-APP |
| rose milk cake recipe · 48480 | DATA-ONLY | S | C-APP |
| rosebush · 3676–3680, 29993 | DATA-ONLY | S | C-XML |
| rosetta window · 20461–20466 | DATA-ONLY | S | C-XML |
| Rotrender claw · 50066 | DATA-ONLY | S | X-XML |
| Rotrender scalp · 50065 | DATA-ONLY | S | X-XML |
| Rotrender&#x27;s sceptre · 50051–50052 | DATA-ONLY | S | C-APP |
| rotworm balloon · 37276 | DATA-ONLY | S | C-XML |
| rotworm head balloon · 37277 | DATA-ONLY | S | C-XML |
| rough clay statue · 10423 | DATA-ONLY | S | C-XML |
| royal blossom · 3663–3665 | DATA-ONLY | S | C-XML |
| royal emblems · 13903, 13906 | DATA-ONLY | S | C-XML |
| royal rubber duck · 53179 | DATA-ONLY | S | G-APP |
| rubbish · 3108–3109, 3126–3128, 12604–12616 | DATA-ONLY | S | C-XML |
| rubbish amulet · 25296 | DATA-ONLY | S | C-XML |
| rubble · 5618–5623, 5707–5709, 5866–5868, 20937–20940, 21150 | DATA-ONLY | S | C-XML |
| rudder blade · 4965–4970 | DATA-ONLY | S | C-XML |
| rudder of the boat · 1751–1754 | DATA-ONLY | S | C-XML |
| ruddy obelisk · 30448–30449 | DATA-ONLY | S | C-XML |
| ruddy rock · 22283–22289 | DATA-ONLY | S | C-XML |
| ruined ancient wall · 30764–30771, 30827–30832 | DATA-ONLY | S | C-XML |
| ruined column · 38001, 38004, 38010, 38013 | DATA-ONLY | S | C-XML |
| ruined dark wall · 49287, 49664–49677 | DATA-ONLY | S | C-XML |
| ruined foundation · 20217–20218 | DATA-ONLY | S | C-XML |
| ruined pillar · 20219–20220, 20226–20227 | DATA-ONLY | S | C-XML |
| ruined plant tub · 24076–24083 | DATA-ONLY | S | C-XML |
| ruined roof · 19628–19648, 19651–19670, 19672–19674, 19678–19688, 19691, 19693–19703, 19706–19715, 19717–19728, 19730–19736, 19740, 19742–19756 | DATA-ONLY | S | C-XML |
| ruined sculpture · 24088 | DATA-ONLY | S | C-XML |
| ruined stairs · 19590–19591, 20142–20143 | DATA-ONLY | S | C-XML |
| ruined wall · 19413, 19415, 19521–19529, 32340–32344, 32435, 32444–32447, 32450–32456, 32461 | DATA-ONLY | S | C-XML |
| ruined window · 19430–19436, 19517–19518, 19790 | DATA-ONLY | S | C-XML |
| rungs in the wall · 20573, 20578, 21140 | DATA-ONLY | S | C-XML |
| runlet · 20797–20800 | DATA-ONLY | S | C-XML |
| rush wood · 30224 | DATA-ONLY | S | C-XML |
| rusty anchor · 5443 | DATA-ONLY | S | C-XML |
| rusty boots · 8903–8905 | DATA-ONLY | S | C-XML |
| rusty weapon · 8891–8893 | DATA-ONLY | S | C-XML |
| sack of herbs · 12671 | DATA-ONLY | S | C-XML |
| sacramental wine · 36601 | DATA-ONLY | S | C-XML |
| sacred bowl of purification · 11347 | DATA-ONLY | S | C-XML |
| sacred statue · 2062–2065 | DATA-ONLY | S | C-XML |
| sacrificial altar · 49406–49407 | DATA-ONLY | S | C-XML |
| sacrificial plate · 43891 | DATA-ONLY | S | C-XML |
| sacrificial stone · 3519–3522, 3525–3532, 49405 | DATA-ONLY | S | C-XML |
| sacrophagus · 29349–29350 | DATA-ONLY | S | C-XML |
| sail · 1749–1750, 4953–4960 | DATA-ONLY | S | C-XML |
| sailor&#x27;s backpack · 53192 | DATA-ONLY | S | G-APP |
| salt incrusted floor · 22410–22457 | DATA-ONLY | S | C-XML |
| sample of bluish tide veil · 53692 | DATA-ONLY | S | X-XML |
| sample of bluish whisper reed · 53693 | DATA-ONLY | S | X-XML |
| sample of sand wasp honey · 8760 | DATA-ONLY | S | C-XML |
| sample of venorean spice · 8759 | DATA-ONLY | S | C-XML |
| sanctified grave · 1979 | DATA-ONLY | S | C-XML |
| sand · 104, 231, 614, 959–966, 979–991, 1703–1715, 4585–4596, 4749–4772, 5730, 7738, 8770, 9174, 9524–9526, 9528–9531, 9720–9732, 10160–10171, 10228–10243, 10248–10271, 11925 | DATA-ONLY | S | C-XML |
| sand · 11942, 12262–12274, 12516, 18400–18405, 19099, 19401–19404, 20325–20327, 24437, 28654, 32382–32410 | DATA-ONLY | S | C-XML |
| sand floor · 53590 | DATA-ONLY | S | C-APP |
| sand floor in a bucket · 53589 | DATA-ONLY | S | C-APP |
| sand tile · 11842–11858, 11947–11950 | DATA-ONLY | S | C-XML |
| sand toys · 49156 | DATA-ONLY | S | C-APP |
| sand trickle · 18609–18614 | DATA-ONLY | S | C-XML |
| sandscourge figurine · 35590 | DATA-ONLY | S | C-XML |
| sandstone · 923–936, 1316, 18880, 18882–18894, 31139 | DATA-ONLY | S | C-XML |
| sandstone floor · 415, 424–425, 8755 | DATA-ONLY | S | C-XML |
| sandstone mountain · 18630–18641, 18658–18659 | DATA-ONLY | S | C-XML |
| sandstone pillar · 2188 | DATA-ONLY | S | C-XML |
| sandstone railing · 2209–2216 | DATA-ONLY | S | C-XML |
| sandstone room divider · 53622 | DATA-ONLY | S | C-APP |
| sandstone statue · 2034, 2189, 34110 | DATA-ONLY | S | C-XML |
| sandstone tile · 422, 7350 | DATA-ONLY | S | C-XML |
| sandstone wall · 478, 480, 1305–1315, 1317–1333, 1345–1355 | DATA-ONLY | S | C-XML |
| sandstone window · 1744–1747 | DATA-ONLY | S | C-XML |
| sandtimer · 32768 | DATA-ONLY | S | C-XML |
| sandy rock pile · 18621–18622, 18624–18625, 18629 | DATA-ONLY | S | C-XML |
| sandy tile · 11926–11941, 11943–11946 | DATA-ONLY | S | C-XML |
| santa music box · 20314 | DATA-ONLY | S | C-XML |
| Santas Mailbox · 3221 | DATA-ONLY | S | C-XML |
| sapphire necklace · 35604 | DATA-ONLY | S | C-XML |
| sapphire stand · 10977 | DATA-ONLY | S | C-XML |
| sarcophagus · 205–206, 209–210, 1992–1995, 7361–7362, 7474–7475, 12461–12464, 35977–35978, 35980–35995 | DATA-ONLY | S | C-XML |
| saturated painted bandages · 51512 | DATA-ONLY | S | X-XML |
| saw · 17405–17406, 17521–17522 | DATA-ONLY | S | C-XML |
| scale roof · 9967–9979 | DATA-ONLY | S | C-XML |
| scarab ornament · 2616–2617 | DATA-ONLY | S | C-XML |
| scattered crystals · 15846–15862 | DATA-ONLY | S | C-XML |
| sceptre of sun and sea · 31414 | DATA-ONLY | S | C-XML |
| sceptre part · 11368–11370 | DATA-ONLY | S | C-XML |
| scholar bust · 27990–27993, 27996–28007 | DATA-ONLY | S | C-XML |
| scimitar · 5859 | DATA-ONLY | S | C-XML |
| scorcher · 21431 | DATA-ONLY | S | C-XML |
| scorpion · 31485 | DATA-ONLY | S | C-XML |
| scorpion altar · 12474–12475, 12491–12492 | DATA-ONLY | S | C-XML |
| scorpion grave · 31668–31669 | DATA-ONLY | S | C-XML |
| scorpion ornament · 12441–12442 | DATA-ONLY | S | C-XML |
| scorpion pillar · 12476 | DATA-ONLY | S | C-XML |
| screw · 5028–5030 | DATA-ONLY | S | C-XML |
| screwdriver holder · 9166 | DATA-ONLY | S | C-XML |
| scribbler&#x27;s hand · 28188 | DATA-ONLY | S | C-XML |
| scroll · 27920–27923 | DATA-ONLY | S | C-XML |
| scroll of ascension · 22772 | DATA-ONLY | S | C-XML |
| scrying ball · 10186 | DATA-ONLY | S | C-XML |
| scrying crystal ball · 132 | DATA-ONLY | S | C-XML |
| sea anemone · 5417 | DATA-ONLY | S | C-XML |
| sea captain soul core · 53146 | DATA-ONLY | S | C-APP |
| sea floor · 13533–13538 | DATA-ONLY | S | C-XML |
| sea plant · 25348–25349 | DATA-ONLY | S | C-XML |
| Seal of Quality · 34079 | DATA-ONLY | S | C-XML |
| sealed door · 51777–51778 | DATA-ONLY | S | X-XML |
| sealed passage · 53841 | DATA-ONLY | S | X-XML |
| searing fire · 7465–7473 | DATA-ONLY | S | C-XML |
| seashell · 196, 28651 | DATA-ONLY | S | C-XML |
| seashell book · 14014–14016, 14173–14175 | DATA-ONLY | S | C-XML |
| seashell bookcase · 14066–14071 | DATA-ONLY | S | C-XML |
| seaweed · 13677, 39551 | DATA-ONLY | S | C-XML |
| secret instruction · 31434 | DATA-ONLY | S | C-XML |
| secret letter · 402 | DATA-ONLY | S | C-XML |
| secret map · 28908 | DATA-ONLY | S | C-XML |
| sensing crown · 50313 | DATA-ONLY | S | X-XML |
| sentient oak · 25405–25407 | DATA-ONLY | S | C-XML |
| sentient stone · 25446–25465 | DATA-ONLY | S | C-XML |
| sequoia trunk · 30407, 30416–30417 | DATA-ONLY | S | C-XML |
| serpent decoration · 9796–9801, 9980–9991, 10058–10061 | DATA-ONLY | S | C-XML |
| serpent ground · 9929–9951 | DATA-ONLY | S | C-XML |
| serpent shield · 9514–9515 | DATA-ONLY | S | C-XML |
| serpent&#x27;s statue · 9792–9793 | DATA-ONLY | S | C-XML |
| seven cans · 24479 | DATA-ONLY | S | C-XML |
| several oxalis · 22647 | DATA-ONLY | S | C-XML |
| several skulls · 50237 | DATA-ONLY | S | C-APP |
| sewer cover · 20490, 21034, 21139 | DATA-ONLY | S | C-XML |
| sewer duct · 20580, 20582 | DATA-ONLY | S | C-XML |
| sewer grate · 435, 7750, 21298 | DATA-ONLY | S | C-XML |
| sewer pipe · 20518–20532 | DATA-ONLY | S | C-XML |
| sewing table · 24414, 24842 | DATA-ONLY | S | C-XML |
| shackles · 5480–5481 | DATA-ONLY | S | C-XML |
| shadow bite plant · 27459 | DATA-ONLY | S | C-XML |
| shadow nexus · 7925 | DATA-ONLY | S | C-XML |
| shadow plant · 3683 | DATA-ONLY | S | C-XML |
| shadowy statue · 748 | DATA-ONLY | S | C-XML |
| shaggy ogre bag · 22763 | DATA-ONLY | S | C-XML |
| shallow water · 629–634, 880–891, 4598–4602, 4610–4611, 4621–4652, 4654–4655, 4809–4814, 4817–4820, 6627–6682, 6687–6694, 8035, 13988–13989, 21302–21307, 21311–21318 | DATA-ONLY | S | C-XML |
| shallow water · 21319–21322, 21414, 31171–31182, 31454–31461, 38112–38113, 38115–38144, 38372–38381, 38479–38488, 38749, 38875, 39004–39035, 39116, 39612–39615 | DATA-ONLY | S | C-XML |
| shark fin · 5704–5705, 5738 | DATA-ONLY | S | C-XML |
| shatterstorm arrow · 53168 | DATA-ONLY | S | X-XML |
| shelf · 12640–12641 | DATA-ONLY | S | C-XML |
| shell · 5679 | DATA-ONLY | S | C-XML |
| shell gauge · 53783 | DATA-ONLY | S | X-XML |
| shield · 7234–7235, 7238–7241, 8599–8604 | DATA-ONLY | S | C-XML |
| shield and sword · 8597–8598 | DATA-ONLY | S | C-XML |
| shield of destiny · 22889 | DATA-ONLY | S | C-XML |
| shield of endless search · 30181–30182 | DATA-ONLY | S | C-XML |
| shielded astral glyph · 24226 | DATA-ONLY | S | C-XML |
| shimmer ball · 12734, 12807 | DATA-ONLY | S | C-XML |
| shimmer glower · 12735 | DATA-ONLY | S | C-XML |
| shimmer swimmer · 12557 | DATA-ONLY | S | C-XML |
| shimmering pearl · 39135 | DATA-ONLY | S | C-XML |
| Shimun&#x27;s list · 31714 | DATA-ONLY | S | C-XML |
| ship · 4881–4903 | DATA-ONLY | S | C-XML |
| ship cabin wall · 230, 4904–4908, 4910, 4915–4916, 4919, 5002–5005 | DATA-ONLY | S | C-XML |
| ship rail · 4909, 4918 | DATA-ONLY | S | C-XML |
| ship railing · 4917, 4920–4939, 5001 | DATA-ONLY | S | C-XML |
| ship rudder · 7220–7227 | DATA-ONLY | S | C-XML |
| ship rudder hole · 7219 | DATA-ONLY | S | C-XML |
| ship&#x27;s telescope · 938, 3488–3491 | DATA-ONLY | S | C-XML |
| short pillar · 2255–2258 | DATA-ONLY | S | C-XML |
| shovel · 7883, 7894, 15689 | DATA-ONLY | S | C-XML |
| shrine · 10225–10226, 33018–33025 | DATA-ONLY | S | C-XML |
| sickbay cabinet · 50178–50180 | DATA-ONLY | S | C-APP |
| sickbay table · 50173–50175 | DATA-ONLY | S | C-APP |
| sieved sand · 49802–49817 | DATA-ONLY | S | X-XML |
| Sight of Surrender&#x27;s plushie · 32077 | DATA-ONLY | S | C-XML |
| sighting bed · 51786–51788, 51790–51797 | DATA-ONLY | S | C-APP |
| sighting cabinet · 51770–51771 | DATA-ONLY | S | C-APP |
| sighting chair · 51761–51764 | DATA-ONLY | S | C-APP |
| sighting chest · 51765–51768 | DATA-ONLY | S | C-APP |
| sighting lamp · 51772–51773 | DATA-ONLY | S | C-APP |
| sighting table · 51769 | DATA-ONLY | S | C-APP |
| sightingbed · 51789 | DATA-ONLY | S | C-APP |
| sign · 2012–2017, 2023–2024, 5331–5388, 17725–17800, 17862–17867 | DATA-ONLY | S | C-XML |
| sign of Uman · 24195–24196 | DATA-ONLY | S | C-XML |
| sign of Uman and Zathroth · 24199–24200 | DATA-ONLY | S | C-XML |
| sign of Zathroth · 24197–24198 | DATA-ONLY | S | C-XML |
| signed contract · 128 | DATA-ONLY | S | C-XML |
| silver and a golden hand · 38843 | DATA-ONLY | S | C-XML |
| silver Fafnar trophy · 9627 | DATA-ONLY | S | C-XML |
| silver goblet · 7370 | DATA-ONLY | S | C-XML |
| silver hand · 38649 | DATA-ONLY | S | C-XML |
| silver key · 21392, 29304 | DATA-ONLY | S | C-XML |
| silver mask · 31370 | DATA-ONLY | S | C-XML |
| silver nugget · 27489 | DATA-ONLY | S | C-XML |
| silver rune emblem · 11611, 11613, 11617, 11619, 11621, 11623, 11625, 11627, 11629, 11631, 11633, 11635, 11637, 11639, 11641, 11643, 11645, 11647, 11649 | DATA-ONLY | S | C-XML |
| silver vein · 22075, 27283–27288 | DATA-ONLY | S | C-XML |
| simple dagger · 21430 | DATA-ONLY | S | C-XML |
| singer · 37238–37239 | DATA-ONLY | S | C-XML |
| single oxalis · 22646 | DATA-ONLY | S | C-XML |
| Siramal&#x27;s golden bug trophy · 14673 | DATA-ONLY | S | C-XML |
| six cans · 24480 | DATA-ONLY | S | C-XML |
| skelaptor · 44094–44097 | DATA-ONLY | S | C-APP |
| skeleton · 212–213, 216–217, 6523–6524, 8605–8606, 28517, 30000 | DATA-ONLY | S | C-XML |
| skewered fish · 54638 | DATA-ONLY | S | X-XML |
| skill trainer · 16198–16202, 50296 | DATA-ONLY | S | C-XML |
| skill trainer · 52963 | DATA-ONLY | S | X-XML |
| skull · 3132, 5015–5016, 7558, 7563, 7568–7569, 7574–7575, 9175, 9590, 10876, 11959–11960, 11965–11966, 12194, 12198, 12200–12201, 19081, 30207 | DATA-ONLY | S | C-XML |
| skull cabinet · 45327 | DATA-ONLY | S | C-APP |
| skull candle · 5024 | DATA-ONLY | S | C-XML |
| skull carpet · 53585–53586 | DATA-ONLY | S | C-APP |
| skull decoration · 9805–9806 | DATA-ONLY | S | C-XML |
| skull of a caveman · 10159 | DATA-ONLY | S | C-XML |
| skull orchid · 22645 | DATA-ONLY | S | C-XML |
| skull pillar · 7058, 10837–10839, 10841 | DATA-ONLY | S | C-XML |
| skull stone · 10134–10139 | DATA-ONLY | S | C-XML |
| skull tendril · 52715 | DATA-ONLY | S | X-XML |
| skullfrost figurine · 51751 | DATA-ONLY | S | C-APP |
| sky cake carpet · 37289 | DATA-ONLY | S | C-XML |
| sky Tibia carpet · 37296 | DATA-ONLY | S | C-XML |
| slab · 28471–28472 | DATA-ONLY | S | C-XML |
| slab with a flame · 28470 | DATA-ONLY | S | C-XML |
| slab with a hyaena · 34104 | DATA-ONLY | S | C-XML |
| slab with a lizard · 34106 | DATA-ONLY | S | C-XML |
| slab with a scorpion · 34107 | DATA-ONLY | S | C-XML |
| slab with a skull · 28473, 32627 | DATA-ONLY | S | C-XML |
| slab with a snake · 34105 | DATA-ONLY | S | C-XML |
| slab with a spiral · 28474 | DATA-ONLY | S | C-XML |
| slain Realityquake · 23568–23569 | DATA-ONLY | S | C-XML |
| slant · 23879–23883 | DATA-ONLY | S | C-XML |
| slate · 25114–25123 | DATA-ONLY | S | C-XML |
| slate floor · 28284–28292, 28294–28304, 28306–28317 | DATA-ONLY | S | C-XML |
| slayer of carving · 23307–23310, 23616, 23618, 23621 | DATA-ONLY | S | C-XML |
| slayer of mayhem · 23224, 23234, 23244, 23254, 23580–23582 | DATA-ONLY | S | C-XML |
| slayer of remedy · 23267–23270, 23601–23602, 23604 | DATA-ONLY | S | C-XML |
| sled · 7264–7265, 7267 | DATA-ONLY | S | C-XML |
| sleeping carnisylvan · 36084, 36094–36096 | DATA-ONLY | S | C-XML |
| sleeping dragon · 11394–11404 | DATA-ONLY | S | C-XML |
| sleeping hyaena · 22664 | DATA-ONLY | S | C-XML |
| sleepless twine · 19919–19924, 20099–20100, 20118–20119 | DATA-ONLY | S | C-XML |
| slightly feline statue · 21390 | DATA-ONLY | S | C-XML |
| slime · 8417–8418, 20791–20796, 20953–20971, 21115–21120, 21772–21774, 21778–21785 | DATA-ONLY | S | C-XML |
| slime fungus · 12067–12068, 12073, 12075–12076, 12083–12084, 12345–12355 | DATA-ONLY | S | C-XML |
| slime fungus ulcer · 32174–32175 | DATA-ONLY | S | C-XML |
| slime slide · 21046–21049, 21335–21336 | DATA-ONLY | S | C-XML |
| slime table mushroom · 3910–3912 | DATA-ONLY | S | C-XML |
| slime table mushrooms · 3913 | DATA-ONLY | S | C-XML |
| slimy growth · 19315–19325, 19338–19350, 19375–19378, 21064–21087 | DATA-ONLY | S | C-XML |
| slimy wall · 5562–5563 | DATA-ONLY | S | C-XML |
| sloth · 49227–49229 | DATA-ONLY | S | C-APP |
| sludge fern · 3694 | DATA-ONLY | S | C-XML |
| slumbering tree · 18444 | DATA-ONLY | S | C-XML |
| small amphora · 31119–31124, 31126, 39108–39115 | DATA-ONLY | S | C-XML |
| small ancient stone sphere · 50132 | DATA-ONLY | S | X-XML |
| small balcony · 8691–8694, 8731–8736 | DATA-ONLY | S | C-XML |
| small bamboo shelf · 2461–2464 | DATA-ONLY | S | C-XML |
| small basalt wall · 14867–14869 | DATA-ONLY | S | C-XML |
| small basin · 1940 | DATA-ONLY | S | C-XML |
| small birch · 18443 | DATA-ONLY | S | C-XML |
| small blue crystals · 14958 | DATA-ONLY | S | C-XML |
| small boat · 1755–1764 | DATA-ONLY | S | C-XML |
| small branches · 5560–5561 | DATA-ONLY | S | C-XML |
| small broken pressure gauge · 20776–20779 | DATA-ONLY | S | C-XML |
| small brook · 18838–18853, 19491–19492 | DATA-ONLY | S | C-XML |
| small cactus tree · 30420 | DATA-ONLY | S | C-XML |
| small cask · 2525 | DATA-ONLY | S | C-XML |
| small coral · 13678, 39552, 39555 | DATA-ONLY | S | C-XML |
| small cortinarius mushrooms · 15122 | DATA-ONLY | S | C-XML |
| small crack in the ice · 7185–7186 | DATA-ONLY | S | C-XML |
| small creatures in jars · 50220 | DATA-ONLY | S | C-APP |
| small dwelling in a log · 25321–25322 | DATA-ONLY | S | C-XML |
| small fern · 3754 | DATA-ONLY | S | C-XML |
| small fir tree · 3682, 12188 | DATA-ONLY | S | C-XML |
| small fire elemental · 49265–49267 | DATA-ONLY | S | C-APP |
| small fish · 5553 | DATA-ONLY | S | C-XML |
| small fly agarics · 25387–25388 | DATA-ONLY | S | C-XML |
| small fossil volute · 13156 | DATA-ONLY | S | C-XML |
| small gems · 8651–8652 | DATA-ONLY | S | C-XML |
| small gloothworm tubes · 21826–21829, 21844–21845 | DATA-ONLY | S | C-XML |
| small glowing fruits · 18899–18901, 25875–25878 | DATA-ONLY | S | C-XML |
| small glowing mushrooms · 15118–15120, 15129 | DATA-ONLY | S | C-XML |
| small golden scorpion · 12470–12471 | DATA-ONLY | S | C-XML |
| small golden taboret · 12477 | DATA-ONLY | S | C-XML |
| small gomphidius mushroom · 15123 | DATA-ONLY | S | C-XML |
| small green crystals · 14952 | DATA-ONLY | S | C-XML |
| small harvestable crystals · 27507–27508 | DATA-ONLY | S | C-XML |
| small hole · 387 | DATA-ONLY | S | C-XML |
| small ichor thistle · 19773–19777 | DATA-ONLY | S | C-XML |
| small insectoid hairs · 13376–13377 | DATA-ONLY | S | C-XML |
| small instable vortex · 20250–20251 | DATA-ONLY | S | C-XML |
| small jar · 31077–31078 | DATA-ONLY | S | C-XML |
| small juniper tree · 22294 | DATA-ONLY | S | C-XML |
| small lamp · 9059 | DATA-ONLY | S | C-XML |
| small lava cracks · 5814–5827, 5840–5851, 7354 | DATA-ONLY | S | C-XML |
| small lava pillar · 25161–25165 | DATA-ONLY | S | C-XML |
| small lava pool · 25156–25160 | DATA-ONLY | S | C-XML |
| small lit pagoda · 2075 | DATA-ONLY | S | C-XML |
| small menhir · 18452 | DATA-ONLY | S | C-XML |
| small moist stones · 13161–13167 | DATA-ONLY | S | C-XML |
| small mudpit · 10675–10681 | DATA-ONLY | S | C-XML |
| small pagoda · 2074 | DATA-ONLY | S | C-XML |
| small pearl flower · 3900 | DATA-ONLY | S | C-XML |
| small pile of book · 31707 | DATA-ONLY | S | C-XML |
| small pillar · 19414, 19416, 20257–20258 | DATA-ONLY | S | C-XML |
| small plant house · 25311–25320 | DATA-ONLY | S | C-XML |
| small pottery bowl · 31073–31074 | DATA-ONLY | S | C-XML |
| small pressure gauge · 20701–20704 | DATA-ONLY | S | C-XML |
| small red crystals · 14964 | DATA-ONLY | S | C-XML |
| small rock needles · 19780–19781 | DATA-ONLY | S | C-XML |
| small roof · 8501–8502 | DATA-ONLY | S | C-XML |
| small ruined wall · 19514–19516, 19530–19549 | DATA-ONLY | S | C-XML |
| small sail · 1765–1766 | DATA-ONLY | S | C-XML |
| small shed · 12624–12631 | DATA-ONLY | S | C-XML |
| small snake head · 5057–5060 | DATA-ONLY | S | C-XML |
| small stones · 25368–25380, 25643, 26143 | DATA-ONLY | S | C-XML |
| small stream · 14913–14927, 14929–14931, 15488–15505, 15616–15619, 18854–18861 | DATA-ONLY | S | C-XML |
| small totem pole · 2299 | DATA-ONLY | S | C-XML |
| small tower · 8477–8488 | DATA-ONLY | S | C-XML |
| small training log · 50139 | DATA-ONLY | S | X-XML |
| small tree · 38477 | DATA-ONLY | S | C-XML |
| small trimmed tree · 24017–24020 | DATA-ONLY | S | C-XML |
| small tuft palm · 22297 | DATA-ONLY | S | C-XML |
| small twilight morels · 25393–25394 | DATA-ONLY | S | C-XML |
| small vase · 31075–31076, 31079–31080 | DATA-ONLY | S | C-XML |
| small volcano · 49259 | DATA-ONLY | S | C-APP |
| small wall · 20407–20418 | DATA-ONLY | S | C-XML |
| small white beech mushrooms · 15121 | DATA-ONLY | S | C-XML |
| small window · 8814–8815, 17528–17531 | DATA-ONLY | S | C-XML |
| small wooden fence · 17232–17234, 17929–17932 | DATA-ONLY | S | C-XML |
| small yellow pincher bush · 24038 | DATA-ONLY | S | C-XML |
| smelly leather legs · 21418 | DATA-ONLY | S | C-XML |
| smelly slime · 31968 | DATA-ONLY | S | C-XML |
| smoke · 2136, 19237–19242, 19244, 19252–19270, 33769 | DATA-ONLY | S | C-XML |
| smoldering bonfire · 30254 | DATA-ONLY | S | C-XML |
| snail shell house · 25323–25330 | DATA-ONLY | S | C-XML |
| snake god trophy · 11694 | DATA-ONLY | S | C-XML |
| snake maw · 30422, 31336 | DATA-ONLY | S | C-XML |
| snake nest bush · 3746 | DATA-ONLY | S | C-XML |
| snake ornament · 546–561 | DATA-ONLY | S | C-XML |
| snake statue · 38474 | DATA-ONLY | S | C-XML |
| snake wall · 2077, 2079 | DATA-ONLY | S | C-XML |
| sneeze blossom · 3891 | DATA-ONLY | S | C-XML |
| sneeze bossom · 20132 | DATA-ONLY | S | C-XML |
| sniper arrow · 22048 | DATA-ONLY | S | C-XML |
| snow · 799, 6580–6593, 6609–6626, 6757–6760, 6838, 21965 | DATA-ONLY | S | C-XML |
| snow heap · 611 | DATA-ONLY | S | C-XML |
| snowball · 44072 | DATA-ONLY | S | C-APP |
| snowball with ice shards · 53855 | DATA-ONLY | S | X-APP |
| snowbash figurine · 35589 | DATA-ONLY | S | C-XML |
| snowflakes · 29340–29341, 30120–30121 | DATA-ONLY | S | C-XML |
| snowman · 7171–7173, 30336 | DATA-ONLY | S | C-XML |
| snowy birch tree · 4433 | DATA-ONLY | S | C-XML |
| snowy dead tree · 3608, 7020–7022 | DATA-ONLY | S | C-XML |
| snowy fir tree · 3609 | DATA-ONLY | S | C-XML |
| snowy pine tree · 7023 | DATA-ONLY | S | C-XML |
| snowy stone · 6999–7019 | DATA-ONLY | S | C-XML |
| socket · 17340 | DATA-ONLY | S | C-XML |
| soft green chair · 14237 | DATA-ONLY | S | C-XML |
| soft hammer · 30194 | DATA-ONLY | S | C-XML |
| soft piece of cloth · 21869 | DATA-ONLY | S | C-XML |
| solid water · 38029–38036 | DATA-ONLY | S | C-XML |
| solstice tree · 9995, 10000 | DATA-ONLY | S | C-XML |
| some cracks · 6284–6285, 6290–6297, 21973 | DATA-ONLY | S | C-XML |
| some crystals · 39484–39495 | DATA-ONLY | S | C-XML |
| some golem parts · 39818 | DATA-ONLY | S | C-APP |
| some leaves · 6270–6273 | DATA-ONLY | S | C-XML |
| some pieces of wood · 2744, 32002 | DATA-ONLY | S | C-XML |
| some skulls · 5017–5018 | DATA-ONLY | S | C-XML |
| some sunflowers · 3666 | DATA-ONLY | S | C-XML |
| some troll food · 49904 | DATA-ONLY | S | X-XML |
| some twigs · 10481–10488 | DATA-ONLY | S | C-XML |
| some wood · 3107 | DATA-ONLY | S | C-XML |
| something crawling · 193, 195, 7519, 8180 | DATA-ONLY | S | C-XML |
| something sparkling · 1722–1723 | DATA-ONLY | S | C-XML |
| soot · 20897–20900, 20909–20916 | DATA-ONLY | S | C-XML |
| sorc and druid attack rune · 17112 | DATA-ONLY | S | C-XML |
| sorcerer pedestal · 44640 | DATA-ONLY | S | C-XML |
| sorcerer pedestal · 54392 | DATA-ONLY | S | X-XML |
| sorcerer statue · 8006–8009 | DATA-ONLY | S | C-XML |
| sorcerer test weapon TEST · 28466 | DATA-ONLY | S | C-XML |
| soul contract · 10028 | DATA-ONLY | S | C-XML |
| soup kettle · 11811 | DATA-ONLY | S | C-XML |
| spark of light · 21809 | DATA-ONLY | S | C-XML |
| sparkling gem · 1012 | DATA-ONLY | S | C-XML |
| sparkling gems · 1013–1018, 1022–1024, 7996–8005, 9254 | DATA-ONLY | S | C-XML |
| special bat coffin · 51526–51527 | DATA-ONLY | S | X-XML |
| special flask · 107, 110, 125–126 | DATA-ONLY | S | C-XML |
| spell rune · 3150–3151, 3154, 3157, 3159, 3162–3163, 3167–3171, 3181, 3183–3187, 3193–3194, 3196, 3199, 3201, 8091 | DATA-ONLY | S | C-XML |
| sphinx statue · 30454–30469, 30919–30926 | DATA-ONLY | S | C-XML |
| spicy frog · 31964 | DATA-ONLY | S | C-XML |
| spider · 21830–21832, 21878 | DATA-ONLY | S | C-XML |
| spider egg · 181, 233 | DATA-ONLY | S | C-XML |
| spider victim · 199–202 | DATA-ONLY | S | C-XML |
| spider web · 182–187, 190–192, 23736 | DATA-ONLY | S | C-XML |
| spider webs · 9440–9441, 9443–9444 | DATA-ONLY | S | C-XML |
| spiderweb clouds shreds · 31339 | DATA-ONLY | S | C-XML |
| spike of a crystal drill · 18373–18381 | DATA-ONLY | S | C-XML |
| spike trap · 23370, 23372 | DATA-ONLY | S | C-XML |
| spikes · 7232–7233 | DATA-ONLY | S | C-XML |
| spiral shell · 5680 | DATA-ONLY | S | C-XML |
| spire · 38005–38007, 38014–38016 | DATA-ONLY | S | C-XML |
| spire palm · 38825 | DATA-ONLY | S | C-XML |
| spirit container · 44527–44528 | DATA-ONLY | S | C-APP |
| splint · 39144 | DATA-ONLY | S | C-XML |
| sponge · 13672–13673, 39558 | DATA-ONLY | S | C-XML |
| spooky chest · 45323–45325 | DATA-ONLY | S | C-APP |
| spooky mirror · 45354 | DATA-ONLY | S | C-APP |
| spool of steel silk yarn · 21820 | DATA-ONLY | S | C-XML |
| spoon · 3468 | DATA-ONLY | S | C-XML |
| spoon with a ribbon · 12175 | DATA-ONLY | S | C-XML |
| spring board · 39753 | DATA-ONLY | S | C-XML |
| spume · 20653–20657 | DATA-ONLY | S | C-XML |
| spying eye · 23512 | DATA-ONLY | S | C-XML |
| stack of books · 27897 | DATA-ONLY | S | C-XML |
| stacke · 10096 | DATA-ONLY | S | C-XML |
| stained glass window · 49739, 49742, 49934–49935 | DATA-ONLY | S | X-XML |
| stair · 49778 | DATA-ONLY | S | C-XML |
| stairs · 413–414, 428, 437–438, 469, 566–567, 859, 1947, 4823–4826, 5081, 5257–5259, 8690, 14133–14135, 15718, 16265–16272, 17394–17395, 20123–20124, 20259–20263, 20328–20336, 20491–20496, 20750–20755, 21365, 21564, 21566, 21568, 21570, 22156, 22517, 22565–22566, 22749, 39919, 39921, 39923, 39925, 40262–40263, 40279, 40281, 40296, 40298, 40302, 40428, 40430, 40432, 40434, 42390–42397, 42618–42623, 42632, 42964–42971, 43129–43134, 44270–44271, 49161 | DATA-ONLY | S | C-XML |
| stairs · 49662–49663, 50547, 50551, 50553, 50555, 51874–51877, 53440–53441, 54578, 54581 | DATA-ONLY | S | X-XML |
| stairway · 485 | DATA-ONLY | S | C-XML |
| stalagmites · 388–389, 392–393, 15143 | DATA-ONLY | S | C-XML |
| stand · 9101 | DATA-ONLY | S | C-XML |
| standing mirror · 2453 | DATA-ONLY | S | C-XML |
| star blossom · 38290 | DATA-ONLY | S | C-XML |
| star blossom leaf · 38291–38294 | DATA-ONLY | S | C-XML |
| star leaves · 38267–38289, 38295–38305 | DATA-ONLY | S | C-XML |
| starfish · 5416, 24438 | DATA-ONLY | S | C-XML |
| starlight buttercup · 18447 | DATA-ONLY | S | C-XML |
| statue · 2026, 4060, 7951–7952, 8323–8324, 8327–8328, 8390, 8681–8683, 8836–8837, 9432–9437, 10322, 10975–10976, 11696–11697, 34228–34231 | DATA-ONLY | S | C-XML |
| statue of a cobra · 50232 | DATA-ONLY | S | X-XML |
| statue of a crane · 50231 | DATA-ONLY | S | X-XML |
| statue of a demon · 50230 | DATA-ONLY | S | X-XML |
| statue of a gorilla · 50228 | DATA-ONLY | S | X-XML |
| statue of a locust · 50229 | DATA-ONLY | S | X-XML |
| statue of a warrior monk depicting the cat · 49848 | DATA-ONLY | S | X-XML |
| statue of a warrior monk depicting the cobra · 49845 | DATA-ONLY | S | X-XML |
| statue of a warrior monk depicting the dragon · 49849 | DATA-ONLY | S | X-XML |
| statue of a warrior monk depicting the frog · 49847 | DATA-ONLY | S | X-XML |
| statue of a warrior monk depicting the rotworm · 49846 | DATA-ONLY | S | X-XML |
| statue of Abyssador · 16232 | DATA-ONLY | S | C-XML |
| statue of bastesh · 30618–30619 | DATA-ONLY | S | C-XML |
| statue of Deathstrike · 16236 | DATA-ONLY | S | C-XML |
| statue of Devovorga · 4065 | DATA-ONLY | S | C-XML |
| statue of Fafnar · 9438–9439, 9625 | DATA-ONLY | S | C-XML |
| statue of fafnar · 31161–31162 | DATA-ONLY | S | C-XML |
| statue of Gnomevil · 16240 | DATA-ONLY | S | C-XML |
| statue of suon · 30616–30617 | DATA-ONLY | S | C-XML |
| statue of the merchant · 17957–17958 | DATA-ONLY | S | C-XML |
| statue of the snake god · 4850 | DATA-ONLY | S | C-XML |
| statue of werebadger · 27336–27337, 27348–27349 | DATA-ONLY | S | C-XML |
| statue of werebear · 27330–27331, 27342–27343 | DATA-ONLY | S | C-XML |
| statue of wereboar · 27334–27335, 27346–27347 | DATA-ONLY | S | C-XML |
| statue of werefox · 27338–27339, 27350–27351 | DATA-ONLY | S | C-XML |
| statue of werewolf · 27332–27333, 27340–27341, 27344–27345, 27352–27353 | DATA-ONLY | S | C-XML |
| steam · 8415–8416, 8425–8426 | DATA-ONLY | S | C-XML |
| steaming hot lava · 7821–7824, 7835–7840, 7844 | DATA-ONLY | S | C-XML |
| steel wall · 5008 | DATA-ONLY | S | C-XML |
| steering wheel · 4961–4964 | DATA-ONLY | S | C-XML |
| stepladder · 28209–28210 | DATA-ONLY | S | C-XML |
| stepping stones · 38348–38354, 38365–38371 | DATA-ONLY | S | C-XML |
| sticky elemental goo · 36617 | DATA-ONLY | S | C-XML |
| stone · 203–204, 207–208, 1129–1151, 1772–1776, 1778–1780, 1782–1793, 1843–1846, 1851, 1853, 1856, 1859–1875, 1901–1914, 3733, 5410–5411, 8812–8813, 10578–10587, 11971–11981, 11983–12000, 12007, 12144–12146, 12212–12213, 12247–12248, 12282–12284, 12294–12300, 15679–15681 | DATA-ONLY | S | C-XML |
| stone · 15682–15686, 15876–15887, 20135, 30274, 39553–39554, 39575–39576 | DATA-ONLY | S | C-XML |
| stone arch · 25350–25355 | DATA-ONLY | S | C-XML |
| stone archway · 1123–1126, 1566, 17171–17182, 17888–17894, 17896, 17899, 17910–17912 | DATA-ONLY | S | C-XML |
| stone base · 6851–6852, 6854–6857 | DATA-ONLY | S | C-XML |
| stone block · 15484–15487 | DATA-ONLY | S | C-XML |
| stone carving · 8933–8952 | DATA-ONLY | S | C-XML |
| stone coal basin · 2115 | DATA-ONLY | S | C-XML |
| stone coffin · 1983–1987, 29998–29999 | DATA-ONLY | S | C-XML |
| stone collumn · 50225–50226 | DATA-ONLY | S | X-XML |
| stone floor · 416, 418, 436, 499–504, 529–536, 562, 565, 568–570, 7353, 7355, 7770, 8757, 9848–9857, 10508–10519, 12066, 15641–15674, 18013, 20374–20391, 20533–20542, 20544–20569, 20712, 20760–20770 | DATA-ONLY | S | C-XML |
| stone floor · 20771, 21138, 21345–21346, 21406–21409, 21676–21681, 22538–22541, 22688, 22872, 23897–23928, 23949–23980, 24286–24309, 24874, 29044–29065, 29290, 29295, 31317, 31319, 38061–38075 | DATA-ONLY | S | C-XML |
| stone floor · 38076–38099, 38316–38327, 38462–38473, 38737–38748, 38895–38926, 38935–38979 | DATA-ONLY | S | C-XML |
| stone floor · 49535–49547, 49563–49594, 49822–49833 | DATA-ONLY | S | X-XML |
| stone flooring · 481 | DATA-ONLY | S | C-XML |
| stone gargoyle · 8571–8578 | DATA-ONLY | S | C-XML |
| stone hammer · 22320–22321 | DATA-ONLY | S | C-XML |
| stone kerb · 49549–49562 | DATA-ONLY | S | X-XML |
| stone ledge · 9427, 9516–9517 | DATA-ONLY | S | C-XML |
| stone lichen · 16412–16415 | DATA-ONLY | S | C-XML |
| stone of insight · 21383 | DATA-ONLY | S | C-XML |
| stone of wisdom · 4061 | DATA-ONLY | S | C-XML |
| stone path · 25245–25268 | DATA-ONLY | S | C-XML |
| stone pavement · 19861–19872, 19899–19917, 19932–19933, 19946–19969 | DATA-ONLY | S | C-XML |
| stone pebble floor · 19825–19860, 19873–19884 | DATA-ONLY | S | C-XML |
| stone pedestal · 8680, 9519–9523, 9532 | DATA-ONLY | S | C-XML |
| stone pile · 1822, 8503–8506, 31163 | DATA-ONLY | S | C-XML |
| stone pillar · 2152, 2263, 2289, 7708–7710, 8388, 11861–11869, 13122–13124, 13149–13154, 15611, 17189–17194, 25644–25647, 25650–25653 | DATA-ONLY | S | C-XML |
| stone pillars · 17183–17188 | DATA-ONLY | S | C-XML |
| stone railing · 2162–2169, 2201–2208, 8384–8387, 8471–8476, 8507 | DATA-ONLY | S | C-XML |
| stone roof · 49953–49967 | DATA-ONLY | S | X-XML |
| stone room divider · 53624 | DATA-ONLY | S | C-APP |
| stone rubbish · 3141–3144, 21443 | DATA-ONLY | S | C-XML |
| stone shelf · 7189, 7254–7255, 7259 | DATA-ONLY | S | C-XML |
| stone snake pagoda · 2093 | DATA-ONLY | S | C-XML |
| stone snake shrine · 21751 | DATA-ONLY | S | C-XML |
| stone snake wall · 2076, 2078, 2092 | DATA-ONLY | S | C-XML |
| stone spiked club · 22325, 22327 | DATA-ONLY | S | C-XML |
| stone stairs · 855–856, 1977–1978, 7888, 10206 | DATA-ONLY | S | C-XML |
| stone stairs · 53430–53431 | DATA-ONLY | S | X-XML |
| stone stings · 16411 | DATA-ONLY | S | C-XML |
| stone table · 7273–7276 | DATA-ONLY | S | C-XML |
| stone tablet · 19393 | DATA-ONLY | S | C-XML |
| stone tablet with ley lines · 27464 | DATA-ONLY | S | C-XML |
| stone throne · 7277–7280 | DATA-ONLY | S | C-XML |
| stone tile · 419–421, 429–431, 479, 12845, 22716–22719, 22793, 22892, 24904–24911, 26126–26128, 31299, 31313 | DATA-ONLY | S | C-XML |
| stone tile with a socket · 21437, 21440–21442 | DATA-ONLY | S | C-XML |
| stone wall · 373–384, 920–921, 1112–1122, 1294–1304, 1450–1464, 1466–1470, 1472–1480, 1487–1498, 1501–1511, 1543–1556, 1558–1560, 1562–1564, 1569–1572, 1622–1623, 5518–5519, 5638–5645, 5647, 5651–5653, 5684, 5686, 7102–7105, 7645–7660 | DATA-ONLY | S | C-XML |
| stone wall · 7661–7695, 8201–8216, 8219–8223, 8226–8227, 8231–8242, 8267–8272, 8372–8377, 8454–8470, 8489–8498, 8518, 9274–9275, 9277–9278, 9332–9344, 9369–9370, 9456–9460, 9518, 9893, 9895, 9897–9898, 9901–9910, 9913 | DATA-ONLY | S | C-XML |
| stone wall · 9914–9928, 10284–10285, 10744, 10746, 10770, 10846, 10984, 11006, 11009, 11049, 11067, 11859–11860, 11870–11882, 11893–11896, 11951–11958, 15914–15956, 16008–16049, 17096–17107 | DATA-ONLY | S | C-XML |
| stone wall · 17108, 17115–17140, 17195–17200, 17915–17916, 18011–18012, 18027–18028, 22252–22253, 22544–22564, 22627–22640, 22738, 25574–25576, 25580–25582, 25586–25589, 25625, 25627, 25629–25630, 25752–25754, 26949–27004 | DATA-ONLY | S | C-XML |
| stone wall · 27005–27061, 27096–27188 | DATA-ONLY | S | C-XML |
| stone wall · 27189–27231, 27233, 27236, 27239, 27242, 27245–27246, 27249–27250, 27255–27258, 27478, 27485–27487, 28425–28430, 28501–28507, 32199–32224, 32229–32262, 32419–32429 | DATA-ONLY | S | C-XML |
| stone wall · 49698–49725, 49743–49745, 50133, 50135–50137, 50305–50306 | DATA-ONLY | S | X-XML |
| stone wall niche · 49728–49729, 50323–50324 | DATA-ONLY | S | X-XML |
| stone wall window · 1465, 1471, 1481, 1486, 1499–1500, 1738–1739, 5255–5256, 5399–5400 | DATA-ONLY | S | C-XML |
| stone with a crude rune · 49410–49413 | DATA-ONLY | S | C-XML |
| stones · 1852, 1854–1855, 1857–1858, 7912–7915 | DATA-ONLY | S | C-XML |
| stony face · 39549, 39570 | DATA-ONLY | S | C-XML |
| stony floor · 6388, 7348 | DATA-ONLY | S | C-XML |
| stony pond · 5076–5079, 20316–20319 | DATA-ONLY | S | C-XML |
| stool · 11804–11807 | DATA-ONLY | S | C-XML |
| storage box · 9164 | DATA-ONLY | S | C-XML |
| storage chest · 9162 | DATA-ONLY | S | C-XML |
| strange amulet · 21379 | DATA-ONLY | S | C-XML |
| strange apparatus · 8852, 8970–8971, 8973–8976, 8978–8979 | DATA-ONLY | S | C-XML |
| strange bonepile · 12424 | DATA-ONLY | S | C-XML |
| strange carving · 596–599, 12451–12452, 12456–12457 | DATA-ONLY | S | C-XML |
| strange chalice · 23737 | DATA-ONLY | S | C-XML |
| strange foundation · 19405–19408, 19411 | DATA-ONLY | S | C-XML |
| strange funnel · 14227–14230, 14233–14236 | DATA-ONLY | S | C-XML |
| strange funnels · 14231–14232 | DATA-ONLY | S | C-XML |
| strange grave · 22162 | DATA-ONLY | S | C-XML |
| strange green powder · 12209 | DATA-ONLY | S | C-XML |
| strange growth · 23181–23183 | DATA-ONLY | S | C-XML |
| strange idol · 15894, 15897, 36877 | DATA-ONLY | S | C-XML |
| strange lamp · 13655–13658 | DATA-ONLY | S | C-XML |
| strange machine · 8981–8982, 8984–8985, 8987–8988, 8990–8991, 21743 | DATA-ONLY | S | C-XML |
| strange orange powder · 12211 | DATA-ONLY | S | C-XML |
| strange pedestal · 15898–15905 | DATA-ONLY | S | C-XML |
| strange ruined stairs · 20224–20225 | DATA-ONLY | S | C-XML |
| strange shrine · 19198–19199 | DATA-ONLY | S | C-XML |
| strange stairs · 20253–20256, 31907 | DATA-ONLY | S | C-XML |
| strange stalagmite · 12489–12490 | DATA-ONLY | S | C-XML |
| strange statue · 749, 7629, 19806–19807, 21791, 21797, 22161, 22163 | DATA-ONLY | S | C-XML |
| strange stone · 7493–7498 | DATA-ONLY | S | C-XML |
| strange stones · 20247–20249 | DATA-ONLY | S | C-XML |
| strange symbols · 16246, 17978–17980 | DATA-ONLY | S | C-XML |
| strange vein · 27289–27300 | DATA-ONLY | S | C-XML |
| strange violet powder · 12210 | DATA-ONLY | S | C-XML |
| strange vortex · 19801–19802, 19804 | DATA-ONLY | S | C-XML |
| strange wall · 19417–19429, 19445–19460, 19465–19470, 19494–19513, 20221–20223 | DATA-ONLY | S | C-XML |
| strange whirl · 8193 | DATA-ONLY | S | C-XML |
| strange window · 19412, 19461–19462 | DATA-ONLY | S | C-XML |
| strangely coloured glooth · 21152 | DATA-ONLY | S | C-XML |
| strangely glowing mark · 22076–22077 | DATA-ONLY | S | C-XML |
| strangely shaped block · 19390 | DATA-ONLY | S | C-XML |
| strangely shaped menhir · 19067 | DATA-ONLY | S | C-XML |
| straw · 5484–5494, 5554–5555 | DATA-ONLY | S | C-XML |
| street lamp · 2108–2109, 8659–8666, 8854–8855, 17409–17412, 20497–20500 | DATA-ONLY | S | C-XML |
| street sign · 2021–2022 | DATA-ONLY | S | C-XML |
| string of fairy lights · 37580–37582 | DATA-ONLY | S | C-XML |
| striped marquee · 5157–5204 | DATA-ONLY | S | C-XML |
| strong chain · 21259–21260, 21278–21286, 21288–21289 | DATA-ONLY | S | C-XML |
| strong water vortex · 14157 | DATA-ONLY | S | C-XML |
| strong wooden gable · 28274–28277 | DATA-ONLY | S | C-XML |
| strut · 6886–6888 | DATA-ONLY | S | C-XML |
| stuck arrow · 5779–5784 | DATA-ONLY | S | C-XML |
| stuck axe · 5789–5790 | DATA-ONLY | S | C-XML |
| stuffed bunny · 3242 | DATA-ONLY | S | C-XML |
| stuffed clomp · 25716 | DATA-ONLY | S | C-XML |
| stuffed cyclops · 25709 | DATA-ONLY | S | C-XML |
| stuffed guzzlemaw · 25711 | DATA-ONLY | S | C-XML |
| stuffed moohtant · 25724 | DATA-ONLY | S | C-XML |
| stuffed mummy · 25713 | DATA-ONLY | S | C-XML |
| stuffed ogre brute · 25706 | DATA-ONLY | S | C-XML |
| stuffed ogre savage · 25707 | DATA-ONLY | S | C-XML |
| stuffed ogre shaman · 25708 | DATA-ONLY | S | C-XML |
| stuffed rotworm · 25712 | DATA-ONLY | S | C-XML |
| stuffed skunk · 25725 | DATA-ONLY | S | C-XML |
| stunned bunny · 30302 | DATA-ONLY | S | C-XML |
| sturdy chest · 7757, 7892 | DATA-ONLY | S | C-XML |
| succulent · 30423 | DATA-ONLY | S | C-XML |
| sugar · 48201 | DATA-ONLY | S | C-APP |
| Sugatrap&#x27;s obsidian lance · 22713 | DATA-ONLY | S | C-XML |
| sulphur · 10592 | DATA-ONLY | S | C-XML |
| sulphur puddle · 10691–10710, 33317 | DATA-ONLY | S | C-XML |
| summer willow · 29332 | DATA-ONLY | S | C-XML |
| sun adorer cactus · 3647 | DATA-ONLY | S | C-XML |
| sun emblem · 9452–9455 | DATA-ONLY | S | C-XML |
| sun fruit bush · 29969–29970 | DATA-ONLY | S | C-XML |
| sun mosaic · 30669, 36549–36554, 36915–36917 | DATA-ONLY | S | C-XML |
| sun ornament · 30664–30667 | DATA-ONLY | S | C-XML |
| sundial · 2771, 7534, 8319–8322 | DATA-ONLY | S | C-XML |
| sunflower · 3667 | DATA-ONLY | S | C-XML |
| sunlight beech · 25399–25400 | DATA-ONLY | S | C-XML |
| surprise cube · 23488 | DATA-ONLY | S | C-XML |
| surprise nest · 14750 | DATA-ONLY | S | C-XML |
| suspicious cauldron · 8998 | DATA-ONLY | S | C-XML |
| suspicious signet ring · 349 | DATA-ONLY | S | C-XML |
| swamp · 4680–4744, 4874–4879, 6352, 8716, 16300–16310, 17601–17616, 17950 | DATA-ONLY | S | C-XML |
| swamp claw · 16385–16386 | DATA-ONLY | S | C-XML |
| swamp clay mountain · 16665–16678, 16793–16826, 16866, 16868, 16870–16871, 17280–17299 | DATA-ONLY | S | C-XML |
| swamp gnarl · 16379–16380 | DATA-ONLY | S | C-XML |
| swamp lichen · 16585–16586, 17814–17816 | DATA-ONLY | S | C-XML |
| swamp lilly · 3689 | DATA-ONLY | S | C-XML |
| swamp mud debris · 16404–16406 | DATA-ONLY | S | C-XML |
| swamp reed · 3688 | DATA-ONLY | S | C-XML |
| swamp tentacles · 9097 | DATA-ONLY | S | C-XML |
| swan · 25445 | DATA-ONLY | S | C-XML |
| swan feathers · 25736 | DATA-ONLY | S | C-XML |
| sweet present · 48578 | DATA-ONLY | S | C-APP |
| swich · 10185 | DATA-ONLY | S | C-XML |
| switch · 20691–20696, 21052, 21059 | DATA-ONLY | S | C-XML |
| sword · 5856–5857 | DATA-ONLY | S | C-XML |
| sycamore · 3615 | DATA-ONLY | S | C-XML |
| symbol of Air · 24207–24208 | DATA-ONLY | S | C-XML |
| symbol of Bastesh · 24219–24220 | DATA-ONLY | S | C-XML |
| symbol of Crunor · 24215–24216 | DATA-ONLY | S | C-XML |
| symbol of Fafnar · 24209–24210 | DATA-ONLY | S | C-XML |
| symbol of Fardos · 24193–24194 | DATA-ONLY | S | C-XML |
| symbol of Fire · 24205–24206 | DATA-ONLY | S | C-XML |
| symbol of Nornur · 24217–24218 | DATA-ONLY | S | C-XML |
| symbol of Sula · 24203–24204 | DATA-ONLY | S | C-XML |
| symbol of sun and sea · 31431 | DATA-ONLY | S | C-XML |
| symbol of Suon · 24211–24212 | DATA-ONLY | S | C-XML |
| symbol of Suon and Fafnar · 24213–24214 | DATA-ONLY | S | C-XML |
| symbol of Tibia · 24201–24202 | DATA-ONLY | S | C-XML |
| symbol of Toth · 24223–24224 | DATA-ONLY | S | C-XML |
| symbol of Urgith · 24221–24222 | DATA-ONLY | S | C-XML |
| table · 2322–2337, 2339–2341, 11056, 13874–13894 | DATA-ONLY | S | C-XML |
| taboret · 11808 | DATA-ONLY | S | C-XML |
| tactical map · 10184 | DATA-ONLY | S | C-XML |
| tail of Abyssador · 16229 | DATA-ONLY | S | C-XML |
| tainted hand plant · 9957–9958 | DATA-ONLY | S | C-XML |
| tainted heart · 43854 | DATA-ONLY | S | X-XML |
| tainted pland · 9871 | DATA-ONLY | S | C-XML |
| tainted plant · 9876–9885, 9887–9888 | DATA-ONLY | S | C-XML |
| tainted soil · 10495–10506 | DATA-ONLY | S | C-XML |
| taiyaki · 48115 | DATA-ONLY | S | C-APP |
| tall dark cypress · 19676–19677 | DATA-ONLY | S | C-XML |
| tall dusky cypress · 19692, 19716, 20101, 20117 | DATA-ONLY | S | C-XML |
| tall gloomy cypres · 20116 | DATA-ONLY | S | C-XML |
| tall gloomy cypress · 19739, 19741, 20102 | DATA-ONLY | S | C-XML |
| tangerine tail · 10861 | DATA-ONLY | S | C-XML |
| tanned brown bear fur · 2738–2741 | DATA-ONLY | S | C-XML |
| tanned rhino hide · 22302–22303, 22306–22307 | DATA-ONLY | S | C-XML |
| tanned tiger fur · 2767–2768 | DATA-ONLY | S | C-XML |
| tanning rack · 22300–22301, 22304–22305 | DATA-ONLY | S | C-XML |
| tap · 20746 | DATA-ONLY | S | C-XML |
| tapestry · 2599–2600, 8508–8517, 8533–8543, 10961–10964, 11263–11264, 31243–31254 | DATA-ONLY | S | C-XML |
| tapestry of honour · 14675–14680, 25205–25209, 37534–37535, 37537–37538, 37546 | DATA-ONLY | S | C-XML |
| tar · 837–840, 27866 | DATA-ONLY | S | C-XML |
| tar sacrificial · 25738–25739 | DATA-ONLY | S | C-XML |
| target board · 5777–5778 | DATA-ONLY | S | C-XML |
| target dummy · 15710 | DATA-ONLY | S | C-XML |
| tattered curtain · 11815–11818 | DATA-ONLY | S | C-XML |
| tattered piece of paper · 48278 | DATA-ONLY | S | C-APP |
| tatty robe · 54355 | DATA-ONLY | S | X-XML |
| teal 25 years balloon · 37349 | DATA-ONLY | S | C-XML |
| teal balloon · 37219 | DATA-ONLY | S | C-XML |
| teal leaves · 18560–18577 | DATA-ONLY | S | C-XML |
| Tearesa · 30363 | DATA-ONLY | S | C-XML |
| Tefrit&#x27;s list · 31716 | DATA-ONLY | S | C-XML |
| teleport · 27589–27590 | DATA-ONLY | S | C-XML |
| telescope · 4051, 9628–9629 | DATA-ONLY | S | C-XML |
| temple teleport scroll · 25718 | DATA-ONLY | S | C-XML |
| ten cans · 24476 | DATA-ONLY | S | C-XML |
| tendril wall · 6237–6247 | DATA-ONLY | S | C-XML |
| tendrils · 6267–6269 | DATA-ONLY | S | C-XML |
| tent · 253–265, 22458–22493 | DATA-ONLY | S | C-XML |
| tentugly · 39003 | DATA-ONLY | S | C-XML |
| terracotta · 17544–17559 | DATA-ONLY | S | C-XML |
| terrastorm arrow · 53170 | DATA-ONLY | S | X-XML |
| tessellated floor · 28318–28337 | DATA-ONLY | S | C-XML |
| tessellated wall · 28338–28355 | DATA-ONLY | S | C-XML |
| test proficiency catalyst · 52864 | DATA-ONLY | S | X-XML |
| test voodoo doll · 22863 | DATA-ONLY | S | C-XML |
| test voodoo skull · 44044 | DATA-ONLY | S | C-APP |
| test wand of voodoo · 25795 | DATA-ONLY | S | C-XML |
| test weapon for knights  · 28464 | DATA-ONLY | S | C-XML |
| test-tube holder · 869 | DATA-ONLY | S | C-XML |
| thawing ice pick · 19249 | DATA-ONLY | S | C-XML |
| the alchemists&#x27; formulas · 8818 | DATA-ONLY | S | C-XML |
| the anuma · 31708 | DATA-ONLY | S | C-XML |
| the ashes of a device · 21212 | DATA-ONLY | S | C-XML |
| the beard of the Colossus · 12004–12006 | DATA-ONLY | S | C-XML |
| the black king · 3546 | DATA-ONLY | S | C-XML |
| the black queen · 3545 | DATA-ONLY | S | C-XML |
| the crossbow of Swordfish · 22711 | DATA-ONLY | S | C-XML |
| the dark esoterica · 31711 | DATA-ONLY | S | C-XML |
| the dragon spirit · 44055–44058, 51319 | DATA-ONLY | S | C-APP |
| the dust of Boreth · 8717 | DATA-ONLY | S | C-XML |
| the dust of Lersatio · 8718 | DATA-ONLY | S | C-XML |
| the dust of Marziel · 8719 | DATA-ONLY | S | C-XML |
| the dwarven emperor&#x27;s beard · 113 | DATA-ONLY | S | C-XML |
| the epic wisdom · 12809–12810 | DATA-ONLY | S | C-XML |
| the Eye of Suon · 36708 | DATA-ONLY | S | C-XML |
| the face of the Colossus · 12001–12003 | DATA-ONLY | S | C-XML |
| the fist of the Colossus · 12008, 12011–12013 | DATA-ONLY | S | C-XML |
| the gods&#x27; twilight doll · 39759, 39761 | DATA-ONLY | S | C-XML |
| the head of a jester doll · 8779 | DATA-ONLY | S | C-XML |
| the horn of sundering · 3252 | DATA-ONLY | S | C-XML |
| the key Intihuatac · 40523 | DATA-ONLY | S | C-APP |
| the kilmar tablets · 31709 | DATA-ONLY | S | C-XML |
| the Lion&#x27;s Heart · 21439 | DATA-ONLY | S | C-XML |
| the lower left part of a map · 9184 | DATA-ONLY | S | C-XML |
| the lower right part of a map · 9183 | DATA-ONLY | S | C-XML |
| the Mexcalibur · 8152 | DATA-ONLY | S | C-XML |
| the missing piece of the cube · 31632 | DATA-ONLY | S | C-XML |
| the Mitmah east key · 44673 | DATA-ONLY | S | C-APP |
| the Mitmah north key · 44672 | DATA-ONLY | S | C-APP |
| the Mitmah south key · 44674 | DATA-ONLY | S | C-APP |
| the Mitmah west key · 44675 | DATA-ONLY | S | C-APP |
| the Regalia of Suon · 31576 | DATA-ONLY | S | C-XML |
| the sacred writings of Getema · 51441 | DATA-ONLY | S | C-APP |
| the Spatial Warp Almanac · 28865 | DATA-ONLY | S | C-XML |
| the supreme cube · 31633 | DATA-ONLY | S | C-XML |
| the tail of the Keeper · 11367 | DATA-ONLY | S | C-XML |
| the Tale of Joran and Yvette - Part I · 51702 | DATA-ONLY | S | X-XML |
| the Tale of Joran and Yvette - Part II · 51703 | DATA-ONLY | S | X-XML |
| the Tale of Joran and Yvette - Part III · 51704 | DATA-ONLY | S | X-XML |
| the thumb of the Colossus · 12009–12010 | DATA-ONLY | S | C-XML |
| the toes of the Colossus · 12015–12016, 12018–12019 | DATA-ONLY | S | C-XML |
| the top left part of a map · 9182 | DATA-ONLY | S | C-XML |
| the top right part of a map · 9181 | DATA-ONLY | S | C-XML |
| the torso of a jester doll · 8780 | DATA-ONLY | S | C-XML |
| the white king · 3540 | DATA-ONLY | S | C-XML |
| the white queen · 3539 | DATA-ONLY | S | C-XML |
| the writings of Iniv IV · 31567 | DATA-ONLY | S | C-XML |
| thick ruined foundation · 19439–19444, 19592–19603 | DATA-ONLY | S | C-XML |
| thorn bush · 3703–3722 | DATA-ONLY | S | C-XML |
| thornpeak grass · 9817 | DATA-ONLY | S | C-XML |
| thread of screw · 5027, 5031–5032 | DATA-ONLY | S | C-XML |
| thread tree · 3743, 6094 | DATA-ONLY | S | C-XML |
| three cans · 24483 | DATA-ONLY | S | C-XML |
| throatslitter · 9959 | DATA-ONLY | S | C-XML |
| throne · 2354–2357, 2362–2365, 10033–10034, 11200–11201 | DATA-ONLY | S | C-XML |
| throne of scarlett etzel · 31478–31481 | DATA-ONLY | S | C-XML |
| thundergiant figurine · 51753 | DATA-ONLY | S | C-APP |
| thunderstorm arrow · 53172 | DATA-ONLY | S | X-XML |
| Tibia Coin · 37317 | DATA-ONLY | S | C-XML |
| Tibia Coins · 22118 | DATA-ONLY | S | C-XML |
| Tibiacity encyclopedia · 8149 | DATA-ONLY | S | C-XML |
| Tibianus balloon · 37229 | DATA-ONLY | S | C-XML |
| Tibiapedia · 34264, 34266 | DATA-ONLY | S | C-XML |
| Tibiapedia · 53637 | DATA-ONLY | S | C-APP |
| Tibiora&#x27;s box · 3997 | DATA-ONLY | S | C-XML |
| tic-tac-toe board · 1261–1269 | DATA-ONLY | S | C-XML |
| tic-tac-toe token · 3547–3548, 6556–6557, 32115–32122 | DATA-ONLY | S | C-XML |
| tide marker · 53782 | DATA-ONLY | S | X-XML |
| tiger fur · 2769–2770 | DATA-ONLY | S | C-XML |
| tiled floor · 417, 423, 7358, 7760, 31318, 31320 | DATA-ONLY | S | C-XML |
| tiled roof · 1157–1176 | DATA-ONLY | S | C-XML |
| timber · 11209 | DATA-ONLY | S | C-XML |
| timber archway · 11330, 11332 | DATA-ONLY | S | C-XML |
| timber chair · 11800–11803 | DATA-ONLY | S | C-XML |
| timber floor · 11731–11739, 11752–11767, 16203 | DATA-ONLY | S | C-XML |
| timber table · 11797–11799, 12020–12022, 28898–28903 | DATA-ONLY | S | C-XML |
| timber wall · 4140, 4144, 10588–10591, 11014–11015, 11335, 11346, 11363, 11704, 11706, 11710 | DATA-ONLY | S | C-XML |
| timbers · 11068, 11157, 11768–11769 | DATA-ONLY | S | C-XML |
| Time Distort Almanac · 31908 | DATA-ONLY | S | C-XML |
| time machine · 25091–25100 | DATA-ONLY | S | C-XML |
| time-particle extractor · 37332 | DATA-ONLY | S | C-XML |
| tiny bat coffin · 51471 | DATA-ONLY | S | X-XML |
| tiny healing rune · 17511 | DATA-ONLY | S | C-XML |
| tiny rock needles · 19782–19783 | DATA-ONLY | S | C-XML |
| tiny sight of surrender · 51774–51776 | DATA-ONLY | S | C-APP |
| tiny vortex · 19805 | DATA-ONLY | S | C-XML |
| titanic mushroom · 15535–15583 | DATA-ONLY | S | C-XML |
| titanium token · 22724 | DATA-ONLY | S | C-XML |
| titans orchid · 3880–3883 | DATA-ONLY | S | C-XML |
| toad pedestal · 12713–12716 | DATA-ONLY | S | C-XML |
| toad stool · 15151–15154 | DATA-ONLY | S | C-XML |
| tomato · 31992 | DATA-ONLY | S | C-XML |
| tomb bed · 45334–45344 | DATA-ONLY | S | C-APP |
| tomb wall · 11898–11920, 12156–12157, 12190–12193, 12195–12197, 12199, 19144 | DATA-ONLY | S | C-XML |
| tool for analyzing fluids · 25305 | DATA-ONLY | S | C-XML |
| tool parts · 7852–7853 | DATA-ONLY | S | C-XML |
| toolbox · 7994–7995, 9165 | DATA-ONLY | S | C-XML |
| toothbrush · 48423 | DATA-ONLY | S | C-APP |
| torch · 2922, 2924, 11039–11042, 11048, 11050, 11054–11055, 11058–11061 | DATA-ONLY | S | C-XML |
| torch · 54609 | DATA-ONLY | S | X-XML |
| torch bearer · 2928, 2930, 2940, 2942, 19080 | DATA-ONLY | S | C-XML |
| torn book · 3121, 8275, 28483 | DATA-ONLY | S | C-XML |
| torn incantation fragment · 19146 | DATA-ONLY | S | C-XML |
| torn piece of cloth · 21867 | DATA-ONLY | S | C-XML |
| torn piece of paper · 644 | DATA-ONLY | S | C-XML |
| torn teddy · 12617 | DATA-ONLY | S | C-XML |
| torso of Abyssador · 16230 | DATA-ONLY | S | C-XML |
| torso of Deathstrike · 16234 | DATA-ONLY | S | C-XML |
| torso of Gnomevil · 16238 | DATA-ONLY | S | C-XML |
| tortoise&#x27;s nest · 5677 | DATA-ONLY | S | C-XML |
| totem pole · 2301 | DATA-ONLY | S | C-XML |
| towel · 20889 | DATA-ONLY | S | C-XML |
| tower fern · 3745 | DATA-ONLY | S | C-XML |
| toxic trap · 23367 | DATA-ONLY | S | C-XML |
| toy ball · 43901 | DATA-ONLY | S | C-XML |
| traces of an ancient dream · 20051, 20128 | DATA-ONLY | S | C-XML |
| traditional gamsbart hat · 32100 | DATA-ONLY | S | C-XML |
| traditional leather shoes · 32098 | DATA-ONLY | S | C-XML |
| traditional neckerchief · 32101 | DATA-ONLY | S | C-XML |
| traditional shirt · 32099 | DATA-ONLY | S | C-XML |
| traditional stein · 32102 | DATA-ONLY | S | C-XML |
| training axe · 28541 | DATA-ONLY | S | C-XML |
| training bow · 28543 | DATA-ONLY | S | C-XML |
| training club · 28542 | DATA-ONLY | S | C-XML |
| training dummy · 5787–5788 | DATA-ONLY | S | C-XML |
| training log · 50140–50142 | DATA-ONLY | S | X-XML |
| training rod · 28544 | DATA-ONLY | S | C-XML |
| training shield · 44064 | DATA-ONLY | S | C-XML |
| training sword · 28540 | DATA-ONLY | S | C-XML |
| training wand · 28545 | DATA-ONLY | S | C-XML |
| training wraps · 50292 | DATA-ONLY | S | C-XML |
| transcendence potion · 51302 | DATA-ONLY | S | C-XML |
| transcendent box · 51303 | DATA-ONLY | S | C-XML |
| transcendent trousers · 51306 | DATA-ONLY | S | C-XML |
| trap · 3482, 31924, 31927 | DATA-ONLY | S | C-XML |
| trapdoor · 369–370, 411–412, 432, 434, 476, 484, 1156, 5544, 5691, 5763, 6172–6173, 7053, 7767–7768, 31168, 32020, 34166, 34255, 50069–50072, 50082–50085 | DATA-ONLY | S | C-XML |
| trapped water · 38736, 39121–39122, 39266–39269, 39271 | DATA-ONLY | S | C-XML |
| trashed draken boots · 11690 | DATA-ONLY | S | C-XML |
| treasure chest · 4073, 4077, 5674–5675, 14243–14245, 16182–16184, 24863–24864, 32601 | DATA-ONLY | S | C-XML |
| treasure map · 5706, 6118 | DATA-ONLY | S | C-XML |
| tree · 6179–6180, 7964–7990, 8158–8173, 8838–8843, 9587, 9812, 29968 | DATA-ONLY | S | C-XML |
| tree archway · 6174–6175, 6231–6232, 6274 | DATA-ONLY | S | C-XML |
| tree branch · 18486–18510, 18815–18816, 18818 | DATA-ONLY | S | C-XML |
| tree container · 25762 | DATA-ONLY | S | C-XML |
| tree coral · 13674, 39559 | DATA-ONLY | S | C-XML |
| tree hole · 6177–6178 | DATA-ONLY | S | C-XML |
| tree stump · 7957–7958, 7960, 25362–25367 | DATA-ONLY | S | C-XML |
| tree wall · 6132–6158 | DATA-ONLY | S | C-XML |
| tree with blue leaves · 25307–25310 | DATA-ONLY | S | C-XML |
| triangle candleholder · 50316–50317 | DATA-ONLY | S | X-XML |
| trimmed tree · 24021–24026 | DATA-ONLY | S | C-XML |
| troll mushroom · 12652 | DATA-ONLY | S | C-XML |
| trollhair plants · 9824–9826 | DATA-ONLY | S | C-XML |
| trophy of a strange being · 8591–8592 | DATA-ONLY | S | C-XML |
| trophy of a strange fish · 8589–8590 | DATA-ONLY | S | C-XML |
| trophy of Feroxa · 22099–22100 | DATA-ONLY | S | C-XML |
| trophy of Jaul · 14006–14007, 14224 | DATA-ONLY | S | C-XML |
| trophy of Obujos · 14002–14003, 14222 | DATA-ONLY | S | C-XML |
| trophy of Tanjis · 14004–14005, 14223 | DATA-ONLY | S | C-XML |
| trough for mortar · 20216 | DATA-ONLY | S | C-XML |
| true heart of the sea · 14241–14242 | DATA-ONLY | S | C-XML |
| trunk · 12642–12643 | DATA-ONLY | S | C-XML |
| trunk chair kit · 2809 | DATA-ONLY | S | C-XML |
| trunk table kit · 2810 | DATA-ONLY | S | C-XML |
| tube · 20670–20677, 20679–20688, 20690 | DATA-ONLY | S | C-XML |
| tuft palm · 22295–22296 | DATA-ONLY | S | C-XML |
| tulip · 3668 | DATA-ONLY | S | C-XML |
| tunic · 8047 | DATA-ONLY | S | C-XML |
| tunnel entrance · 7550–7555 | DATA-ONLY | S | C-XML |
| turquoise fireworks rocket · 30257 | DATA-ONLY | S | C-XML |
| turtle · 5755–5761 | DATA-ONLY | S | C-XML |
| turtle shell · 39246–39265 | DATA-ONLY | S | C-XML |
| turtle sprouter · 3876 | DATA-ONLY | S | C-XML |
| tusks · 6889–6890 | DATA-ONLY | S | C-XML |
| twig · 18511–18514 | DATA-ONLY | S | C-XML |
| twigs · 38017–38022 | DATA-ONLY | S | C-XML |
| twilight candles · 25382 | DATA-ONLY | S | C-XML |
| twines · 6219–6224 | DATA-ONLY | S | C-XML |
| twisted column · 28008 | DATA-ONLY | S | C-XML |
| twisted roots · 18558–18559 | DATA-ONLY | S | C-XML |
| twisted tome column · 28011–28012 | DATA-ONLY | S | C-XML |
| two cans · 24484 | DATA-ONLY | S | C-XML |
| umbral master bow TEST · 28478 | DATA-ONLY | S | C-XML |
| uncharged soul plate · 53823–53831 | DATA-ONLY | S | X-XML |
| undead rubber duck · 53180 | DATA-ONLY | S | G-APP |
| underwater volcano · 39561–39562 | DATA-ONLY | S | C-XML |
| unfinished golem · 9256 | DATA-ONLY | S | C-XML |
| unicorn weisswurst · 32073 | DATA-ONLY | S | C-XML |
| unknow · 32417, 32568–32571, 32577, 32590, 32638–32639, 32694–32696 | DATA-ONLY | S | C-XML |
| unknow item · 32176, 32263–32268, 32604–32606, 32614–32615 | DATA-ONLY | S | C-XML |
| unknowm item · 20265, 31198–31202 | DATA-ONLY | S | C-XML |
| unknown · 13368–13375, 31127, 31448, 31929, 31957–31959, 32039–32042, 32046–32063, 32078–32087, 32411, 32712–32723, 32767, 32794 | DATA-ONLY | S | C-XML |
| unknown corpse · 20351–20353, 26075, 27582 | DATA-ONLY | S | C-XML |
| unknown corpse (skeleton) · 26124, 27490 | DATA-ONLY | S | C-XML |
| unknown ground · 31501 | DATA-ONLY | S | C-XML |
| unknown hole · 12236 | DATA-ONLY | S | C-XML |
| unknown item · 4037, 9620–9623, 9669–9670, 9695, 10797, 10805–10816, 11098–11099, 11124–11135, 11256, 11279–11310, 11338, 11340, 11345, 11348, 11366, 11380–11393, 11405–11425, 11432–11439, 11591–11602, 11837–11841, 12078, 12129–12134, 12142, 12158–12166 | DATA-ONLY | S | C-XML |
| unknown item · 12167–12170, 12259, 12261, 12303, 12573, 12739, 12815–12816, 12818, 13398–13399, 13494–13498, 13700–13711, 13895–13896, 13936, 14050, 14072–14073, 14136–14140, 14177–14218, 14239, 15675–15678, 16250, 17272–17279, 17310–17314, 17345, 17836–17845, 17897–17898, 17968, 17983–17984, 18021–18022, 19824, 20026–20027, 20092–20093, 20164, 20175, 20177–20178, 20789–20790, 21090, 21300, 21324–21327, 21410, 21960–21961, 22496–22497, 22677, 23114, 23119, 23124, 23129, 23134, 23139 | DATA-ONLY | S | C-XML |
| unknown item · 23376–23387, 24234–24235, 24250–24255, 24357–24358, 24486–24488, 24497, 24879–24886, 24913–24923, 25135–25138, 25141, 25200, 25685, 25690, 25726, 25749, 26140–26142, 26182–26185, 27271–27272, 27306, 27479–27484, 27512–27513, 27527–27529, 27652, 27659–27660, 27701, 27850–27865, 27894–27895, 27945–27947, 27952–27985, 28018–28032 | DATA-ONLY | S | C-XML |
| unknown item · 28033–28136, 28185–28186, 28211–28214, 28508–28514, 28521–28523, 28573–28574, 28657, 28833–28834, 28854, 28907, 28952, 28964–28976, 28988–28996 | DATA-ONLY | S | C-XML |
| unknown item · 28997–28999, 29250, 29296–29297, 29303, 29323–29326, 29328–29331, 29951–29959, 30001, 30018, 30086, 30104, 30286–30293, 30309–30312, 30338, 30614–30615, 30972, 30983–30988, 31081–31099, 31118, 31170, 31240–31242, 31377–31378, 31444, 31484, 31490, 31584–31586, 31600–31607, 31673, 31712–31713, 31721–31722, 31732–31734, 31736, 31905–31906, 31909–31910 | DATA-ONLY | S | C-XML |
| unknown item (animation) · 28202–28204 | DATA-ONLY | S | C-XML |
| unknown item (animation?) · 23575–23576 | DATA-ONLY | S | C-XML |
| unknown item (fire) · 28217–28219 | DATA-ONLY | S | C-XML |
| unknown item (floor) · 25511–25524 | DATA-ONLY | S | C-XML |
| unknown item (statue) · 28183, 28201 | DATA-ONLY | S | C-XML |
| unknown item (tile) · 25090 | DATA-ONLY | S | C-XML |
| unknown item (tree) · 24040, 24043–24051 | DATA-ONLY | S | C-XML |
| unknown object · 28462 | DATA-ONLY | S | C-XML |
| unknown teleport · 24932 | DATA-ONLY | S | C-XML |
| unknown tile · 20324, 25761 | DATA-ONLY | S | C-XML |
| unknown wall · 23739, 28469 | DATA-ONLY | S | C-XML |
| unlit campfire · 2001 | DATA-ONLY | S | C-XML |
| unstable ring of ending · 20209 | DATA-ONLY | S | C-XML |
| untended trimmed tree · 24027–24036 | DATA-ONLY | S | C-XML |
| ununsed simple arrow · 21428 | DATA-ONLY | S | C-XML |
| used candelabrum · 2913 | DATA-ONLY | S | C-XML |
| used globe kit · 23457 | DATA-ONLY | S | C-XML |
| used lamp · 2916 | DATA-ONLY | S | C-XML |
| used red chair kit · 23456 | DATA-ONLY | S | C-XML |
| used rocking horse kit · 23459 | DATA-ONLY | S | C-XML |
| used telescope kit · 23458 | DATA-ONLY | S | C-XML |
| useless piece of shield · 26947 | DATA-ONLY | S | C-XML |
| valve · 20787–20788, 21044–21045, 21148, 21151 | DATA-ONLY | S | C-XML |
| vampire lord · 8326 | DATA-ONLY | S | C-XML |
| vampire lord statue · 8325 | DATA-ONLY | S | C-XML |
| veined rock · 30428–30433, 30444–30445 | DATA-ONLY | S | C-XML |
| veined stone · 30434–30443, 30446–30447 | DATA-ONLY | S | C-XML |
| veldt flowers · 30426, 31325 | DATA-ONLY | S | C-XML |
| velvet petal · 3895–3898 | DATA-ONLY | S | C-XML |
| velvet tapestry · 8921–8922 | DATA-ONLY | S | C-XML |
| venorean bench · 17368–17371 | DATA-ONLY | S | C-XML |
| venorean chair · 17359–17362 | DATA-ONLY | S | C-XML |
| venorean mini statue · 17300–17309 | DATA-ONLY | S | C-XML |
| venorean stool · 17363–17366 | DATA-ONLY | S | C-XML |
| ventilation grille · 4971, 5764, 34259 | DATA-ONLY | S | C-XML |
| verocious bat · 12246 | DATA-ONLY | S | C-XML |
| very noble-looking watch · 6092 | DATA-ONLY | S | C-XML |
| vial of cactus milk · 31335 | DATA-ONLY | S | C-XML |
| vial of coloured glooth · 21188 | DATA-ONLY | S | C-XML |
| vial of distilled water · 21838 | DATA-ONLY | S | C-XML |
| vial of elemental water · 9149 | DATA-ONLY | S | C-XML |
| vial of mushroom distillate · 21769 | DATA-ONLY | S | C-XML |
| vial of potent holy water · 31612 | DATA-ONLY | S | C-XML |
| vial of vampiric blood · 51033 | DATA-ONLY | S | C-APP |
| vine · 43374 | DATA-ONLY | S | C-XML |
| vines · 3938–3943, 7890 | DATA-ONLY | S | C-XML |
| violet lever · 21128 | DATA-ONLY | S | C-XML |
| violet tulip · 36812 | DATA-ONLY | S | C-XML |
| viscous dirt · 23184–23186 | DATA-ONLY | S | C-XML |
| void · 100, 7747 | DATA-ONLY | S | C-XML |
| volcano barbecue · 38826 | DATA-ONLY | S | C-XML |
| voodoo doll · 9177–9179 | DATA-ONLY | S | C-XML |
| voodoo doll · 51224–51227 | DATA-ONLY | S | C-APP |
| voodoo lily · 22648 | DATA-ONLY | S | C-XML |
| vortex · 22761, 22894, 23469–23471, 23482–23484, 23574, 28672–28673, 31492–31493, 32414–32416, 32611–32612 | DATA-ONLY | S | C-XML |
| vortex of elemental water · 9158 | DATA-ONLY | S | C-XML |
| vortex of nature · 30223 | DATA-ONLY | S | C-XML |
| voting results · 21331–21332 | DATA-ONLY | S | C-XML |
| vulture · 45356–45358 | DATA-ONLY | S | C-APP |
| wagon · 7900–7901, 7903–7904, 7953–7956, 10050–10053 | DATA-ONLY | S | C-XML |
| wall · 20392–20406, 20423–20424, 20476–20477, 20570–20572, 20574–20577, 20579, 20583–20595, 20622–20623, 20629–20634, 20747–20749, 20935–20936, 22164–22165, 23817–23852, 28467, 29975–29978, 30736–30744, 30748–30753, 30778–30804, 30977–30982, 30992–30997 | DATA-ONLY | S | C-XML |
| wall · 30998–31037, 31341–31348, 33097–33116, 33154–33168, 33183–33197, 33212–33226, 33241–33249, 33284–33295, 33578–33586, 33590–33596 | DATA-ONLY | S | C-XML |
| wall · 33597–33607, 33611–33622, 33646–33651, 33788–33789, 35077–35094, 35096–35103, 36415–36429, 36435–36439, 36441–36442, 36451–36464, 36467–36477, 36555–36558 | DATA-ONLY | S | C-XML |
| wall chains · 5482–5483 | DATA-ONLY | S | C-XML |
| wall fountain · 1399–1402, 1439–1440 | DATA-ONLY | S | C-XML |
| wall lamp · 8856–8857, 8924–8931, 10054–10057, 11252–11255, 28220–28221, 28892–28893, 30960, 31157 | DATA-ONLY | S | C-XML |
| wall mirror · 8667, 8689, 8721–8722, 8740–8741, 8753–8754, 11250, 28906 | DATA-ONLY | S | C-XML |
| wall torch · 11235–11236, 11244–11245 | DATA-ONLY | S | C-XML |
| wall window · 33265–33266 | DATA-ONLY | S | C-XML |
| wand of carving · 23335–23338, 23656–23658 | DATA-ONLY | S | C-XML |
| wand of destruction TEST · 28479 | DATA-ONLY | S | C-XML |
| wand of mayhem · 23231, 23241, 23251, 23261, 23662–23664 | DATA-ONLY | S | C-XML |
| wand of remedy · 23295–23298, 23638–23639, 23641 | DATA-ONLY | S | C-XML |
| wanted note · 14154–14155 | DATA-ONLY | S | C-XML |
| war backpack · 53634 | DATA-ONLY | S | C-APP |
| ward stone · 29334–29337 | DATA-ONLY | S | C-XML |
| wardrobe · 2427–2428, 17355–17356 | DATA-ONLY | S | C-XML |
| warm blood · 18593–18602 | DATA-ONLY | S | C-XML |
| warm bonfire · 30250–30251 | DATA-ONLY | S | C-XML |
| warning sign · 12782–12783 | DATA-ONLY | S | C-XML |
| warrior rubber duck · 53183 | DATA-ONLY | S | G-APP |
| wasted time · 24963 | DATA-ONLY | S | C-XML |
| wasteland · 19558–19589, 19608–19627 | DATA-ONLY | S | C-XML |
| watchdog statue · 2033 | DATA-ONLY | S | C-XML |
| watchguard · 11311–11315, 11318 | DATA-ONLY | S | C-XML |
| water · 622, 8670–8671, 8684, 10113–10125, 38145–38156, 38355–38364, 38431–38434, 38475–38476, 38478 | DATA-ONLY | S | C-XML |
| water basin · 1926–1929 | DATA-ONLY | S | C-XML |
| water cask · 137 | DATA-ONLY | S | C-XML |
| water distilling machine · 21834–21835 | DATA-ONLY | S | C-XML |
| water lily · 3669–3672 | DATA-ONLY | S | C-XML |
| water pipe · 2974 | DATA-ONLY | S | C-XML |
| water pump · 12666–12668 | DATA-ONLY | S | C-XML |
| water trapdoor · 50121 | DATA-ONLY | S | C-XML |
| water trickle · 5659–5664, 38927–38932 | DATA-ONLY | S | C-XML |
| water vortex · 7804, 21500, 21739–21740, 22106, 22747, 38054, 39725 | DATA-ONLY | S | C-XML |
| water wheel · 5423–5424, 39542 | DATA-ONLY | S | C-XML |
| water-filled stump · 25410 | DATA-ONLY | S | C-XML |
| waterball · 619, 893 | DATA-ONLY | S | C-XML |
| waterfall · 1716–1721, 25510 | DATA-ONLY | S | C-XML |
| watering can · 650 | DATA-ONLY | S | C-XML |
| waterway · 24132–24137, 24144–24149, 24162, 24315–24316 | DATA-ONLY | S | C-XML |
| waterway cataract · 24236–24243 | DATA-ONLY | S | C-XML |
| wave mosaic · 30668 | DATA-ONLY | S | C-XML |
| weapon matrix crystal · 8828 | DATA-ONLY | S | C-XML |
| weapon rack · 5852–5853 | DATA-ONLY | S | C-XML |
| weapon&#x27;s rack · 11088–11089, 11093–11094 | DATA-ONLY | S | C-XML |
| weaving loom · 21823–21824 | DATA-ONLY | S | C-XML |
| weaving loom winch · 21821–21822 | DATA-ONLY | S | C-XML |
| weeping stone · 25236–25237 | DATA-ONLY | S | C-XML |
| weird machine · 8993–8994 | DATA-ONLY | S | C-XML |
| well · 11083–11084 | DATA-ONLY | S | C-XML |
| well with a lion-like face · 21394 | DATA-ONLY | S | C-XML |
| werebadger trophy · 22093–22094 | DATA-ONLY | S | C-XML |
| werebear trophy · 22097–22098 | DATA-ONLY | S | C-XML |
| wereboar trophy · 22095–22096 | DATA-ONLY | S | C-XML |
| werefox trophy · 27704–27705 | DATA-ONLY | S | C-XML |
| werewolf painting · 44028–44029 | DATA-ONLY | S | C-APP |
| wet boards · 40581 | DATA-ONLY | S | C-APP |
| wet temple floor · 13430–13438, 13441–13456 | DATA-ONLY | S | C-XML |
| wet timber · 17876–17878 | DATA-ONLY | S | C-XML |
| wet timbers · 17874–17875, 17879–17880 | DATA-ONLY | S | C-XML |
| wheel · 1941–1942, 7775–7776 | DATA-ONLY | S | C-XML |
| wheel oil · 31264 | DATA-ONLY | S | C-XML |
| Whinona · 12575, 12579 | DATA-ONLY | S | C-XML |
| whirl pool · 12135 | DATA-ONLY | S | C-XML |
| whispering willow · 16377–16378 | DATA-ONLY | S | C-XML |
| white bishop · 3538 | DATA-ONLY | S | C-XML |
| white castle · 3536 | DATA-ONLY | S | C-XML |
| white coral · 13675 | DATA-ONLY | S | C-XML |
| white crystals · 25356–25359 | DATA-ONLY | S | C-XML |
| white dress · 3569 | DATA-ONLY | S | C-XML |
| white fireworks · 37266–37267 | DATA-ONLY | S | C-XML |
| white flag · 4989 | DATA-ONLY | S | C-XML |
| white lion doll · 36019 | DATA-ONLY | S | C-XML |
| white marble floor · 409, 8131, 8228–8230, 8756, 31288–31295, 31300, 31312, 35996–35998, 36000–36011, 36532 | DATA-ONLY | S | C-XML |
| white pawn · 3535 | DATA-ONLY | S | C-XML |
| white skull · 37337 | DATA-ONLY | S | C-XML |
| white stone pillar · 5307 | DATA-ONLY | S | C-XML |
| white stone railing · 2222–2233, 5304–5306, 5308–5313 | DATA-ONLY | S | C-XML |
| white stone room divider · 53626 | DATA-ONLY | S | C-APP |
| white stone tile · 463 | DATA-ONLY | S | C-XML |
| white stone wall · 1356–1364, 5009–5010 | DATA-ONLY | S | C-XML |
| white stone wall window · 1740–1743 | DATA-ONLY | S | C-XML |
| white tapestry · 2665–2666 | DATA-ONLY | S | C-XML |
| white token · 3534 | DATA-ONLY | S | C-XML |
| wicked witch · 34326 | DATA-ONLY | S | C-XML |
| wicked witch · 53636 | DATA-ONLY | S | C-APP |
| wicker basket · 21802 | DATA-ONLY | S | C-XML |
| wicker bed · 49200–49210 | DATA-ONLY | S | C-APP |
| wicker cabinet · 49193–49194 | DATA-ONLY | S | C-APP |
| wicker chair · 49188–49191 | DATA-ONLY | S | C-APP |
| wicker chest · 49195–49198 | DATA-ONLY | S | C-APP |
| wicker table · 49192 | DATA-ONLY | S | C-APP |
| wild desert rose · 31330 | DATA-ONLY | S | C-XML |
| wild desert roses · 30427 | DATA-ONLY | S | C-XML |
| wild roses · 18808–18813, 18910 | DATA-ONLY | S | C-XML |
| wild wine · 9844–9845 | DATA-ONLY | S | C-XML |
| wilds monsters outfit · 19125–19128 | DATA-ONLY | S | C-XML |
| willow · 3616 | DATA-ONLY | S | C-XML |
| winch · 17940–17941, 17943–17945 | DATA-ONLY | S | C-XML |
| window · 7891, 8273–8274, 10147–10158, 10992, 15995–16006, 16050–16061, 17141–17146, 17149, 17154–17159, 17162, 17626–17629, 37961–37962, 49286, 49292, 49424–49425 | DATA-ONLY | S | C-XML |
| window · 49737–49738, 49740–49741 | DATA-ONLY | S | X-XML |
| window shutter · 19437–19438, 19463–19464, 19519–19520 | DATA-ONLY | S | C-XML |
| window wall · 30754–30755 | DATA-ONLY | S | C-XML |
| windroot tree · 25476–25478 | DATA-ONLY | S | C-XML |
| wine cask · 2521 | DATA-ONLY | S | C-XML |
| witchcraft bed · 43716–43726 | DATA-ONLY | S | C-APP |
| witchcraft bookstand · 43704–43706 | DATA-ONLY | S | C-APP |
| witchcraft cabinet · 43688 | DATA-ONLY | S | C-APP |
| witchcraft cage · 43708 | DATA-ONLY | S | C-APP |
| witchcraft chair · 43682–43684 | DATA-ONLY | S | C-APP |
| witchcraft cupboard · 43699 | DATA-ONLY | S | C-APP |
| witchcraft fireplace · 43694–43696 | DATA-ONLY | S | C-APP |
| witchcraft portal · 43690–43692 | DATA-ONLY | S | C-APP |
| witchcraft summoning circle · 43702 | DATA-ONLY | S | C-APP |
| witches cauldron plant · 3885, 9886 | DATA-ONLY | S | C-XML |
| withered plants · 10348–10351 | DATA-ONLY | S | C-XML |
| wolf hide · 11823–11824 | DATA-ONLY | S | C-XML |
| wolf trophy · 2671–2674 | DATA-ONLY | S | C-XML |
| wood · 7916–7923 | DATA-ONLY | S | C-XML |
| wood floor tile · 31301, 31314 | DATA-ONLY | S | C-XML |
| wood tile · 25751 | DATA-ONLY | S | C-XML |
| woode · 33149 | DATA-ONLY | S | C-XML |
| wooden bars · 2291–2298 | DATA-ONLY | S | C-XML |
| wooden bull · 6989–6992 | DATA-ONLY | S | C-XML |
| wooden cabin · 17229, 33734–33735 | DATA-ONLY | S | C-XML |
| wooden coffin · 162–167, 2475–2477 | DATA-ONLY | S | C-XML |
| wooden column · 5320–5330, 5503 | DATA-ONLY | S | C-XML |
| wooden decoration · 6993–6998 | DATA-ONLY | S | C-XML |
| wooden dragon · 6987–6988 | DATA-ONLY | S | C-XML |
| wooden floor · 408, 439–450, 452–462, 464, 486–498, 563–564, 571–572, 589–592, 628, 878, 905, 5743–5744, 7357, 7769, 7867, 7886, 8308–8318, 8653–8654, 9488–9499, 11316, 12846, 15596–15608, 15612–15615, 17937, 17982, 17985, 19224–19235 | DATA-ONLY | S | C-XML |
| wooden flute · 3262 | DATA-ONLY | S | C-XML |
| wooden gable · 16581–16582, 17933–17935 | DATA-ONLY | S | C-XML |
| wooden horse · 4059 | DATA-ONLY | S | C-XML |
| wooden ladder · 17230, 31129–31130 | DATA-ONLY | S | C-XML |
| wooden mouthpiece · 43862 | DATA-ONLY | S | C-APP |
| wooden planks · 5296, 5298, 5301, 6473–6474, 9141, 12176–12177, 16576–16577, 16579–16580, 16584, 16595–16600, 16608–16615, 31051, 31064–31072, 34252 | DATA-ONLY | S | C-XML |
| wooden pole · 8739 | DATA-ONLY | S | C-XML |
| wooden railing · 2154–2161, 2234–2241, 5253–5254, 5314–5319, 5520, 7095–7101 | DATA-ONLY | S | C-XML |
| wooden ramp · 16573–16575, 17235–17237 | DATA-ONLY | S | C-XML |
| wooden roof · 1177–1196 | DATA-ONLY | S | C-XML |
| wooden scaffolding · 17231, 31038–31050, 31052, 31056, 31060–31063 | DATA-ONLY | S | C-XML |
| wooden stairs · 1958, 7881 | DATA-ONLY | S | C-XML |
| wooden stake · 51030 | DATA-ONLY | S | C-APP |
| wooden strut · 16583, 16601 | DATA-ONLY | S | C-XML |
| wooden ties · 9114 | DATA-ONLY | S | C-XML |
| wooden trash · 398, 3136–3138, 3140, 4849, 34249 | DATA-ONLY | S | C-XML |
| wooden trash · 53009 | DATA-ONLY | S | G-APP |
| wooden treadmill · 16572, 17228, 17515, 17520 | DATA-ONLY | S | C-XML |
| wooden trunk · 11809–11810 | DATA-ONLY | S | C-XML |
| wooden wall · 5260–5274, 6839–6849, 28496–28498, 28500 | DATA-ONLY | S | C-XML |
| wooden wheel · 33721–33722 | DATA-ONLY | S | C-XML |
| wooden window · 5275–5276 | DATA-ONLY | S | C-XML |
| woods · 33724–33726 | DATA-ONLY | S | C-XML |
| world board · 19236, 19245 | DATA-ONLY | S | C-XML |
| worn dress · 21417 | DATA-ONLY | S | C-XML |
| worn leather boots · 32000 | DATA-ONLY | S | C-XML |
| worn out pirate boots · 21416 | DATA-ONLY | S | C-XML |
| wounded shark · 31165 | DATA-ONLY | S | C-XML |
| wrecked figurehead · 5450 | DATA-ONLY | S | C-XML |
| wrecked opticorder forge · 23571 | DATA-ONLY | S | C-XML |
| wrecked ship cabin railing · 5453–5454 | DATA-ONLY | S | C-XML |
| wrecked ship cabin wall · 5449, 5451–5452 | DATA-ONLY | S | C-XML |
| wrecked ship hull · 5455–5458 | DATA-ONLY | S | C-XML |
| wrecked ventilation grill · 5459 | DATA-ONLY | S | C-XML |
| writing desk · 27876–27881, 28268–28273, 28481–28482, 28661–28662 | DATA-ONLY | S | C-XML |
| writings of Iniv I · 31564, 31566 | DATA-ONLY | S | C-XML |
| writings of Iniv II · 31562 | DATA-ONLY | S | C-XML |
| writings of Iniv III · 31563, 31565 | DATA-ONLY | S | C-XML |
| Xodet&#x27;s first wand · 9187 | DATA-ONLY | S | C-XML |
| yalahar coal basin · 9043 | DATA-ONLY | S | C-XML |
| yalahari folio · 9193 | DATA-ONLY | S | C-XML |
| yalahari inkwell · 9192 | DATA-ONLY | S | C-XML |
| yalaharian carpet · 30956–30959 | DATA-ONLY | S | C-XML |
| yarn-winding winch · 21825 | DATA-ONLY | S | C-XML |
| yellow 25 years balloon · 37347 | DATA-ONLY | S | C-XML |
| yellow balloon · 37220 | DATA-ONLY | S | C-XML |
| yellow cake carpet · 37287 | DATA-ONLY | S | C-XML |
| yellow fireworks rocket · 30210 | DATA-ONLY | S | C-XML |
| yellow glowing mushroom · 15128 | DATA-ONLY | S | C-XML |
| yellow lever · 21126 | DATA-ONLY | S | C-XML |
| yellow maple · 3620 | DATA-ONLY | S | C-XML |
| yellow pincher bush · 24039 | DATA-ONLY | S | C-XML |
| yellow powder · 6547 | DATA-ONLY | S | C-XML |
| yellow rose · 3660 | DATA-ONLY | S | C-XML |
| yellow rubber duck · 53174 | DATA-ONLY | S | G-APP |
| yellow skull · 37339 | DATA-ONLY | S | C-XML |
| yellow tapestry · 2648–2649 | DATA-ONLY | S | C-XML |
| yellow Tibia carpet · 37294 | DATA-ONLY | S | C-XML |
| yellow worm-away · 52999 | DATA-ONLY | S | G-APP |
| yeti doll · 39757 | DATA-ONLY | S | C-XML |
| Yonan&#x27;s list · 31715 | DATA-ONLY | S | C-XML |
| young fraelofingu · 12419 | DATA-ONLY | S | C-XML |
| your inbox · 12902 | DATA-ONLY | S | C-XML |
| your store inbox · 23396 | DATA-ONLY | S | C-XML |
| your supply stash · 28750 | DATA-ONLY | S | C-XML |
| Zaoan chess box · 18339, 31282 | DATA-ONLY | S | C-XML |
| zaoan decoration · 9774–9791, 9804, 9809–9810, 9911–9912, 10001–10008, 10010, 10012–10021, 10072–10081 | DATA-ONLY | S | C-XML |
| zaoan wall · 9733–9773 | DATA-ONLY | S | C-XML |
| Zirella&#x27;s cart · 7751 | DATA-ONLY | S | C-XML |
| Unnamed appearance · 879, 4014–4015, 4019, 4028, 4830, 4833, 4880, 5404, 6858–6867, 7288, 7937, 8065, 8527–8528, 9146, 9290, 9305, 9426, 9533–9536, 9673–9674, 9676–9682, 9962, 10188, 10220, 10615–10674, 10682–10690, 10711–10726, 10728–10743, 10745, 10747, 10749–10751 | DATA-ONLY | S | C-APP |
| Unnamed appearance · 10752–10769, 10771–10772, 10823–10828, 10843–10845, 10848–10855, 10858–10860, 10862–10863, 10866–10870, 10969–10974, 11062–11066, 11069–11082, 11085, 11101–11113, 11150–11151, 11156, 11158, 11193–11199, 11211–11220, 12072, 12370–12378, 12403–12405, 12412, 12414–12418, 12420, 12422–12423, 12426–12428, 12480–12481, 12484, 12507–12508, 12518, 12564–12569, 12635, 12700–12704 | DATA-ONLY | S | C-APP |
| Unnamed appearance · 12705–12710, 12712, 12743–12746, 12808, 12820, 13084, 13168–13169, 13378–13379, 13381, 13401–13412, 13425–13428, 13539–13550, 13557, 13646, 13648–13650, 13671, 13679, 13770, 13811–13822, 13841, 14890–14892, 14899–14912, 15004–15015, 15158–15164, 15609–15610, 16007, 16602–16607, 18903–18905, 18957, 20012–20015, 20232, 20658–20661, 23461, 23463, 23465–23468, 23472, 24248, 24257, 25176–25181, 25801, 26168, 27260, 27882–27887 | DATA-ONLY | S | C-APP |
| Unnamed appearance · 27888–27893, 28009–28010, 28362, 28516, 28827–28828, 28911, 31718–31719, 32539–32540, 32766, 32859–32862, 32867–32892, 32898, 32906, 32942, 32980–33003, 33009–33017, 33050–33051, 33054, 33056, 33059–33092, 33117–33120, 33131–33148, 33150, 33263, 33275–33277, 33296 | DATA-ONLY | S | C-APP |
| Unnamed appearance · 33297–33302, 33321–33329, 33684–33685, 33705–33706, 33710–33712, 33715–33716, 33720, 33723, 33727–33730, 33733, 33736–33739, 33753–33765, 33786–33787, 33826–33837, 33847–33850, 33878–33885, 33910–33911, 33914–33915, 33951, 33985–34003, 34009–34013, 34108, 34168–34169, 34233–34236, 34240, 34248, 34250–34251, 34260, 34333, 34335–34337, 34339–34369 | DATA-ONLY | S | C-APP |
| Unnamed appearance · 34370–34398, 34404–34407, 34412–34457, 34462–34503, 34550–34577, 34589 | DATA-ONLY | S | C-APP |
| Unnamed appearance · 34590–34618, 34627–34646, 34796–34844, 34846–34857, 34900–34939 | DATA-ONLY | S | C-APP |
| Unnamed appearance · 34940–35025, 35046–35076, 35105–35135, 35137–35138 | DATA-ONLY | S | C-APP |
| Unnamed appearance · 35139–35152, 35194–35201, 35210–35225, 35235–35278, 35292–35323, 35331–35335, 35348–35357, 35367–35368, 35381–35383, 35385–35387, 35389–35401 | DATA-ONLY | S | C-APP |
| Unnamed appearance · 35402–35429, 35434–35445, 35478, 35480–35489, 35494, 35496–35499, 35501, 35503–35507, 35509–35511, 35513, 35567–35570, 35575, 35583, 35597–35598, 35601–35603, 35655–35685, 35696–35716, 35823–35829, 35843–35845, 35847, 35908, 35976, 35979, 36021–36027 | DATA-ONLY | S | C-APP |
| Unnamed appearance · 36028–36077, 36097–36124, 36482–36495, 36497–36531, 36533–36540, 36546–36548, 36584–36585, 36587–36596 | DATA-ONLY | S | C-APP |
| Unnamed appearance · 36597, 36602–36604, 36606–36608, 36613–36616, 36655, 36711, 36744–36747, 36828–36832, 36834, 36839, 36848–36864, 36870–36874, 36924–36928, 36934–36937, 36962, 36974–36975, 36977, 37035–37051, 37160, 37169, 37172, 37314–37316, 37318–37320, 37322–37330, 37411–37413, 37473–37490, 37492–37495, 37577–37578, 37599–37602, 37606, 37621–37644 | DATA-ONLY | S | C-APP |
| Unnamed appearance · 37645–37699, 37701, 37707, 37714, 37716, 37747–37748, 38037–38053, 38100–38107, 38636, 38643, 38645–38646, 38835–38841, 38847–38848, 38933, 39092–39106, 39139, 39143, 39170–39172, 39236, 39245, 39345–39347, 39349–39350, 39367–39368, 39372–39374, 39513–39514, 39516, 39533–39534, 39564, 39566–39567, 39708–39709, 39747–39751, 39811–39812, 39814 | DATA-ONLY | S | C-APP |
| Unnamed appearance · 39815–39817, 39819–39823, 39825–39852, 39854–39856, 39858–39877, 39906–39918, 39920, 39922, 39924, 39940–39948, 39950–39958, 39963–40015, 40017–40020 | DATA-ONLY | S | C-APP |
| Unnamed appearance · 40021, 40104–40154, 40196–40261, 40264–40278, 40280, 40282–40295, 40297, 40299 | DATA-ONLY | S | C-APP |
| Unnamed appearance · 40300–40301, 40303–40335, 40337–40348, 40350–40385, 40387–40427, 40429, 40431, 40433, 40435–40442, 40449, 40451–40464 | DATA-ONLY | S | C-APP |
| Unnamed appearance · 40465–40513, 40519–40521, 40536–40577, 40579–40580, 40597, 40600, 40604–40605, 42049, 42074, 42076–42084, 42086–42124 | DATA-ONLY | S | C-APP |
| Unnamed appearance · 42125–42174, 42176–42189, 42191–42206, 42237–42239, 42241–42246, 42250, 42265–42266, 42310, 42313–42314, 42318, 42370–42389, 42398–42431 | DATA-ONLY | S | C-APP |
| Unnamed appearance · 42432–42447, 42582–42617, 42630–42631, 42633–42715, 42746–42751, 42753–42759 | DATA-ONLY | S | C-APP |
| Unnamed appearance · 42760–42800, 42802, 42804, 42806, 42808–42850, 42852, 42854–42876, 42880–42882, 42886–42902, 42905–42923 | DATA-ONLY | S | C-APP |
| Unnamed appearance · 42924–42963, 42972–42995, 42997–43068, 43072–43074, 43076, 43078, 43080–43088 | DATA-ONLY | S | C-APP |
| Unnamed appearance · 43089–43128, 43135–43244 | DATA-ONLY | S | C-APP |
| Unnamed appearance · 43245–43293, 43296, 43298–43299, 43308–43317, 43321–43355, 43358–43371, 43373, 43375–43412 | DATA-ONLY | S | C-APP |
| Unnamed appearance · 43413–43485, 43487–43498, 43500, 43507–43508, 43516, 43518–43551, 43584, 43586–43588, 43591–43613 | DATA-ONLY | S | C-APP |
| Unnamed appearance · 43614–43624, 43626–43664, 43728, 43741, 43745–43750, 43759–43761, 43768–43770, 43772–43777, 43783–43785, 43791, 43802–43809, 43812, 43889, 43904–43914, 43918–43929, 43931–43945, 43956–43958, 43960, 43970–43993 | DATA-ONLY | S | C-APP |
| Unnamed appearance · 43994–44007, 44009–44011, 44027, 44040–44043, 44047, 44049, 44063, 44069–44071, 44151–44155, 44159–44178, 44184–44187, 44236–44269, 44272–44330 | DATA-ONLY | S | C-APP |
| Unnamed appearance · 44331–44347, 44350, 44353–44354, 44367–44368, 44370–44391, 44393, 44399–44431, 44441–44448, 44476–44514, 44521–44524, 44531–44532, 44557, 44559–44560, 44562–44563, 44566–44573, 44575–44580 | DATA-ONLY | S | C-APP |
| Unnamed appearance · 44581–44601, 44614–44618, 44625–44635, 44644–44647, 44650, 44655, 44678–44679, 44688–44691, 44693–44697, 44699–44703, 44705, 44718–44726, 44730, 44732–44735, 44756–44757, 44765–44766, 44768, 44775, 44779, 44783–44812, 44814–44833, 44835–44846, 44849–44850, 44852–44856 | DATA-ONLY | S | C-APP |
| Unnamed appearance · 44857, 44860–44894, 44903–44912, 44919–44940, 44949–45030 | DATA-ONLY | S | C-APP |
| Unnamed appearance · 45031–45047, 45049–45067, 45076–45152, 45162–45196, 45198–45199 | DATA-ONLY | S | C-APP |
| Unnamed appearance · 45200–45287, 45289–45317, 45359–45391 | DATA-ONLY | S | C-APP |
| Unnamed appearance · 45392–45393, 45402–45433, 45436–45488, 45490–45492, 45531–45581, 45587–45595 | DATA-ONLY | S | C-APP |
| Unnamed appearance · 45596–45634, 45658, 45661–45724, 45727–45772 | DATA-ONLY | S | C-APP |
| Unnamed appearance · 45773–45876, 46618–46624, 46629–46646, 48101, 48103–48104, 48106–48107, 48110–48111, 48113, 48119–48131 | DATA-ONLY | S | C-APP |
| Unnamed appearance · 48132–48177, 48180, 48182–48183, 48185–48189, 48191, 48193, 48214–48237, 48242–48247, 48269–48270, 48272, 48279, 48281–48282, 48284–48295, 48338–48339, 48341, 48347–48348, 48350–48352, 48354–48358, 48364–48365, 48367–48375, 48380–48381, 48383–48385, 48407–48412, 48414–48415, 48417–48418, 48421, 48425–48430 | DATA-ONLY | S | C-APP |
| Unnamed appearance · 48431–48440, 48445–48448, 48453–48456, 48458–48466, 48468–48474, 48476–48479, 48484–48492, 48503–48504, 48507, 48518–48519, 48532–48543, 48545–48573, 48580–48581, 48583–48585, 49042, 49044–49071, 49101–49115, 49117–49119, 49121–49123, 49125–49126 | DATA-ONLY | S | C-APP |
| Unnamed appearance · 49127–49138, 49140, 49142–49146, 49151–49155, 49157, 49165–49173, 49270, 49278, 49291, 49295–49296, 49302–49317, 49322–49329, 49380–49387, 49404, 49408–49409, 49414–49423, 49426–49452, 49473–49494, 49600–49617 | DATA-ONLY | S | C-APP |
| Unnamed appearance · 49618–49632, 49652–49654, 49690–49697, 49726–49727, 49784–49801, 49850, 49853–49857, 49888–49889, 49895–49901, 49903, 49905–49907, 49944–49947, 49949–49952, 49968–49969, 50031–50033, 50035–50038, 50068, 50073–50081, 50086–50095, 50097–50100, 50109–50116, 50120, 50125–50130, 50144–50145, 50307, 50325–50328, 50331–50333, 50339–50357 | DATA-ONLY | S | C-APP |
| Unnamed appearance · 50358–50434, 50437–50483, 50492–50517 | DATA-ONLY | S | C-APP |
| Unnamed appearance · 50518–50546, 50548–50550, 50552, 50554, 50556–50563, 50565–50621, 50623–50673 | DATA-ONLY | S | C-APP |
| Unnamed appearance · 50674–50823 | DATA-ONLY | S | C-APP |
| Unnamed appearance · 50824–50836, 50858–50974, 50976–50978, 50982–50998 | DATA-ONLY | S | C-APP |
| Unnamed appearance · 50999–51029, 51036–51076, 51080–51118, 51120–51158 | DATA-ONLY | S | C-APP |
| Unnamed appearance · 51159–51185, 51187, 51191–51195, 51200–51203, 51228–51235, 51238–51258, 51277–51282, 51285–51288, 51292, 51296–51298, 51300–51301, 51309, 51311–51313, 51321–51327, 51329–51369, 51371–51375, 51378–51379, 51382–51388, 51402–51403 | DATA-ONLY | S | C-APP |
| Unnamed appearance · 51404–51418, 51431–51438, 51469, 51488–51493, 51502–51503, 51513–51518, 51520–51522, 51528, 51539, 51557–51559, 51565–51567, 51597–51622, 51624–51635, 51637–51640, 51655, 51658–51662, 51664–51665, 51667–51680, 51697–51701, 51705, 51715–51720, 51748, 51756, 51779–51781, 51798–51817 | DATA-ONLY | S | C-APP |
| Unnamed appearance · 51818–51848, 51853–51870, 51872–51873, 51878–51894, 51896–51921, 51923–51960, 51962–51972, 51979–51980, 52067–52071 | DATA-ONLY | S | C-APP |
| Unnamed appearance · 52072–52112, 52121–52229 | DATA-ONLY | S | C-APP |
| Unnamed appearance · 52230–52331, 52339–52347, 52362–52400 | DATA-ONLY | S | C-APP |
| Unnamed appearance · 52401–52456, 52458–52466, 52546–52547, 52576–52585, 52587–52588, 52590–52631, 52639–52648, 52650–52656, 52665–52668, 52697–52704 | DATA-ONLY | S | C-APP |
| Unnamed appearance · 52721–52724, 52733–52737, 52741, 52749, 52756–52757, 52760–52780, 52786–52787, 52790–52798, 52826–52827, 52829, 52831–52837, 52862–52863, 52872, 52875–52959, 52965–52971 | DATA-ONLY | S | C-APP |
| Unnamed appearance · 52972, 53006, 53066–53072, 53075–53077, 53079–53081, 53083–53085, 53087–53089, 53091–53093, 53095–53097, 53099–53102, 53104–53107, 53109, 53111–53112, 53114–53118, 53120–53121, 53123–53124, 53126–53127, 53129–53131, 53136–53141, 53156–53157, 53159–53160, 53193–53196, 53368, 53412–53421, 53439, 53556–53557, 53631, 53749, 54232–54233 | DATA-ONLY | S | C-APP |
| Unnamed appearance · 52977–52978, 52985–52986, 52988–52990, 52993–52995, 53000–53001, 53007–53008, 53010, 53012–53063, 53401–53411, 53452–53454, 53516–53521, 53523–53524, 54753–54754, 55095, 55117 | DATA-ONLY | S | G-APP |
| Unnamed appearance · 53234–53286, 53289–53367, 53369–53379, 53381–53387 | DATA-ONLY | S | X-APP |
| Unnamed appearance · 53388–53392, 53394–53400, 53424–53429, 53432–53437, 53442–53451, 53455–53513, 53515, 53525–53531, 53533–53541, 53543–53555, 53558–53571, 53591–53603 | DATA-ONLY | S | X-APP |
| Unnamed appearance · 53604–53608, 53638–53663, 53682–53684, 53687–53690, 53694, 53697–53748, 53775, 53779–53781, 53809–53822, 53832–53840, 53842–53854, 53885–53896, 53898–53904 | DATA-ONLY | S | X-APP |
| Unnamed appearance · 53905–53942, 53944–53996, 54018–54027, 54049–54096, 54106 | DATA-ONLY | S | X-APP |
| Unnamed appearance · 54107–54127, 54129–54132, 54134–54229, 54231, 54234, 54237–54252, 54254–54260, 54263–54264, 54271–54272 | DATA-ONLY | S | X-APP |
| Unnamed appearance · 54273–54323, 54325–54334, 54338, 54347–54351, 54365–54368, 54377–54385, 54395, 54400–54403, 54428–54432, 54446–54474, 54476–54479, 54481–54507 | DATA-ONLY | S | X-APP |
| Unnamed appearance · 54508–54509, 54516–54551, 54553–54556, 54558–54563, 54565, 54567, 54572–54577, 54579–54580, 54582–54586, 54605–54608, 54612, 54617–54629, 54633–54634, 54637, 54641–54645, 54652–54666, 54682–54687, 54701–54710, 54722–54725, 54751 | DATA-ONLY | S | X-APP |
