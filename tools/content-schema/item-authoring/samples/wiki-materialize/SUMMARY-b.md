# CTGAP-IDATA-B item evidence

| Scope | Count |
|---|---:|
| Numeric IDs in 6167–12132 inclusive | 5,966 |
| Existing `oteryn:item.tibia.iN` definitions in range | 5,682 |
| Existing definitions with `materializable=false` | 5,497 |
| Archive object IDs in range | 2,248 |
| Existing definitions with an archive object page | 2,163 |
| Eligible items packeted | 1,983 |
| Packets | 4 |
| Eligible items skipped | 0 |

## IDs excluded from packets

| Reason | IDs | With archive object page |
|---|---:|---:|
| No matching Oteryn item definition | 284 | 85 |
| Already materializable at the requested base | 185 | 180 |
| Existing non-materializable definition without a qualifying archive page | 3,514 | 0 |

## Packet coverage

| File | Items | First ID | Last ID |
|---|---:|---:|---:|
| [idata-b-000.json](idata-b-000.json) | 500 | 6171 | 7821 |
| [idata-b-001.json](idata-b-001.json) | 500 | 7823 | 9138 |
| [idata-b-002.json](idata-b-002.json) | 500 | 9139 | 10427 |
| [idata-b-003.json](idata-b-003.json) | 483 | 10428 | 12128 |

548 items have 658 conflicting fields in 623 item-group entries. A filled group has at least one uncontested sourced value. An item-group can count in both the filled and conflict columns.

| Semantics group | Filled items | Items with conflicts | Conflicting fields | Conflict-only items |
|---|---:|---:|---:|---:|
| `presentation` | 1,983 | 396 | 428 | 0 |
| `physical` | 1,983 | 24 | 25 | 0 |
| `stack` | 574 | 0 | 0 | 0 |
| `container` | 37 | 1 | 1 | 0 |
| `equipment` | 218 | 9 | 9 | 9 |
| `weapon` | 112 | 21 | 21 | 0 |
| `protection` | 82 | 0 | 0 | 0 |
| `skill_modifiers` | 29 | 0 | 0 | 0 |
| `charges` | 3 | 0 | 0 | 0 |
| `temporal` | 88 | 1 | 1 | 0 |
| `use_transform` | 595 | 0 | 0 | 0 |
| `readable_writeable` | 44 | 2 | 2 | 0 |
| `fluid` | 1 | 0 | 0 | 0 |
| `trade_restrictions` | 766 | 4 | 4 | 0 |
| `imbuement` | 128 | 0 | 0 | 0 |
| `classification` | 1,982 | 165 | 167 | 1 |

## Sources and packet conventions

- Base `2b59f53a31bf25a7de863a20ce16bcc29947fcc9`. Definition membership and the materializable flag come from the Item definition shards. [Item index](../../../../../content/items/index.json)
- The retained November 8, 2026 Fandom current-pages export supplies main-namespace Infobox Object pages with explicit IDs and a status other than deprecated. The SQLite index supplies wikitext and page ID. The same wikitext in the compressed export supplies the exact revision ID. The export matched published ETag `890a5121eed999f0818c1797fff8b9c2`. All matching infoboxes inform semantics. The lowest page ID supplies the packet’s primary `wiki` citation, and per-field citations retain alternate pages.
- Crystal `201189f871d23597b82caf88fd611454a2ddefb8` takes precedence over Canary `47dfd51f45280a59a1d3e50ba7edd573d7234446` for corresponding donor facts. Wiki disagreements with the selected donor, and disagreements across matching Wiki pages, are explicit field conflicts. Case and whitespace differences in strings alone are treated as corroboration.
- Each evidence entry has a JSON pointer relative to the group value. XML sources include the one-based source line and attribute. Appearance sources include the zero-based byte offset of the object’s Protobuf field tag and the decoded field name because `appearances.dat` has no text lines. The committed 15.30 client asset also corroborates appearance IDs. Wiki sources include the page, revision and infobox field.
- Packet values are partial source facts. Missing fields and groups carry no default. Maps for skills, resistances and keyed transforms retain independent field provenance. Source-local IDs and appearance observations remain evidence for lowering. Wiki `imbuements` names recipes that use the item as an astral source. On a shared-ID page the infobox supplies page-level evidence for the listed IDs. Per-ID donor disagreements remain visible as conflicts.
- A group with a `conflict` array lists the candidate values and their sources per field. The group’s `value` contains the uncontested fields. A wholly unsourced group is omitted and its name appears in `unsourced_groups`.

## Excluded ID lists

Each range is inclusive.

<details><summary>Missing Oteryn definition (284)</summary>

6286–6287, 6351, 6554–6555, 6559, 6858–6868, 6938, 7179, 7287–7288, 7313, 7525, 7536, 7765–7766, 7937, 8065, 8217, 8527–8528,
9117, 9130, 9146, 9202, 9245, 9290, 9305, 9426, 9533–9536, 9600, 9612, 9673–9674, 9676–9682, 9962, 10068, 10097,
10188, 10203–10204, 10220, 10615–10674, 10682–10690, 10711–10726, 10728–10743, 10745, 10747, 10749–10769, 10771–10772, 10823–10828, 10843–10845, 10848–10855, 10858–10860, 10862–10863,
10866–10870, 10969–10974, 11062–11066, 11069–11082, 11085, 11101–11113, 11150–11151, 11156, 11158, 11193–11199, 11211–11220, 11821–11822, 12032, 12064, 12072, 12074,
12124–12127

</details>

<details><summary>Already materializable (185)</summary>

6277–6278, 6299, 6392–6393, 6498–6500, 6525, 6527–6529, 6541–6545, 6561, 6569–6570, 6574, 7158–7159, 7183, 7243, 7253, 7290, 7314,
7342–7343, 7364–7365, 7368, 7372–7378, 7380, 7382, 7384–7385, 7389–7390, 7392–7393, 7399–7400, 7402, 7404, 7406, 7415, 7425, 7429–7430,
7434, 7439–7440, 7443, 7528–7532, 7535, 7537–7540, 7642–7643, 7865–7866, 7870, 7873–7874, 7876, 7934–7935, 8010–8017, 8019, 8021, 8073,
8078–8081, 8117, 8177, 8197, 8531–8532, 8747–8748, 8775, 8818, 8822, 8827, 8862–8864, 8895, 9019, 9034, 9041, 9057–9058,
9081, 9106, 9172, 9237–9241, 9247–9249, 9252, 9255, 9302, 9388–9389, 9604, 9606, 9635, 9647, 9685, 10009, 10183,
10189, 10196, 10198–10199, 10217, 10219, 10289, 10326, 10329, 10420, 10453, 11328, 11344, 11364, 11367–11371, 11450, 11452,
11457, 11459–11462, 11465, 11472–11473, 11478–11479, 11603, 11605, 11607, 11609, 11615, 11681–11683, 11686–11687, 11689, 11695, 11699–11701

</details>

<details><summary>Non-materializable without a qualifying archive page (3,514)</summary>

6167–6170, 6172–6200, 6209–6214, 6225–6257, 6266–6269, 6274–6275, 6288–6289, 6300–6350, 6352–6354, 6363–6366, 6385, 6389, 6394–6406, 6412–6431, 6433–6434, 6443,
6448–6450, 6453–6460, 6462, 6464–6469, 6471, 6473–6484, 6486–6487, 6492, 6495, 6512–6521, 6532, 6552, 6556–6557, 6560, 6562–6565, 6609–6682,
6687–6711, 6715–6719, 6721–6749, 6757–6803, 6810–6842, 6844–6849, 6851–6852, 6854–6857, 6869–6887, 6889–6895, 6900–6904, 6909–6914, 6917–6937, 6939–6965, 6968–6969, 6973,
6978–6983, 6993–7019, 7024, 7029–7037, 7042–7046, 7051–7057, 7060–7105, 7107, 7109–7120, 7143–7157, 7176–7177, 7180–7181, 7185–7188, 7190–7214, 7236–7237, 7256–7258,
7260, 7262–7272, 7282–7285, 7291–7312, 7316–7341, 7344–7362, 7369–7371, 7465–7475, 7477, 7493–7498, 7503–7514, 7517–7521, 7523–7524, 7526, 7534, 7550–7555,
7557, 7559–7562, 7564–7567, 7570–7587, 7592, 7594, 7602–7628, 7630–7641, 7645–7707, 7709–7720, 7729–7744, 7746–7751, 7753, 7755–7764, 7767–7771, 7777–7784,
7787, 7789–7797, 7799–7803, 7805–7808, 7810–7812, 7816, 7818–7820, 7822, 7824–7839, 7841, 7845, 7850–7855, 7867–7869, 7872, 7875, 7877–7878,
7880–7881, 7883–7885, 7887–7888, 7891, 7893–7895, 7900–7911, 7925–7931, 7938, 7941, 7950, 7959, 7961, 7963–7990, 7994–8005, 8033–8036, 8066–8071,
8085–8089, 8105–8116, 8118–8142, 8144–8145, 8158–8173, 8181–8190, 8201–8216, 8218–8224, 8226–8258, 8263–8274, 8277–8282, 8287–8307, 8317–8322, 8324, 8326, 8328–8335,
8347–8360, 8369–8377, 8379–8388, 8391–8396, 8398–8401, 8403–8410, 8415–8416, 8419–8432, 8435–8452, 8454–8471, 8473–8477, 8480–8498, 8501–8502, 8507–8519, 8521–8522, 8533–8543,
8550, 8553–8559, 8561–8568, 8571–8573, 8575–8579, 8588, 8592, 8595, 8607–8614, 8616–8617, 8621–8645, 8650–8655, 8657–8662, 8665, 8667, 8670–8679,
8684–8715, 8721–8726, 8729–8736, 8738, 8740–8744, 8753–8757, 8765–8771, 8776, 8793–8810, 8812–8817, 8821, 8823–8825, 8831, 8837–8852, 8856–8859, 8866–8869,
8878–8890, 8909–8922, 8932, 8953–8969, 8983, 8986, 8992–8993, 8999–9012, 9021–9026, 9029–9033, 9036–9038, 9044, 9047–9052, 9089–9092, 9094–9096, 9100–9102,
9105, 9108, 9110–9111, 9118–9126, 9132, 9141, 9158–9162, 9164–9166, 9169, 9174–9176, 9192–9195, 9198–9200, 9203, 9225–9231, 9242–9244, 9246,
9250, 9253–9254, 9256–9269, 9272–9278, 9280, 9282–9289, 9291, 9293–9295, 9309–9335, 9337–9360, 9369–9371, 9402–9424, 9427, 9430–9431, 9433, 9435,
9439, 9450–9451, 9454–9460, 9481–9511, 9516–9518, 9532, 9539–9555, 9560–9564, 9569–9570, 9575–9584, 9587–9589, 9591–9592, 9607–9610, 9620–9624, 9628–9630, 9669–9672,
9675, 9687, 9695, 9708–9773, 9781–9784, 9788–9801, 9805–9808, 9813, 9815, 9820–9823, 9827–9838, 9841–9842, 9844–9845, 9848–9860, 9867–9869, 9877–9880,
9893, 9895, 9897–9898, 9901–9910, 9912–9951, 9953–9958, 9963–9986, 9988–9994, 10000–10008, 10010, 10012–10024, 10033–10053, 10058–10067, 10069–10081, 10086–10096, 10098–10110,
10114–10144, 10147–10158, 10161–10180, 10185–10187, 10190–10195, 10197, 10205–10206, 10221–10226, 10236, 10245–10246, 10248–10271, 10284–10285, 10322, 10330–10337, 10348–10383, 10393–10396,
10399–10403, 10430–10437, 10440–10443, 10445–10448, 10458–10461, 10478–10490, 10492–10493, 10495–10533, 10535–10547, 10549–10553, 10578–10589, 10591, 10593–10604, 10606–10614, 10706, 10744,
10746, 10770, 10773–10796, 10802–10816, 10819–10822, 10829–10836, 10846–10847, 10857, 10861, 10864, 10871–10880, 10882–10958, 10975–10976, 10980–10985, 11003–11009, 11014–11015,
11027–11037, 11039–11047, 11049, 11051, 11057–11061, 11067–11068, 11083–11084, 11087–11088, 11090–11093, 11095–11100, 11114–11149, 11152–11155, 11157, 11159–11181, 11186–11192, 11200–11210,
11221–11234, 11237–11238, 11241–11247, 11256–11277, 11282–11310, 11316–11317, 11319–11327, 11335–11338, 11340, 11342–11343, 11346, 11348–11361, 11363, 11365–11366, 11373–11391, 11394–11425,
11427–11442, 11494–11501, 11506–11509, 11540, 11555–11583, 11589–11602, 11653–11656, 11662–11665, 11667–11670, 11675–11678, 11696–11697, 11704, 11706, 11709–11710, 11719–11796, 11815–11818,
11823–11828, 11831–11966, 11969–11981, 11983–12000, 12007, 12012–12013, 12033–12038, 12054–12055, 12058–12063, 12065–12071, 12073, 12075–12076, 12078–12084, 12129–12132

</details>
