# Items content-gap audit — 2026-11-30

Baseline `c942431e12ecf46eda1b2dbd79df1d809b09b321`, Tibia 15.30 Global, Crystal `201189f871d23597b82caf88fd611454a2ddefb8` and Canary `47dfd51f45280a59a1d3e50ba7edd573d7234446`.

| Domain | In-scope total | Implemented | REAL | OUT_OF_SCOPE | NO_SOURCE | CODE_BLOCKED |
|---|---:|---:|---:|---:|---:|---:|
| Items | Pending | Pending | Pending | Pending | Pending | Pending |

## REAL and CODE_BLOCKED findings

This is the initial evidence checkpoint. Gameplay dispositions are pending. The authoring census measures conversion and routing. The appearance census measures the client IDs outside the historical XML union. Each needs a runtime cross-check before a row can be counted as a gameplay gap.

## Tools run

- `python3 -B tools/content-census/item_key_references.py` → `item_key_references: PASS {"files": 586, "history_files": 5, "references": 307040}`.
- `python3 -B tools/content-schema/imbuement-authoring/missing_item_proposals.py --check` → `missing Item proposals are stale; run missing_item_proposals.py`. Regenerated to scratch using the same entry point: `python3 -B -c 'from pathlib import Path; import sys; sys.path.insert(0, "tools/content-schema/imbuement-authoring"); import missing_item_proposals as tool; tool.OUTPUT = Path("/tmp/oteryn-items/imbuement-proposals.json"); tool.main()'` → `Active missing Item proposals pass the owning Item validator; canonical content unchanged.`
- From `tools/content-schema/item-authoring`, `python3 -B client_appearance_census.py --crystal-source /tmp/oteryn-items/crystal-base --donor-source /tmp/oteryn-items/crystal-summer --canary-source /tmp/oteryn-items/canary --out /tmp/oteryn-items/client.json` → `{"out": "/tmp/oteryn-items/client.json"}`. `jq -c '{totals,outcome}' /tmp/oteryn-items/client.json` → `{"totals":{"client_appearance_ids":43516,"engine_defined_ids":38796,"undefined_by_range":{"new_15_30":1306,"older":8004},"undefined_ids":9310},"outcome":{"pickupable_candidate":247,"routed":8766,"unclassified":297}}`.
- From the same directory, `python3 -B donor_census.py --donor-source /tmp/oteryn-items/crystal-summer --base-source /tmp/oteryn-items/crystal-base --out /tmp/oteryn-items/donor.json` → `{"totals": {"donor_items_xml_ids": 38568, "base_items_xml_ids": 38157, "new_ids": 412, "new_ids_in_15_30_appearance_range": 244, "new_ids_older_than_15_25": 168}, "out": "/tmp/oteryn-items/donor.json"}`.
- From the same directory, `python3 -B population_census.py --engine crystal --source /tmp/oteryn-items/crystal-base --out /tmp/oteryn-items/population-crystal.json` → `{"outcome": {"blocked": 902, "fully_resolved": 11181, "items": 38157, "not_converted": 4591, "routed_non_item": 21458, "structure_invalid": 25}, "out": "/tmp/oteryn-items/population-crystal.json"}`.
