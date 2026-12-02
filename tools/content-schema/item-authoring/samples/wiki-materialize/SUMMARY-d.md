# CTGAP-IDATA-D item evidence

Range `19309–25967` inclusive at Oteryn base `2b59f53a31bf25a7de863a20ce16bcc29947fcc9`.

| Population | Count |
|---|---:|
| Numeric IDs in the range | 6,659 |
| Oteryn `oteryn:item.tibia.iN` records in the range | 5,574 |
| Non-deprecated archive Object pages naming IDs in the range | 1,274 |
| Distinct in-range IDs named by those pages | 1,541 |
| Oteryn records with a qualifying archive page | 1,520 |
| Oteryn records with a qualifying page and `materializable: false` | 1,442 |
| Eligible records delivered across 3 packets | 1,442 |

- [idata-d-000.json](idata-d-000.json) contains 500 items.
- [idata-d-001.json](idata-d-001.json) contains 500 items.
- [idata-d-002.json](idata-d-002.json) contains 442 items.

## Source coverage

The source is the retained November 8, 2026 TibiaWiki archive export (SHA-256 `e41194ac50c33538d296d448702429caff8e5537eec673326ce6db49436d5a6c`). Each join uses the page's own main-namespace `Infobox Object` and its explicit `itemid`. The archive XML supplies the revision IDs. The existing repository field reader independently found 1,527 IDs in this range. The 14-ID difference comes from expanding the interior of the explicit `24845-24860` interval. [Flower Petals, revision 1011521](https://tibia.fandom.com/wiki/Special:Redirect/revision/1011521)

Crystal is pinned at `201189f871d23597b82caf88fd611454a2ddefb8`. Canary is pinned at `666a60f6fef803b043cbaf1c7b5fab219da9bfa9`. Each donor's XML and appearance table covers every eligible ID. The repository's client 15.30 appearance asset also covers all 1,442 IDs and agrees with the cited Crystal appearance data for pickupability, movability, stacking, containers, clothes slots and forge classification. [Crystal](https://github.com/zimbadev/crystalserver/tree/201189f871d23597b82caf88fd611454a2ddefb8/data/items) · [Canary](https://github.com/opentibiabr/canary/tree/666a60f6fef803b043cbaf1c7b5fab219da9bfa9/data/items) · [Repository appearance asset](../../../../../content/assets/files/appearances-2dfa943b548472a1ddc7bc5afe97945bc75e14f1f41d74f728f8e622f5dae7e2.dat)

Each source entry has a JSON Pointer relative to the group's value. It cites the XML line, the appearance object ID and hash with its protobuf declaration, or the wiki page ID, revision, and infobox field. The packets hold partial group values. Source-local target IDs and linked titles remain evidence where an exact Oteryn Item ref is unavailable. Wiki prose was used for explicit item facts with a clear subject and meaning. Other quest, reward, store and acquisition text was left outside the packets.

## Semantics and conflicts

A filled group has at least one sourced value. Unobserved fields remain absent. Each `conflict` object holds alternatives and their sources at the disputed field. Crystal takes precedence over Canary where both supply the field. Wiki and donor disagreements are retained for review. Presentation comparisons disregard casing and terminal periods in names, plurals and descriptions. Classification comparisons preserve taxonomy differences after spelling normalization.

| Semantics group | Items with a sourced group | Disputed fields |
|---|---:|---:|
| `charges` | 31 | 0 |
| `classification` | 1,439 | 125 |
| `container` | 60 | 1 |
| `equipment` | 378 | 1 |
| `fluid` | 4 | 0 |
| `imbuement` | 96 | 0 |
| `physical` | 1,442 | 37 |
| `presentation` | 1,442 | 361 |
| `protection` | 78 | 0 |
| `readable_writeable` | 9 | 0 |
| `skill_modifiers` | 159 | 0 |
| `stack` | 1,442 | 3 |
| `temporal` | 157 | 4 |
| `trade_restrictions` | 747 | 13 |
| `use_transform` | 855 | 0 |
| `weapon` | 260 | 26 |

There are **571 disputed fields across 444 items**. All disputes include a donor and a wiki observation.

## Skipped items

- **78 records already materializable**, all with qualifying wiki pages. IDs 20055, 20057, 20275–20276, 20310, 20355, 20357, 21124, 21143–21146, 21203, 21291, 21333–21334, 21378, 21389, 21392, 21466–21467, 21469, 21504, 21554, 21897, 21982, 22008, 22158, 22160, 22185, 22187, 22254, 22516, 22721, 23373–23375, 23509, 23512, 23525, 23535–23536, 23538, 23545, 23732–23734, 23738, 23810, 23986, 24382–24383, 24390, 24393, 24396, 24439, 24943–24948, 24964, 25088–25089, 25235, 25238, 25242, 25244, 25296, 25302–25303, 25306, 25692, 25698, 25729, 25737, 25746.
- **2 records with only a deprecated Object page**. IDs 24414, 24842.
- **4,052 other Oteryn records with no qualifying archive Object page**.
- **21 archive IDs without a matching Oteryn Item record**. IDs 22029–22042, 22329–22331, 23345–23348.
- **0 eligible records skipped**.

<details>
<summary>Oteryn record IDs with no matching Object page</summary>

19309–19311, 19313, 19315–19325, 19338–19350, 19375–19385, 19387–19389, 19392–19394, 19401–19408, 19411–19470, 19477–19492, 19494–19603, 19608–19674, 19677–19756, 19763–19764, 19767–19777, 19782–19790, 19800–19802, 19806–19807, 19824–19917, 19919–19933, 19946–19981, 20016–20028, 20031–20032, 20035–20036, 20039, 20041, 20043–20044, 20051–20052, 20058–20061, 20091–20093, 20108, 20110, 20115, 20121–20124, 20126.

20128, 20130, 20132–20137, 20142–20164, 20171–20175, 20177–20180, 20185–20188, 20191–20195, 20197, 20212–20215, 20217–20231, 20233–20236, 20238–20251, 20253–20263, 20265–20269, 20283–20298, 20300–20307, 20316–20319, 20321–20340, 20344, 20351–20353, 20358–20363, 20367–20372, 20374–20473, 20476–20496, 20499–20500, 20503–20508, 20518–20542, 20544–20572, 20574–20577, 20579–20634, 20636–20641, 20643–20645, 20647, 20650–20657.

20662–20668, 20670–20726, 20728–20730, 20732, 20734–20736, 20738–20744, 20746–20790, 20801–20887, 20889, 20895–20929, 20931–21035, 21041–21045, 21050–21087, 21090–21102, 21108–21120, 21123, 21135–21136, 21138–21140, 21149, 21151, 21153, 21190–21191, 21211–21212, 21221–21290, 21293–21294, 21297–21298, 21300, 21302–21307, 21311–21322, 21324–21327, 21331–21332, 21335–21336, 21341–21342, 21344–21346, 21365.

21380, 21393, 21398–21399, 21406–21410, 21414–21415, 21419–21434, 21437–21438, 21440–21443, 21446–21457, 21468, 21471–21481, 21484–21499, 21501–21503, 21508–21513, 21515–21553, 21559–21569, 21571, 21575–21597, 21660–21681, 21693–21694, 21696–21737, 21739–21741, 21743–21744, 21748–21751, 21778–21786, 21788–21791, 21793, 21796–21799, 21802, 21807, 21813, 21818, 21821–21825, 21829, 21835.

21842, 21844, 21854–21855, 21863–21867, 21882, 21884–21891, 21893–21896, 21900, 21903–21904, 21907–21913, 21935, 21938, 21940–21943, 21945, 21956–21961, 21965–21968, 21970–21972, 21977–21980, 21983–22006, 22010–22025, 22065–22073, 22078–22081, 22089–22092, 22106, 22108–22111, 22117, 22124, 22126, 22131, 22133, 22135–22150, 22156–22157, 22161–22169, 22173–22180, 22196.

22252–22253, 22260–22264, 22266–22270, 22274–22282, 22290–22292, 22295–22298, 22300–22305, 22307, 22309, 22311–22318, 22321–22322, 22326–22327, 22335, 22337, 22339–22347, 22349–22360, 22362–22409, 22411–22413, 22415–22417, 22419–22493, 22495–22509, 22517, 22538–22570, 22579–22618, 22626–22640, 22643–22644, 22646–22648, 22670–22677, 22688, 22691, 22709, 22716–22719, 22725, 22732–22733, 22739.

22741–22745, 22747–22750, 22768, 22776–22787, 22793–22795, 22864, 22872–22874, 22877–22878, 22880–22881, 22892, 22894, 23057, 23060, 23063, 23066, 23069, 23072, 23075, 23078, 23081, 23084, 23087, 23090, 23095–23110, 23114, 23119, 23124, 23129, 23134, 23139–23140, 23144–23153, 23163–23186, 23189, 23191–23192, 23195–23222.

23343–23344, 23349–23351, 23354–23357, 23360–23372, 23376–23395, 23412–23413, 23415–23416, 23469–23471, 23478–23481, 23527–23528, 23539–23540, 23547, 23553–23570, 23574–23602, 23604–23667, 23726–23728, 23735, 23737, 23739, 23741, 23817–23852, 23854–23883, 23897–23928, 23949–23981, 23983–23984, 23987–23990, 23993–24013, 24015–24032, 24034–24040, 24043–24086, 24089–24186, 24188–24192, 24195–24198, 24209–24212, 24225–24232.

24234–24243, 24245–24247, 24250–24256, 24286–24309, 24313–24317, 24357–24358, 24398–24401, 24403, 24406–24408, 24410–24413, 24437, 24441, 24444–24445, 24448–24449, 24452–24453, 24456–24457, 24460–24461, 24464–24465, 24468–24469, 24472–24473, 24486–24489, 24497–24503, 24506–24524, 24529–24656, 24665–24695, 24697–24839, 24866–24872, 24874, 24879–24886, 24888–24928, 24932, 24952, 24981–25010, 25015–25022, 25037.

25046, 25049, 25051, 25053, 25055, 25057, 25063–25078, 25080–25087, 25090, 25105–25111, 25114–25129, 25131–25138, 25141–25142, 25146–25175, 25185–25202, 25234, 25236–25237, 25240–25241, 25243, 25245–25294, 25298–25299, 25307–25310, 25321–25330, 25333–25359, 25362–25365, 25368–25384, 25387–25404, 25408–25443, 25445–25480, 25487–25506, 25509–25524, 25574–25631, 25635–25681, 25684, 25690.

25703, 25706–25713, 25716–25717, 25719, 25724–25728, 25736, 25738–25741, 25749–25756, 25761–25767, 25769–25772, 25783, 25794, 25798–25800, 25804–25831, 25839–25846, 25851–25866, 25871–25878, 25893, 25912.

</details>
