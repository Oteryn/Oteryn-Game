# CTGAP-QDATA-C

These 77 quest records reconcile data holds at Oteryn base `2b59f53a31bf25a7de863a20ce16bcc29947fcc9`.
Counts are per original `missing_data` object. The indented rows show the field breakdown for their parent hold kind.

| Hold kind | Resolved | Unresolved |
| --- | ---: | ---: |
| `reported_source_gap` | 47 | 61 |
| ↳ `interactions_with_gaps` | 21 | 24 |
| ↳ `unresolved_items` | 26 | 37 |
| `requirement_unknown` | 1 | 13 |
| ↳ `min_level` | 1 | 10 |
| ↳ `premium` | 0 | 3 |
| `claim_item_semantics_missing` | 7 | 0 |
| `claim_source_data_missing` | 0 | 0 |
| `source_kind_log_flag_conflict` | 0 | 1 |
| **Total** | **55** | **75** |

For aggregate targets, ` | ` separates exact members. An operand suffix of `#rule:N:condition` or `#rule:N:effect` selects the zero-based flattened condition/effect traversal used by `ots_readiness.walk_rules`. The suffixes `#rule:N:quest_stage` and `#rule:N:progress` point to counted track references. `#unresolved:N` selects the original zero-based unresolved entry on an interaction. Coverage holds also list their recorded source paths or requirement fields.

Every resolved aggregate supplies data for all counted members and includes line provenance for each supplied operand or coverage fact.
The donor pins are Crystal `201189f871d23597b82caf88fd611454a2ddefb8` and Canary `666a60f6fef803b043cbaf1c7b5fab219da9bfa9`. The live TibiaWiki MediaWiki API returned HTTP 402.
