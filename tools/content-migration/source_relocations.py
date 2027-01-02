"""Pinned sources that a reviewed structural change moved or rewrote after pinning.

A qualification record pins each source by repository path and sha256 as it was
reviewed. Generated content embeds those records, so they stay byte-identical when a
later structural change moves or rewrites a pinned source. This ledger names each such
transition once: the pinned path and digest, and the exact current path and digest.

A pin resolves through an entry only when it matches the recorded pinned digest and
the current file matches the recorded current digest exactly. Any further edit to a
relocated source therefore fails closed until that edit is reviewed and recorded here.
Receipts that also require the original byte count can use an exact frozen copy.
"""

from __future__ import annotations

import gzip
import hashlib
import json
import re
from pathlib import Path

# Successor8 receipts check both the original digest and byte count.
# Preserve the exact reviewed packets alongside the live promotion.
FROZEN_COMPRESSED_SOURCES = {
    (
        "docs/agents/evidence/OTV2-20260930-item-stats-promotion-v2.json",
        "1ac9e905907e5a9a60f9de7d7bbf25486435473568e310bad465b20a9e21cef9",
    ): "tools/content-migration/historical-item-stats-promotion-v2-successor8-v20.json.gz",
    (
        "tools/content-schema/item-authoring/lower_wiki_stats_packet.py",
        "d5b5bb64f372710ea74b49282816b8ea8ed1e151599b7c36ee52f65fe8cb2148",
    ): "tools/content-migration/historical-lower-wiki-stats-packet.py.gz",
    (
        "docs/agents/evidence/OTV2-20260930-item-stats-promotion-v2.json",
        "f7e73f663dcafae8d757300cd324d7b1f3f1691b0dbc2b11b068f7f861b92684",
    ): "tools/content-migration/historical-item-stats-promotion-v2.json.gz",
    (
        "docs/agents/evidence/OTV2-20260930-item-stats-promotion-v2.json",
        "5ef32cfa01e7a319e4ef056592df1aa66e7fbff30b6d86604f5354316436aa3d",
    ): "tools/content-migration/historical-item-stats-promotion-v2-successor8-v17.json.gz",
    # The v28 receipt's packet, before content train 3 refreshed the live promotion.
    (
        "docs/agents/evidence/OTV2-20260930-item-stats-promotion-v2.json",
        "6a6d5b59f5757a5ff73b2587c8968f7fb559ccb23a4e8e4a60d081b85b8fa020",
    ): "tools/content-migration/historical-item-stats-promotion-v2-successor8-v28.json.gz",
    # The v32 receipt's packet, before eight soul cores with corrected names joined it.
    (
        "docs/agents/evidence/OTV2-20261003-item-market-true-promotion-v2.json",
        "9a964ab1f168b88d31dc4f2cb6de09f3b5b70dffdee6c7d560b6e67ce6507fd3",
    ): "tools/content-migration/historical-item-market-true-promotion-v2-successor8-v32.json.gz",
}

# The reviewed spawn map revisions preserve the bound quest placements.
QUEST_PLAN_PLACEMENT_RELOCATIONS = {
    # Quest route terrain adds two verified appearances to the world-owner inputs.
    ("crates/gameplay/content-promotion/src/content/item_name_promotion.rs", "54b5c4aa4853ce63a7bc630d68673b07ea612db835901967dd3cc2878aa2028d"): (
        "crates/gameplay/content-promotion/src/content/item_name_promotion.rs",
        "01515f6eb783b5cf8e841e542b51162c6041a565263a8696a543f4945ef867cc",
    ),
    # Quest route terrain adds two verified appearances to the world-owner inputs.
    ("docs/agents/evidence/OTV2-20261002-item-name-promotion-v1.json", "f56f68dfa8a2cf529f63224b8db62b58a7f47ab47eea017b7637742a2ecc4d47"): (
        "docs/agents/evidence/OTV2-20261002-item-name-promotion-v1.json",
        "e0e369283abeb8565a79b4b9117612a86499dcef62b29bcdc149b4034a26d059",
    ),
    # Quest route terrain adds two verified appearances to the world-owner inputs.
    ("docs/agents/evidence/OTV2-20260930-item-stats-promotion-v2.json", "f1acb4a7e5cca952cbe8c3ec8c453da8f3f310c2d6b7cedb3b89df54607a6b62"): (
        "docs/agents/evidence/OTV2-20260930-item-stats-promotion-v2.json",
        "1817b970598e7cd90e4bdc2fdd29e41ba28ed5db6f325c926d2e6b902f37bb8f",
    ),
    (
        "content/world/placements/region-z07-x130-y127.b3",
        "dda5c6165990fc024b707fc6dcaca826b830a2d2b083ce98d19d0df470d3e127",
    ): (
        "content/world/placements/region-z07-x130-y127.b3",
        "b56bb3d6843ff73501174ded54acf8db9811fb25aa3eec672b9afb9cf99cf204",
    ),
    (
        "content/world/placements/region-z08-x128-y128.b3",
        "bd808a71a6bdd1284444209c02b3991b5e315ff2cccb2cc72f434c1061f3c004",
    ): (
        "content/world/placements/region-z08-x128-y128.b3",
        "87a420f93d73e369d11fb1af422923fabda2339e4b19e8f001abee6f30568100",
    ),
    (
        "content/world/placements/region-z09-x130-y125.b3",
        "2a259538a67532773231f989e72cca0bd84424524c39679e56b8c181e91216d9",
    ): (
        "content/world/placements/region-z09-x130-y125.b3",
        "f5826bfe8cf7570742f2cf5f163fe9c4d1d1b98eaccb6bde820b8df63cbaa892",
    ),
    (
        "content/world/placements/region-z11-x129-y126.b3",
        "25000632406f556ca125613aa69a3ed52a6ddca472e4874c2c4b6f1761dd5f94",
    ): (
        "content/world/placements/region-z11-x129-y126.b3",
        "a5082a910d037643686a9a64152e1df1aea778c80b3764e48ba40393ae0b9e74",
    ),
}

# (pinned path, pinned sha256) -> (current path, current sha256)
RELOCATIONS = {
    **QUEST_PLAN_PLACEMENT_RELOCATIONS,
    # The name corrections qualify eight more soul cores; only the closed count changes.
    (
        "tools/content-schema/item-authoring/lower_client_market_packet.py",
        "f00fa5306f1bcf7c84d0f316a325410dee7b8340f26563e8c789c6255564a9b2",
    ): (
        "tools/content-schema/item-authoring/lower_client_market_packet.py",
        "97e2654cb91dec8752db112d9d9d4649eab54a310d010085dc9288e08df97cef",
    ),
    # S2 port D: the Crystal placed ground changes only world-owner fingerprints.
    ("docs/agents/evidence/OTV2-20261002-item-name-promotion-v1.json", "1998d7e3fc88697182a9f813de4152ebb3271da486b8066de9790b4c0787e09f"): (
        "docs/agents/evidence/OTV2-20261002-item-name-promotion-v1.json",
        "e0e369283abeb8565a79b4b9117612a86499dcef62b29bcdc149b4034a26d059",
    ),
    # S2 port D: the Crystal placed ground changes only world-owner fingerprints.
    ("crates/gameplay/content-promotion/src/content/item_name_promotion.rs", "6785e2324fe2b3024eb8f31fa5e87a8254958bf808e1a3f20bb99a8fe97c8739"): (
        "crates/gameplay/content-promotion/src/content/item_name_promotion.rs",
        "01515f6eb783b5cf8e841e542b51162c6041a565263a8696a543f4945ef867cc",
    ),
    # S2 port D admits the Crystal placed ground (terrain-09000-09471).
    ("content/world/terrain/index.json", "68313d81cdc405cfd181cc032f5d71f6d7f9716114c8374ed5f0e3dcebb72592"): (
        "content/world/terrain/index.json",
        "417c2644be41b28d5cc522dfff908d008c9e9c3a6c81cbcb368f9ee9a44788e3",
    ),
    # S2 port D admits the Crystal placed ground (terrain-09000-09471).
    ("tools/content-schema/item-authoring/historical_world_owner_context.py", "b33443ebfa8b444f7e27c112c682aee410d4cc2be82d5bfe7fdf5daf4b89aba4"): (
        "tools/content-schema/item-authoring/historical_world_owner_context.py",
        "941feaa66a74a6cd702a3f0c8208b1038e0914b24c86f268a8c16d1c339d01c6",
    ),
    # The spawn index grew on staging (#3775, #3776, #3778, #3784) and the regenerated
    # quest plans now cite it directly, so it is no longer a plan-citation
    # relocation; the earlier pin still resolves to the current index. The q115
    # train 2 merge of staging ccf78b095d (#4081) regenerates it with both sides' rows, and
    # the Global NPC placements of train D (#4114) regenerate it again.
    (
        "content/world/placements/index.json",
        "86d294671104ff928bc6070e4fab19b68c2f1598fbddbf9e0496ee37eee33197",
    ): (
        "content/world/placements/index.json",
        "dcff89a9d766f33139dae986005ff5254750b8e92145a65669cfbe0aede4394f",
    ),
    # Train 5 admits the exact appearance-only Cradle arena ground witness.
    (
        "tools/content-schema/item-authoring/historical_world_owner_context.py",
        "47637a700c90f2bbf5281c16c6a132464fdd2509c28b1c0a8a3e16b1dcf015e5",
    ): (
        "tools/content-schema/item-authoring/historical_world_owner_context.py",
        "941feaa66a74a6cd702a3f0c8208b1038e0914b24c86f268a8c16d1c339d01c6",
    ),
    ("content/world/terrain/index.json", "ed09ebad4cc01befd26a774364fe4eab811de24b395f30c3913a6009eb5778a4"): (
        "content/world/terrain/index.json",
        "417c2644be41b28d5cc522dfff908d008c9e9c3a6c81cbcb368f9ee9a44788e3",
    ),
    # Train 7c's Bear Cave replay helper now also verifies main's traversal shard.
    (
        "tools/content-schema/item-authoring/historical_world_owner_context.py",
        "d8e971242c7d7a973d5f66e15879801017da041a291eced360e33d42f0355344",
    ): (
        "tools/content-schema/item-authoring/historical_world_owner_context.py",
        "941feaa66a74a6cd702a3f0c8208b1038e0914b24c86f268a8c16d1c339d01c6",
    ),
    # Crystal traversal adds exact qualified map-only scenery to these indexes.
    ("content/world/objects/index.json", "1a7e2a2a99b2dd5b59cb52970928e58d46296884c3fa519319da905d4b62bb30"): (
        "content/world/objects/index.json",
        "8b3906c09572dcd116e6d1c62c2bd6e2b38b001f7ae0bc3838ee70dbf01150ba",
    ),
    ("content/world/terrain/index.json", "a70c44e3dcd9c09d5bcc9bae6079cfc391e4a56f659ff8ec10123da89aa7401b"): (
        "content/world/terrain/index.json",
        "417c2644be41b28d5cc522dfff908d008c9e9c3a6c81cbcb368f9ee9a44788e3",
    ),
    ('tools/content-schema/item-authoring/historical_world_owner_context.py', "9da46301c8805ae2a1db85de498172383cc8e177ee3de78898c2319f0c4d1898"): (
        'tools/content-schema/item-authoring/historical_world_owner_context.py',
        "941feaa66a74a6cd702a3f0c8208b1038e0914b24c86f268a8c16d1c339d01c6",
    ),
    (
        "content/world/terrain/index.json",
        "ce986ca83b92f5ea2b7aeaa5bdc75b591cb28d63ab1a93dce0077215ce90979f",
    ): (
        "content/world/terrain/index.json",
        "417c2644be41b28d5cc522dfff908d008c9e9c3a6c81cbcb368f9ee9a44788e3",
    ),
    (
        "tools/content-schema/item-authoring/historical_world_owner_context.py",
        "bb5e66f244a6a512baf9044e7accca7e4c74dfc642debc5d2ab28ea224cf0262",
    ): (
        "tools/content-schema/item-authoring/historical_world_owner_context.py",
        "941feaa66a74a6cd702a3f0c8208b1038e0914b24c86f268a8c16d1c339d01c6",
    ),
    (
        "tools/content-schema/item-authoring/historical_world_owner_context.py",
        "96b24f0cbedb168d73aeca26644536693d97b7fe2d2f49ecbd150bdfd4f3037b",
    ): (
        "tools/content-schema/item-authoring/historical_world_owner_context.py",
        "941feaa66a74a6cd702a3f0c8208b1038e0914b24c86f268a8c16d1c339d01c6",
    ),
    # The source-qualified Anomaly ground retains its pre-existing Item route;
    # the complete terrain row otherwise remains byte-identical.
    (
        "content/world/terrain/terrain-05500-05999.json",
        "7ba587fc470273980e0a75f0d597a13543b827d39e7f948ec469d1473a40d6c9",
    ): (
        "content/world/terrain/terrain-05500-05999.json",
        "08e0c9e30efbdfb15637e43cda5f5e20b5e862035e459a6f9b25436cdedf142b",
    ),
    # Exact QMECH owner-input transitions preserve closed Item rows. The helper
    # aliases below cover their reviewed formatting/import cleanup.
    (
        "content/world/terrain/index.json",
        "704991a60238795986358b6d2bcb7ac25f2172a04723b541e3f959a50eb9d768",
    ): (
        "content/world/terrain/index.json",
        "417c2644be41b28d5cc522dfff908d008c9e9c3a6c81cbcb368f9ee9a44788e3",
    ),
    (
        "content/world/terrain/terrain-05500-05999.json",
        "c5081d0589d6e65a40baf89178c4e29f81089147d463d168474ac286d546a66a",
    ): (
        "content/world/terrain/terrain-05500-05999.json",
        "08e0c9e30efbdfb15637e43cda5f5e20b5e862035e459a6f9b25436cdedf142b",
    ),
    (
        "tools/content-schema/item-authoring/historical_world_owner_context.py",
        "db9150a3639c4d6bcd596c040b7d2ad39047fbc3f51c925761bebfbb6def26fd",
    ): (
        "tools/content-schema/item-authoring/historical_world_owner_context.py",
        "941feaa66a74a6cd702a3f0c8208b1038e0914b24c86f268a8c16d1c339d01c6",
    ),
    (
        "tools/content-schema/item-authoring/lower_wiki_stack_default_packet.py",
        "3f6a78aece8db60a19f0114c4ed9998c28c4330cc598319936e3eb0446740182",
    ): (
        "tools/content-schema/item-authoring/lower_wiki_stack_default_packet.py",
        "ebfe6d0f0f1a141f5b3cf3a3606edba091845c0913acc570953fa29d46f55fde",
    ),
    # Frozen stack replay and its test cover the Global client re-key.
    (
        "tools/content-schema/item-authoring/check_stack_default_historical_context.py",
        "d0b52da99de9ffff5ab0804ac13f293cc77f9d654b9291a59f56119f47d21575",
    ): (
        "tools/content-schema/item-authoring/check_stack_default_historical_context.py",
        "6d31de03aa82eb49dc93f037e4b172cdd350d6a663bc8eedabe0bb556bcd818d",
    ),
    (
        "tools/content-schema/item-authoring/test_stack_default_historical_context.py",
        "bf74e7cb74521fa6ed7e506dba9d32a1c552c09a670de62cbe152df79d18d14b",
    ): (
        "tools/content-schema/item-authoring/test_stack_default_historical_context.py",
        "f9348a6316688031ba2f84593c2049ced382af723296c1be62964f9f18d4376c",
    ),
    # ITEMGLOB3 supersedes only the Wiki modifier rows for i47376 and i49872.
    # Neither Item belongs to the closed stack or elemental-magic cohorts.
    # The merged World refresh changes only the packet's map-owner digests.
    (
        "docs/agents/evidence/OTV2-20260930-item-stats-promotion-v2.json",
        "82cd7cc71421911cfb85f0fac5375bf9a225706793dd5debca91b147b91215ba",
    ): (
        "docs/agents/evidence/OTV2-20260930-item-stats-promotion-v2.json",
        "1817b970598e7cd90e4bdc2fdd29e41ba28ed5db6f325c926d2e6b902f37bb8f",
    ),
    (
        "docs/agents/evidence/OTV2-20260930-item-stats-promotion-v2.json",
        "f7e73f663dcafae8d757300cd324d7b1f3f1691b0dbc2b11b068f7f861b92684",
    ): (
        "docs/agents/evidence/OTV2-20260930-item-stats-promotion-v2.json",
        "1817b970598e7cd90e4bdc2fdd29e41ba28ed5db6f325c926d2e6b902f37bb8f",
    ),
    # Numeric17 reuses the Mantra/Bond compiler's source readers. Their behavior
    # is unchanged by the exact Global overlay check on live Mantra/Bond rows.
    # Content train 7a pins the v11 Mantra/Bond qualification proof and its digest.
    (
        "tools/content-schema/item-authoring/lower_mantra_bond_modifier_packet.py",
        "70b2a00b1fd6512a7ec02b6f0b6ecc4548a29d06bd093a93df607626df05cbea",
    ): (
        "tools/content-schema/item-authoring/lower_mantra_bond_modifier_packet.py",
        "66a571ee5d9d4cf96e661b5e95429c9f2624b49d3c0b1b04d1c896c89883be48",
    ),
    # The closed139 name packet changes only terrain fingerprints. Its Rust
    # consumer changes only that packet's digest; qualification and rows are exact.
    # The q115 train 2 merge of staging ccf78b095d (#4081) changes only its
    # world-owner fingerprints again (WorldObject and Terrain indexes plus the
    # objects-13115..13141 and terrain-08887/08889 owner files); rows are exact.
    (
        "docs/agents/evidence/OTV2-20261002-item-name-promotion-v1.json",
        "a3c59faa4b6ccab7e0b4029004c0a1bbe22a8e246c6029ae479d63029972d0f9",
    ): (
        "docs/agents/evidence/OTV2-20261002-item-name-promotion-v1.json",
        "e0e369283abeb8565a79b4b9117612a86499dcef62b29bcdc149b4034a26d059",
    ),
    (
        "crates/gameplay/content/src/content/item_name_promotion.rs",
        "36b822f96bab04e4ac6566a5742ee29f8616d6c283fb67e92f1528ee8e8eee0d",
    ): (
        "crates/gameplay/content-promotion/src/content/item_name_promotion.rs",
        "01515f6eb783b5cf8e841e542b51162c6041a565263a8696a543f4945ef867cc",
    ),
    (
        "crates/gameplay/content-promotion/src/content/item_name_promotion.rs",
        "36b822f96bab04e4ac6566a5742ee29f8616d6c283fb67e92f1528ee8e8eee0d",
    ): (
        "crates/gameplay/content-promotion/src/content/item_name_promotion.rs",
        "01515f6eb783b5cf8e841e542b51162c6041a565263a8696a543f4945ef867cc",
    ),
    # QMINT3's tree-first reference view changes only the Forge289 compiler and
    # mapper fingerprints. All454 binding rows and289 literal promotions are
    # byte-equivalent; the consumer still rebuilds and checks their whole scope.
    # QMECH formatting updates only those same compiler and mapper fingerprints.
    (
        "docs/agents/evidence/OTV2-20261002-item-forge289-promotion-v1.json",
        "a85c850e31342f8466c4f7a7d5165425a51468bb56aaea01fd0b995592185f57",
    ): (
        "docs/agents/evidence/OTV2-20261002-item-forge289-promotion-v1.json",
        "69bf44d0e7aea723e634f2fba199bdd39b2e5c80a3a64a3d74597d68aafe95aa",
    ),
    # RewardClaim validator gains the bounded multi-item form; Item qualifiers stay unchanged.
    # Native Item profiles may omit classification capabilities that decode as Unknown.
    (
        "crates/gameplay/content/src/content/reference_playable.rs",
        "f090002566f663b57fae0d37ab0a35e4db1117d8871d8aa021488ad8b90261c2",
    ): (
        "crates/gameplay/content/src/content/reference_playable.rs",
        "b3679f5c39bf3ba56efbd3dd9c1f2bfd85d3b0dbcdd0a0309fd17067ebd2820a",
    ),
    # QMINT3: exact merged geometry footprints and compatibility-only producer
    # changes. Frozen record scopes and current ownership checks remain enforced.
    # QMECH restores source-qualified activity i23049 and composes owner notes
    # deterministically. The helper aliases retain their reviewed compatibility
    # changes; the terrain shard also resolves through its qualified source pin.
    (
        "content/world/objects/index.json",
        "1e2f278f385c502dcd59e6859fab3bb096f71d6c3f327b1b2e56e85f85e1b431",
    ): (
        "content/world/objects/index.json",
        "8b3906c09572dcd116e6d1c62c2bd6e2b38b001f7ae0bc3838ee70dbf01150ba",
    ),
    (
        "content/world/objects/index.json",
        "a0dbd7f2c0c0b09b5457b189128c7cbd7dd2a4553e2a3c00063092372c3b65d7",
    ): (
        "content/world/objects/index.json",
        "8b3906c09572dcd116e6d1c62c2bd6e2b38b001f7ae0bc3838ee70dbf01150ba",
    ),
    (
        "content/world/objects/index.json",
        "f23cb0a1a89c20e9957834fe63e1e8a01531cbba6ecb76a1e0ffde5c90a6b7cc",
    ): (
        "content/world/objects/index.json",
        "8b3906c09572dcd116e6d1c62c2bd6e2b38b001f7ae0bc3838ee70dbf01150ba",
    ),
    (
        "content/world/terrain/index.json",
        "0549b3567749436b9e6f91f79751d32d9ea4431fe6b1be7505566d50b797e27d",
    ): (
        "content/world/terrain/index.json",
        "417c2644be41b28d5cc522dfff908d008c9e9c3a6c81cbcb368f9ee9a44788e3",
    ),
    (
        "content/world/terrain/index.json",
        "22cb600cca441ac68526501c8e3576ec9c1dd07f77b276db470c70b996028fec",
    ): (
        "content/world/terrain/index.json",
        "417c2644be41b28d5cc522dfff908d008c9e9c3a6c81cbcb368f9ee9a44788e3",
    ),
    (
        "content/world/terrain/index.json",
        "360e65beb939450179cb6c99b5c19a0e2842051fd9c3beaf21e6366b9c9245a4",
    ): (
        "content/world/terrain/index.json",
        "417c2644be41b28d5cc522dfff908d008c9e9c3a6c81cbcb368f9ee9a44788e3",
    ),
    (
        "content/world/terrain/index.json",
        "89ae879da01b6a81e1e6a1c6a06b2632a2678066e0eb71404a5a7882bd516c44",
    ): (
        "content/world/terrain/index.json",
        "417c2644be41b28d5cc522dfff908d008c9e9c3a6c81cbcb368f9ee9a44788e3",
    ),
    (
        "content/world/terrain/index.json",
        "abffe2dd83dfec1ce1afd657bd0fcaae3760a10a509f8e1034e35834a714ba79",
    ): (
        "content/world/terrain/index.json",
        "417c2644be41b28d5cc522dfff908d008c9e9c3a6c81cbcb368f9ee9a44788e3",
    ),
    (
        "content/world/terrain/index.json",
        "baf9f79b334c9478895ae824c67aad32e06eb4e7b09435570389dd64ad455836",
    ): (
        "content/world/terrain/index.json",
        "417c2644be41b28d5cc522dfff908d008c9e9c3a6c81cbcb368f9ee9a44788e3",
    ),
    (
        "content/world/terrain/terrain-08614-08668.json",
        "dfd54e670a7de3eb8b5a444df9c8efc15faf8ddafadab761347338d80141f820",
    ): (
        "content/world/terrain/terrain-08614-08668.json",
        "0c35e7cc19b8d799b9f33cccb0f989986f13e19006f379a28b110df76f50efe5",
    ),
    (
        "tools/content-schema/item-authoring/historical_world_owner_context.py",
        "00878d28eb56c84f57734956505f60eb1fe7d248b7d1002c19209172a5125cfd",
    ): (
        "tools/content-schema/item-authoring/historical_world_owner_context.py",
        "941feaa66a74a6cd702a3f0c8208b1038e0914b24c86f268a8c16d1c339d01c6",
    ),
    (
        "tools/content-schema/item-authoring/historical_world_owner_context.py",
        "8e41e838db44b527e4a243d4be1dc5245fe74def7145d9a68cdfc1436d609d5c",
    ): (
        "tools/content-schema/item-authoring/historical_world_owner_context.py",
        "941feaa66a74a6cd702a3f0c8208b1038e0914b24c86f268a8c16d1c339d01c6",
    ),
    (
        "tools/content-schema/item-authoring/historical_world_owner_context.py",
        "ae1a4f2c09345efbda4293eee96a93f9054bb33e40f658ab483b8b0c88027477",
    ): (
        "tools/content-schema/item-authoring/historical_world_owner_context.py",
        "941feaa66a74a6cd702a3f0c8208b1038e0914b24c86f268a8c16d1c339d01c6",
    ),
    (
        "tools/content-schema/item-authoring/lower_wiki_stack_default_packet.py",
        "5969b009ed326991e6db310b3e3c48640ae5a5ac361c9c34f5619740bff8ce2e",
    ): (
        "tools/content-schema/item-authoring/lower_wiki_stack_default_packet.py",
        "ebfe6d0f0f1a141f5b3cf3a3606edba091845c0913acc570953fa29d46f55fde",
    ),
    # M57 adds only owner-approved Cake bridge Item48227. The identity generator
    # reproduces every predecessor binding byte after removing that exact row.
    (
        "imports/crystalserver/bindings/items.json",
        "1d19709c28a649d8a9f32bf53e5bf43ad847d7901d6c6254833f456154d2de5a",
    ): (
        "imports/crystalserver/bindings/items.json",
        "6e2952b3017d8f5e5ab952216387075238bd37e7f1aba5bdc501cdcf43b90b66",
    ),
    # QMINT3 offline re-key: 10 newly admitted Item IDs gained canonical keys.
    # All 13,826 observations are byte-equivalent by item_id; no source facts changed.
    (
        "imports/tibiawiki/facts/items-stats.json",
        "24e3e57fddc6c14f00aa5c4976e91117d31bc2102bd3835b3d7891d9e41fbeae",
    ): (
        "imports/tibiawiki/facts/items-stats.json",
        "04588211ffe26bff874479cdc51463d45afbdbe02f42b6068a3c6d8b038ea134",
    ),
    # q115 train 2 (Crystal 201189f8): the WorldObject index gains the COOK, Marapur
    # quest and Kusuma owner notes; the helper gains the exact quest-ground Terrain
    # witness; the scoped spawn ground step adds the Recifar and Mimar donor-ground
    # captures and keeps the standalone byte accounting. Earlier grounds, records and
    # witnesses are unchanged; consumers still rebuild and check their whole scope.
    (
        "content/world/objects/index.json",
        "6520f27a874811fc407265e1393104fbc12031e6a31d6a70baa97021562b06d9",
    ): (
        "content/world/objects/index.json",
        "8b3906c09572dcd116e6d1c62c2bd6e2b38b001f7ae0bc3838ee70dbf01150ba",
    ),
    (
        "tools/content-schema/item-authoring/historical_world_owner_context.py",
        "6f4c06a940fc70986d4937020da152c4f86dcc0be026088136e51efb55fa7f1b",
    ): (
        "tools/content-schema/item-authoring/historical_world_owner_context.py",
        "941feaa66a74a6cd702a3f0c8208b1038e0914b24c86f268a8c16d1c339d01c6",
    ),
    (
        "tools/content-schema/world-authoring/scoped_spawn_ground.py",
        "10e400b571b9a7cdd25abd27d63729420bbc964097ce4a6ef8856abbe0c88d9c",
    ): (
        "tools/content-schema/world-authoring/scoped_spawn_ground.py",
        "9557d41b07f82b626c7ad514c0e7e792b0823687327ff525814d6cf1528cbf58",
    ),
    # ADR-0019 stage 1 carve: the Item identity module moved into the gameplay content
    # crate. Only its two include_bytes! prefixes gained one `../`; the explicit
    # APPEARANCE_ONLY_ITEM_IDS cohort the pins guard is unchanged. DUP-GUARD-1 later
    # moved its unit tests to the content crate's item_identity_tests.rs; production
    # code and the cohort are byte-identical. #3250 then made the key rule apply to a
    # candidate draft and added the promotion-time unique Item key check; both are
    # additions only, and the cohort is unchanged. The promotion tests now live
    # in item_identity_promotion_tests.rs. The unchanged cohort is now the
    # `appearance_only` list of the Item identity catalogue, which the module embeds.
    (
        "apps/game-server/src/content/item_identity.rs",
        "0df52c391a1d56e5d82be269ddcd480233f923007cfdf35b9a79226bf2868dde",
    ): (
        "content/items/identity-cohorts.json",
        "7dcba74228d483fe66caa2f752fd88af9b4ed5a72d393a79c24a7b64c76b732e",
    ),
    # The same carve: the A12 helper reads the native admission through this ledger.
    (
        "tools/content-migration/item_official_navigation.py",
        "e39d051c146e2ef0e9eca03f624438d87af303abe383f8f9c08879e0083c9dd1",
    ): (
        "tools/content-migration/item_official_navigation.py",
        "c5a55b76f7cff3e7c6e4237dbd88d6ea470bfbacba2241fc9117cc3aa78cebcc",
    ),
}
# pinned path -> current path, for sources a structural change moved byte-identically,
# so the recorded pin digest still names the current bytes.
VERBATIM_MOVES = {
    # CONTENT-PROMO-1 carve: the Item name promotion moved into the content-promotion
    # crate unchanged.
    "crates/gameplay/content/src/content/item_name_promotion.rs": (
        "crates/gameplay/content-promotion/src/content/item_name_promotion.rs"
    ),
}
MOVED = {
    pinned: current
    for (pinned, _), (current, _) in RELOCATIONS.items()
    if pinned != current
} | VERBATIM_MOVES


def digest(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def current_path(path: str) -> str:
    """The current repository path of a pinned source path."""
    return MOVED.get(path, path)


def read_text(root: Path, path: str) -> str:
    """Read a source a record names by path only, at its current location."""
    return (Path(root) / current_path(path)).read_text()


# Offline wiki snapshot re-keys, oldest first. Each stage names the Item IDs whose
# records moved from the bare ID to the canonical Item key; observations are unchanged.
WIKI_REKEYS = (
    # Old Piece of Paper.
    (8748,),
    # q115 train 2 admitted four authored Items; all 13,826 observations are
    # byte-equivalent by item_id.
    (44525, 44527, 44528, 54610),
    # Global client Item admissions.
    (53192, 53287, 53288, 53423),
)


def historical_wiki_records(records: dict, stages: int | None = None) -> dict:
    """Undo the latest `stages` re-keys (all by default) for historical verification."""
    historical = dict(records)
    undone = WIKI_REKEYS if stages is None else WIKI_REKEYS[len(WIKI_REKEYS) - stages :]
    for item_id in (item_id for stage in undone for item_id in stage):
        key = f"oteryn:item.tibia.i{item_id}"
        if key in historical:
            if str(item_id) in historical:
                raise ValueError(f"duplicate snapshot identity: {item_id}")
            historical[str(item_id)] = historical.pop(key)
    return historical


def historical_wiki_snapshot(data: bytes, stages: int | None = None) -> bytes | None:
    """Reconstruct the exact bytes preceding the latest `stages` re-keys (all by default)."""
    try:
        snapshot = json.loads(data)
        if (
            json.dumps(snapshot, indent=2, sort_keys=True, ensure_ascii=False) + "\n"
        ).encode() != data:
            return None

        def record_digest(records):
            return digest(
                json.dumps(
                    records, sort_keys=True, ensure_ascii=False, separators=(",", ":")
                ).encode()
            )

        if snapshot["snapshot_sha256"] != record_digest(snapshot["records"]):
            return None
        records = historical_wiki_records(snapshot["records"], stages)
        snapshot["records"] = records
        snapshot["snapshot_sha256"] = record_digest(records)
        return (
            json.dumps(snapshot, indent=2, sort_keys=True, ensure_ascii=False) + "\n"
        ).encode()
    except (KeyError, ValueError):
        return None


def read_pinned(root: Path, path: str, expected: str) -> bytes | None:
    """The current bytes of a pinned source, or None when its pin does not hold."""
    relocated = RELOCATIONS.get((path, expected))
    current, current_digest = relocated if relocated else (current_path(path), expected)
    frozen_digest = expected
    frozen = FROZEN_COMPRESSED_SOURCES.get((path, expected))
    if frozen is None and relocated:
        frozen = FROZEN_COMPRESSED_SOURCES.get(relocated)
        frozen_digest = current_digest
    if frozen is not None:
        archive = Path(root) / frozen
        if archive.is_file():
            try:
                data = gzip.decompress(archive.read_bytes())
            except (OSError, EOFError):
                return None
            return data if digest(data) == frozen_digest else None
    target = Path(root) / current
    if not target.is_file():
        return None
    data = target.read_bytes()
    if digest(data) == current_digest:
        return data
    if (
        current
        == "tools/content-schema/item-authoring/historical_world_owner_context.py"
    ):
        # The earlier receipt pins the helper before its exact Bear Cave witness.
        start = data.find(b"    import classic_quest_ground\n")
        end = data.find(b"    for note in (\n", start)
        if 0 <= start < end:
            previous = data[:start] + data[end:]
            if digest(previous) == current_digest:
                return previous
    if current == "content/world/terrain/index.json":
        import sys

        sys.path.insert(
            0,
            str(
                Path(__file__).resolve().parents[1]
                / "content-schema/world-object-authoring"
            ),
        )
        try:
            import classic_quest_ground
            import cradle_arena_ground
        finally:
            sys.path.pop(0)
        try:
            marker = json.loads(data)
        except ValueError:
            return None
        notes = marker.get("notes") if isinstance(marker, dict) else None
        if not isinstance(notes, str):
            return None
        cradle_note = cradle_arena_ground.NOTE
        cradle_shard = Path(root) / cradle_arena_ground.SHARD
        if (
            notes.count(cradle_note) == 1
            and cradle_shard.is_file()
            and cradle_arena_ground.outputs(Path(root))[cradle_arena_ground.SHARD]
            == cradle_shard.read_bytes()
        ):
            # The earlier receipts pin the marker before the Cradle witness.
            notes = notes.replace(cradle_note, "", 1)
            marker["notes"] = notes
            data = (json.dumps(marker, indent=2, ensure_ascii=False) + "\n").encode()
            if digest(data) == current_digest:
                return data
        note = classic_quest_ground.NOTE
        shard = Path(root) / classic_quest_ground.SHARD
        if notes.count(note) == 1 and shard.is_file():
            generated = classic_quest_ground.outputs(Path(root), terrain_index=data)
            if (
                generated[current].encode() == data
                and generated[classic_quest_ground.SHARD].encode() == shard.read_bytes()
            ):
                marker["notes"] = notes.replace(note, "", 1)
                previous = (
                    json.dumps(marker, indent=2, ensure_ascii=False) + "\n"
                ).encode()
                if digest(previous) == current_digest:
                    return previous
    if current == "imports/tibiawiki/facts/items-stats.json":
        # A pin may predate any suffix of the re-keys; try each, latest first.
        for stages in range(1, len(WIKI_REKEYS) + 1):
            historical = historical_wiki_snapshot(data, stages)
            if historical is not None and digest(historical) == current_digest:
                return data
    return None


def retain_quest_plan_citations(rows: list[dict]) -> list[dict]:
    """Preserve published plan identities for exact, reviewed placement changes."""
    historical_citations = {
        f"{current_path}:1:sha256:{current}": f"{path}:1:sha256:{historical}"
        for (path, historical), (
            current_path,
            current,
        ) in QUEST_PLAN_PLACEMENT_RELOCATIONS.items()
    }
    return [
        {
            **row,
            "sources": [
                historical_citations.get(source, source) for source in row["sources"]
            ],
        }
        for row in rows
    ]


def refresh_current(paths: list[str]) -> None:
    """Refresh the destination digests of explicitly reviewed paths."""
    ledger = Path(__file__).resolve()
    root = ledger.parents[2]
    text = ledger.read_text()
    for relative in paths:
        count = sum(current == relative for current, _ in RELOCATIONS.values())
        if not count:
            raise ValueError(f"no relocation target: {relative}")
        current = digest((root / relative).read_bytes())
        if (relative, current) in RELOCATIONS:
            raise ValueError(f"relocation target matches a historical pin: {relative}")
        pattern = rf"""(:\s*\(\s*['"]{re.escape(relative)}['"]\s*,\s*['"])[0-9a-f]{{64}}(['"])"""
        text, updated = re.subn(pattern, rf"\g<1>{current}\2", text)
        if updated != count:
            raise ValueError(f"unexpected number of relocation entries: {relative}")
    ledger.write_text(text)


if __name__ == "__main__":
    import argparse

    parser = argparse.ArgumentParser(description=refresh_current.__doc__)
    parser.add_argument("--refresh-current", nargs="+", required=True, metavar="PATH")
    refresh_current(parser.parse_args().refresh_current)
