# CTGAP-QDATA-B reconciliation

Counts cover the 82 assigned quest keys. Each readiness counter counts as one hold. For an aggregate hold, the target lists its interaction IDs or operand references. Line references in those targets are positions from the committed source graph. Each resolution’s source identifies the pinned donor revision and line checked for its value. Multi-callback values carry a source for each callback.

| Hold kind | Resolved | Unresolved |
| --- | ---: | ---: |
| `reported_source_gap` | 51 | 34 |
| `requirement_unknown` | 0 | 7 |
| `claim_item_semantics_missing` | 7 | 0 |
| `claim_source_data_missing` | 2 | 1 |
| `source_kind_log_flag_conflict` | 0 | 0 |
| **Total** | **60** | **42** |

Crystal was checked at `201189f871d23597b82caf88fd611454a2ddefb8` and Canary main at `666a60f6fef803b043cbaf1c7b5fab219da9bfa9`. The live TibiaWiki API returned HTTP 402. The existing pinned wiki fields and retained wiki archive were used to check the fallback evidence.
