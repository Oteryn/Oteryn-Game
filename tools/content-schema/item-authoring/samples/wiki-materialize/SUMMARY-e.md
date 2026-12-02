# CTGAP-IDATA-E · TibiaWiki Item evidence

Base `2b59f53a31bf25a7de863a20ce16bcc29947fcc9`. The range covers source item IDs
25968 through 35979 inclusive, or 10,012 numeric IDs.

| Oteryn record in the range | With an archive object page | Without an archive object page | Total |
| --- | ---: | ---: | ---: |
| `materializable=false` | 1,823 | 3,674 | 5,497 |
| `materializable=true` | 222 | 4 | 226 |
| All indexed Oteryn records | 2,045 | 3,678 | 5,723 |
| No indexed Oteryn Item key | 31 | 4,258 | 4,289 |

The archive identifies **2,076 distinct object IDs** in the range. The four
packets cover **1,823 eligible items**. The packet sizes are 500, 500, 500
and 323 items in ascending source item ID order.

## Semantics groups

A group counts as filled when it has at least one undisputed value. An item can
contribute to both the filled and conflict columns for the same group. Unsourced
groups are absent from `semantics` and listed in `unsourced_groups`.

| Group | Items with evidence | Filled items | Items with conflicts | Conflicting fields | Unsourced items |
| --- | ---: | ---: | ---: | ---: | ---: |
| `presentation` | 1,823 | 1,823 | 612 | 639 | 0 |
| `physical` | 1,823 | 1,823 | 155 | 156 | 0 |
| `stack` | 649 | 649 | 0 | 0 | 1,174 |
| `container` | 109 | 109 | 8 | 8 | 1,714 |
| `equipment` | 178 | 178 | 14 | 14 | 1,645 |
| `weapon` | 96 | 96 | 5 | 5 | 1,727 |
| `protection` | 36 | 36 | 0 | 0 | 1,787 |
| `skill_modifiers` | 34 | 32 | 10 | 18 | 1,789 |
| `charges` | 26 | 26 | 0 | 0 | 1,797 |
| `temporal` | 84 | 84 | 0 | 0 | 1,739 |
| `use_transform` | 1,417 | 1,417 | 16 | 16 | 406 |
| `readable_writeable` | 16 | 16 | 3 | 3 | 1,807 |
| `fluid` | 2 | 2 | 0 | 0 | 1,821 |
| `trade_restrictions` | 728 | 728 | 28 | 28 | 1,095 |
| `imbuement` | 32 | 32 | 0 | 0 | 1,791 |
| `classification` | 1,806 | 1,805 | 79 | 79 | 17 |

**811 items have 966 conflicting fields.** Each dispute lists the
field and every distinct retained value with its citations in `conflict`.
The disputed leaf is omitted from `value`. Source entries in `source` cite
resolved values by group-relative JSON Pointer. Where an array element is
disputed, its conflict field uses the semantic identifier, such as the damage
type in `/resistances/physical/reduction_percent`. The packets contain partial
group payloads for the lowering lane. Source-only observations such as client
slot codes, conditional trade rules, and target names without unique IDs are
included where the input explicitly supplies them.

## Sources and exceptional joins

- Crystal `zimbadev/crystalserver@201189f871d23597b82caf88fd611454a2ddefb8`
  and Canary `opentibiabr/canary@666a60f6fef803b043cbaf1c7b5fab219da9bfa9`
  supply `data/items/items.xml` and `data/items/appearances.dat`. XML
  citations carry an exact line and field. Appearance citations carry a
  zero-based byte offset to the protobuf object record, object ID, and field.
  Both appearance digests are recorded in the repository’s admitted
  appearance membership catalogue.
- Wiki evidence comes from the 93,392-page Fandom export with latest revision
  timestamp `2026-11-07T23:27:18Z`. The local archive is
  `tibiawiki_pages_current.xml.7z` with SHA-256
  `e41194ac50c33538d296d448702429caff8e5537eec673326ce6db49436d5a6c`.
  Main-namespace, non-deprecated Item and Object infoboxes were joined by
  explicit item IDs. Page IDs and fields came from the SQLite index. Exact
  numeric revision IDs were read from the matching XML export.
- When Crystal and Canary both supply a field, Crystal takes priority. XML
  supplies presentation text ahead of its engine’s appearance. Wiki
  disagreements with the selected donor remain as alternatives. Empty or
  unknown input fields and omitted appearance flags supply no default.
- **Statue of a Werefox** lists `27338, 27339, 27350m 27351` in revision
  `1016508` of page `86392`. Crystal corroborates the four IDs at
  `items.xml:51805` and `items.xml:51811`. The MediaWiki API returned
  HTTP 402 when queried to confirm the malformed token.
- Four IDs have multiple archive pages. Gold Nugget (Immobile) is the
  primary citation for `27488`, with Silver Nugget recorded as a conflicting
  name. For `34270` and `34271`, Crystal appearance records distinguish
  Glowworms from Glowworms (Lit), so the lit page’s light fields apply only
  to `34271`. Grandiose Couch Left is the primary citation for `35959`
  because it lists that exact ID as its sole entry.
- The two Cask target names resolve through archived redirects to IDs
  `33948` and `34078`. The dice’s rolling form `35910` matches the
  five-second Wiki description and Crystal’s timed return to `35909`.

## Exclusions and unresolved targets

- **3,674 non-materializable records** have no qualifying archive object page
  for their exact ID.
- **222 records with archive pages** are already materializable.
  The other 4 materializable records in the range have no qualifying
  archive page.
- **31 archive IDs** have no indexed Oteryn Item key and are ineligible.
  `27672`, `28143`, `33009`, `33010`, `33011`, `33012`, `33013`, `33014`, `33015`, `33016`, `33296`, `33297`, `33298`, `33299`, `33325`, `33326`, `33327`, `33328`, `33329`, `33786`, `33951`, `34000`, `34001`, `34002`, `34003`, `34337`, `34365`, `34366`, `35496`, `35500`, `35501`.
- **0 eligible items skipped.**

Source target references without a matching indexed Oteryn key retain their
donor item IDs in 31 observations. These target IDs are
`23397`, `33458`, `33459`, `33460`, `33461`, `33462`, `33463`, `33464`, `33465`, `33466`, `33549`, `33550`, `33551`, `33552`, `33553`, `33554`, `33555`, `33556`, `33557`, `34277`, `35027`, `35836`.
5 Wiki target observations retain the cited title because the archive
join supplied no unique target ID. One target title has no archived
article, and the MediaWiki API fallback returned HTTP 402. The other pages
list multiple target IDs. The packets preserve the cited titles.
