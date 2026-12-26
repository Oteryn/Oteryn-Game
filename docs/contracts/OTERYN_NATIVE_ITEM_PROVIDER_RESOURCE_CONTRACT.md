# Native Item provider resource contract

- Version: 3
- Decision: ITEMCAP, version 2 owner-approved 2026-12-03; version 3
  owner-approved 2026-12-26
- Applies to: native gameplay Item profile input, supplement composition, and server artifact decoding

## Limits

The composed provider admits at most **12,700 distinct Item identities**. On
staging `c78e4800fdc4b2c5e2f9d6535c0f6d8d0cb1b607`, the base provider and its
supplements compose to 10,818 distinct identities. The Reference admission audit
found 1,821 additional portable candidates. The limit reserves space for that
<<<<<<< ours
entire cohort (12,639) and 61 more for the Market wares that the Global client added
later: the merged sources compose to 12,654. Each record independently requires its exact identity, supported
||||||| base
entire cohort. Each record independently requires its exact identity, supported
=======
entire cohort (12,639) and 61 more for the Market wares that the Global client added
later: the merged sources compose to 12,658. Each record independently requires its exact identity, supported
>>>>>>> incoming
mechanics, and custody evidence before it can enter the provider.

The Item profile section admits at most **24 MiB (25,165,824 bytes)** of
encoded source or composed Item data. The loader applies the byte limit before
parsing, and the record limit before validating individual identities or
retaining the decoded profile set. Applying a supplement must pass the same
composed limits. The existing 16 MiB legacy encoding threshold and 88 MiB
native gameplay envelope limit continue to apply. Counts beyond the ceiling
and encodings beyond the byte budget fail qualification before publication or
readiness. Existing active generations retain their issued artifacts.

This contract resolves the Item profile allocation under the
[Native Entry qualification resource gate](../architecture/OTERYN_WORLD_PROJECT_SOURCE_PROFILE_V2_NATIVE_ENTRY_QUALIFICATION_AMENDMENT_01.md#6-resource-and-executable-release-gates).
The [ITEMCAP evidence](../agents/evidence/ITEMCAP-2026-12-03.md) records the
encoded sizes, the admission cohort, and the loader boundary tests.

## Changelog

- **v3, owner-approved 2026-12-26** — Increased the composed Item limit from 12,639 to
  12,700. The byte limit stays at 24 MiB.
- **v2, 2026-12-03** — Increased the composed Item limit from 10,818 to 12,639
  and the Item section limit from 20 MiB to 24 MiB for ITEMCAP.
- **v1, staging c78e4800** — The native gameplay loader enforced 10,818
  composed Item identities and a 20 MiB Item section.
