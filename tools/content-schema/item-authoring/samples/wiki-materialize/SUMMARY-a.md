# CTGAP-IDATA-A item evidence

Base `2b59f53a31bf25a7de863a20ce16bcc29947fcc9`. Inclusive Tibia item ID range `100–6166`.

| Scope | Count |
| --- | ---: |
| Integer IDs in range | 6,067 |
| Existing Oteryn Item records in range | 5,975 |
| Existing non-materializable Item records in range | 5,496 |
| IDs with a qualifying archive object page | 2,785 |
| Existing Item records with a qualifying archive object page | 2,785 |
| Eligible Items written | 2,350 |
| Eligible Items omitted | 0 |
| Eligible Items with multiple qualifying archive pages | 47 |
| Items with at least one conflict | 676 |
| Field conflicts | 856 |

## Packets

| File | Items | First ID | Last ID |
| --- | ---: | ---: | ---: |
| [idata-a-000.json](idata-a-000.json) | 500 | 100 | 1408 |
| [idata-a-001.json](idata-a-001.json) | 500 | 1415 | 2482 |
| [idata-a-002.json](idata-a-002.json) | 500 | 2483 | 3343 |
| [idata-a-003.json](idata-a-003.json) | 500 | 3344 | 5037 |
| [idata-a-004.json](idata-a-004.json) | 350 | 5038 | 6131 |

## Semantics coverage

Filled counts each Item once per group if it has at least one sourced, non-conflicting value. Present includes groups with only conflict alternatives. Unsourced groups are absent from `semantics` and listed in `unsourced_groups`.

| Group | Present | Filled | Unsourced | Field conflicts |
| --- | ---: | ---: | ---: | ---: |
| `presentation` | 2,350 | 2,350 | 0 | 477 |
| `physical` | 2,350 | 2,350 | 0 | 51 |
| `stack` | 497 | 497 | 1,853 | 0 |
| `container` | 119 | 119 | 2,231 | 15 |
| `equipment` | 204 | 186 | 2,146 | 19 |
| `weapon` | 98 | 97 | 2,252 | 27 |
| `protection` | 78 | 78 | 2,272 | 0 |
| `skill_modifiers` | 5 | 5 | 2,345 | 0 |
| `charges` | 37 | 37 | 2,313 | 0 |
| `temporal` | 108 | 108 | 2,242 | 0 |
| `use_transform` | 769 | 769 | 1,581 | 0 |
| `readable_writeable` | 79 | 79 | 2,271 | 10 |
| `fluid` | 64 | 64 | 2,286 | 0 |
| `trade_restrictions` | 697 | 697 | 1,653 | 4 |
| `imbuement` | 52 | 52 | 2,298 | 0 |
| `classification` | 2,350 | 2,334 | 0 | 253 |

## Sources and interpretation

- The retained Fandom current-pages XML export was published on 2026-11-08 and matched the published ETag `890a5121eed999f0818c1797fff8b9c2`. Its archive SHA-256 is `e41194ac50c33538d296d448702429caff8e5537eec673326ce6db49436d5a6c`. Eligibility requires an explicit `itemid` on a non-deprecated main-namespace object infobox. The retained SQLite index independently returned the same in-range ID set. The XML supplies the numeric revision IDs. The live MediaWiki fallback returned HTTP 402. [Fandom archive](https://s3.amazonaws.com/wikia_xml_dumps/t/ti/tibiawiki_pages_current.xml.7z)
- Crystal XML and appearances are pinned at `201189f871d23597b82caf88fd611454a2ddefb8`. Canary XML is pinned at `666a60f6fef803b043cbaf1c7b5fab219da9bfa9`. Donor XML locators provide the path, 1-based line and attribute name. [Crystal items.xml](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data/items/items.xml) · [Canary items.xml](https://github.com/opentibiabr/canary/blob/666a60f6fef803b043cbaf1c7b5fab219da9bfa9/data/items/items.xml)
- Binary locators provide the artifact path, zero-based protobuf object offset, object ID and decoded field. The repo-admitted 15.30 client artifact `content/assets/files/appearances-2dfa943b548472a1ddc7bc5afe97945bc75e14f1f41d74f728f8e622f5dae7e2.dat` was checked after Crystal appearances. [Crystal appearances.dat](https://github.com/zimbadev/crystalserver/blob/201189f871d23597b82caf88fd611454a2ddefb8/data/items/appearances.dat) · [Repository appearance membership](../../../../../imports/official/appearance-membership/README.md)
- Priority applies per fact. Crystal XML and appearance facts precede Canary XML. Wiki fills gaps and supplies conflict alternatives. An equivalent wiki value can corroborate the preferred value. Name comparison folds case and whitespace. Description comparison retains punctuation. A missing flag, blank infobox field or placeholder does not supply a value. Stack limits and runtime defaults are left to lowering.
- Each source entry identifies its normalized value through a group-relative `fact` JSON Pointer. A conflict records the field and its cited alternatives in the group’s `conflict` array. Other facts in the group remain in `value`. A conflict in an array-valued fact uses the semantic member key in its field path.
- When multiple wiki pages cite one ID, the item header prefers a donor-name match, then an infobox listing only that ID, then the lowest archive page ID. All matching pages can supply facts and conflict alternatives. Wiki locators carry their own `curid`, `revid` and `field`.
- The packet groups carry formal Item values where the evidence supports them and observations where lowering needs a separate decision. Examples include an appearance object ID, a fluid source on a placed object, a generic hand slot, and wiki prose naming a transform whose exact target ID is ambiguous. These observations carry their original field locators.

## Skipped IDs

All 2,350 eligible Items are present. Skipped entries below are grouped by the exclusion that applied. Numbers are Tibia item ID suffixes.

| Reason | IDs |
| --- | ---: |
| Existing materializable Items with an archive page | 435 |
| Existing materializable Items without an archive page | 44 |
| Existing non-materializable Items without an archive page | 3,146 |
| IDs without an Oteryn Item record | 92 |

### Existing materializable Items with an archive page

```text
112, 130–131, 136, 138–139, 169, 229, 235–239, 266, 268, 281, 283–285, 348, 399–401, 403, 406, 645,
648, 652, 660–693, 761–763, 774, 779–798, 801–810, 812, 824, 827, 836, 841, 860, 901–902, 919,
940–942, 953, 1781, 2389, 2815–2816, 2820–2824, 2836, 2842, 2848, 2850, 2852–2854, 2856–2857, 2859,
2867, 2871, 2874, 2876, 2881–2882, 2885, 2903, 2905, 2917, 2920, 2933, 2949, 2953, 2955, 2969–2973,
2984, 2989, 2992–2993, 2995, 3003–3004, 3007–3008, 3012, 3014, 3017, 3020, 3026–3039, 3041,
3043–3044, 3046, 3048–3056, 3058–3063, 3066, 3068, 3071–3073, 3076–3079, 3081–3085, 3091–3093,
3097–3098, 3114–3115, 3123, 3147, 3155, 3160, 3205, 3207, 3210, 3213, 3215, 3219, 3249–3250, 3253,
3266–3269, 3271, 3275–3277, 3279–3288, 3292, 3294–3295, 3297–3302, 3305–3307, 3310, 3313–3315,
3317–3320, 3322–3324, 3341, 3349–3361, 3364, 3366–3367, 3369–3370, 3372–3374, 3377, 3379–3381,
3383–3389, 3391–3392, 3409, 3412–3416, 3419–3421, 3424–3425, 3428, 3430, 3433–3434, 3436, 3447–3450,
3456–3457, 3462–3463, 3466, 3469, 3483, 3492, 3506, 3509, 3547–3548, 3551–3552, 3554, 3557–3559,
3563, 3566–3567, 3572, 3574, 3577–3602, 3606–3607, 3659, 3661, 3723–3732, 3734, 3738, 4827, 4831,
4834, 4837, 4840, 4845, 4852, 4871, 5021, 5080, 5096, 5678, 5791, 5801, 5803, 5877–5878, 5880, 5882,
5889–5890, 5896–5897, 5902, 5908, 5910–5912, 5920–5922, 5924, 5926–5927, 5940, 5944–5945, 5947–5949,
5954, 5956, 6096, 6107, 6120, 6125
```

### Existing materializable Items without an archive page

```text
3990, 3994–3996, 4013, 4025–4027, 4041–4042, 4047–4048, 4062–4064, 4089–4091, 4097–4099, 4103–4104,
4128, 4143, 4147, 4160–4165, 5952, 5963–5964, 5973, 5978, 5981, 5984, 5992, 5995, 6011–6013
```

### Existing non-materializable Items without an archive page

```text
101, 105, 108–109, 111, 122, 132, 162–167, 190–191, 194, 196, 203–204, 207–210, 215–219, 221,
223–226, 230, 232, 240–241, 244–245, 248–250, 262, 265, 269–280, 286–292, 295–303, 305, 317–320,
322–323, 370, 372, 385–387, 394, 398, 411–412, 415–417, 420–425, 428, 430–432, 437–450, 452–462,
464, 469, 476, 478–485, 505–512, 520–542, 544–545, 562–592, 600–610, 612–615, 619, 625–628, 638,
640, 656–659, 756–760, 771–773, 778, 835, 838–840, 846–849, 855–856, 859, 861–866, 873, 878,
880–891, 905, 908–911, 918, 920–921, 923–938, 949, 951–952, 955–956, 959–967, 969–970, 979–981,
983–991, 994–1018, 1021–1026, 1028–1048, 1053–1066, 1081–1087, 1090–1098, 1100–1115, 1117–1122,
1129–1196, 1198–1209, 1212–1355, 1373–1402, 1409–1414, 1421–1481, 1486–1511, 1536–1537, 1539–1540,
1542–1549, 1551–1556, 1558–1560, 1563–1564, 1569–1587, 1589–1593, 1597–1618, 1620–1623, 1628–1633,
1638–1641, 1648, 1650–1659, 1668–1673, 1682–1686, 1691–1695, 1700–1702, 1717, 1719, 1721, 1729–1737,
1739–1741, 1743–1754, 1769–1771, 1773–1776, 1783–1790, 1792–1822, 1824–1839, 1843–1883, 1888–1891,
1893–1921, 1926–1929, 1932–1935, 1941–1942, 1951–1957, 1959–1965, 1967, 1979–1982, 1988–1989, 2002,
2021–2024, 2035, 2037–2042, 2049, 2052, 2056, 2058, 2064–2066, 2068–2069, 2071–2073, 2076–2092,
2094–2097, 2119–2120, 2123–2125, 2127, 2153, 2162–2167, 2169–2183, 2187–2198, 2201–2208, 2210–2216,
2218–2233, 2289–2290, 2302–2313, 2322–2343, 2362–2365, 2439, 2461–2462, 2515–2518, 2557, 2572–2580,
2596, 2601, 2612–2615, 2618–2631, 2633–2634, 2636–2637, 2642–2643, 2645–2646, 2648–2649, 2651–2652,
2654–2655, 2657–2658, 2665–2666, 2687, 2689–2692, 2696–2698, 2702–2741, 2745–2752, 2767–2771, 2819,
2886–2891, 2895–2900, 2927, 3086–3090, 3094–3096, 3099–3100, 3134, 3145–3146, 3150–3151, 3154, 3157,
3159, 3162–3163, 3167–3171, 3181, 3183–3187, 3193–3194, 3196, 3199, 3201, 3204, 3221, 3255–3256,
3258–3263, 3493–3496, 3501, 3514, 3623–3624, 3627–3633, 3643–3650, 3654, 3675, 3684, 3701–3722,
3771–3772, 3777–3803, 3808–3869, 3871, 3930–3943, 3946–3974, 3981–3989, 3991–3993, 4001–4009,
4011–4012, 4016–4018, 4020–4023, 4029–4032, 4034–4040, 4043–4046, 4051–4060, 4066–4088, 4092–4096,
4101–4102, 4105–4114, 4116–4123, 4125–4127, 4129–4142, 4144–4146, 4148–4159, 4166–4241, 4244,
4247–4261, 4263–4271, 4273–4276, 4278–4284, 4286–4289, 4291–4315, 4318–4343, 4345–4392, 4394–4427,
4429–4433, 4445–4514, 4517, 4543–4554, 4569–4602, 4604, 4609–4614, 4621–4737, 4747–4772, 4785–4820,
4823–4826, 4849, 4854–4862, 4874–4879, 4881–4904, 4906–4907, 4909–4939, 4942–4960, 4974–4986,
4989–4994, 4996–5013, 5017–5019, 5022–5024, 5031, 5041–5042, 5045, 5047–5054, 5081–5085, 5097–5101,
5106–5110, 5115–5119, 5124–5128, 5133–5154, 5157–5252, 5255–5256, 5260–5263, 5265–5286, 5295–5306,
5308–5313, 5320–5403, 5405–5411, 5419, 5426–5437, 5441–5442, 5450, 5455, 5468–5470, 5485–5494,
5503–5537, 5539–5541, 5543–5547, 5554–5555, 5564–5571, 5573–5580, 5582–5589, 5591–5594, 5597–5612,
5624–5657, 5665–5667, 5676–5677, 5679–5680, 5683–5686, 5688–5691, 5707–5709, 5711–5738, 5743–5744,
5747–5748, 5751–5754, 5762–5770, 5777–5778, 5787–5788, 5798, 5800, 5811, 5814–5851, 5855, 5866–5868,
5931–5936, 5960–5962, 5965–5972, 5974–5977, 5979–5980, 5982–5983, 5985–5991, 5993–5994, 5996–6010,
6014–6085, 6116–6118, 6121–6123, 6127–6130, 6132–6166
```

### IDs without an Oteryn Item record

```text
168, 371, 395, 426–427, 451, 465–468, 471–474, 616–617, 857–858, 879, 912–913, 922, 1099, 1990–1991,
2139, 2141–2143, 2149–2151, 2186, 2217, 2470, 2479, 2543–2556, 2558–2571, 2774, 3610–3612,
4014–4015, 4019, 4028, 4393, 4428, 4615–4620, 4830, 4833, 4873, 4880, 5404, 5742, 5775–5776, 5864,
5923, 5955, 5959
```

## Validation

Each packet was parsed with `python3 -m json.tool`. A scratch check matched every packet key to the base Oteryn Item index and eligible range, checked every wiki page and revision, resolved XML line and binary object locators, verified source coverage for every captured value, and compared the union of all five packets with the eligible set.
