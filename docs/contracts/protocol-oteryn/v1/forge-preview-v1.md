# Forge candidate and pair preview v1

Existing capability152 adds command6116 as a read projection; no capability is added. Original command181, its51-byte payload, UUIDv7 occurrence receipts and paid writer remain unchanged. A preview is advisory: the writer rechecks current custody, item revisions, resource balances and current authoritative rules. Reading neither creates a receipt nor reserves, charges, rolls, changes tiers or starts paid cooldown.

## Request

Little-endian nonce u64 (nonzero), then tag u8. Tag0 carries an exclusive after-handle u64 (17 bytes total). Tag1 carries the canonical existing51-byte Forge request with zero occurrence and a pair operation (60 bytes total). Distinct nonzero current issued item handles are required. Boost/protect remain normal-fusion-only. Unknown tags, flags, trailing bytes, invalid lengths and noncanonical operations are refused.

## Result

At most32768 bytes. Echoed nonzero nonce u64 then tag:0 refused;1 candidate page;2 pair quote. All scalars little-endian. Item: handle u64, definition_ref u32, bound verified appearance u32 (0 unavailable), classification u8, tier u8, max tier u8, container bool u8, name byte length u16 plus bounded128-byte UTF8 without controls. Containers have zero classification/tier/max; native eligible items carry actual authoritative values. Names and appearance bindings come from the active admitted content, never an unverified definition-index/sprite guess.

Resources: directly carried spendable gold u64, account bank gold u64, bank-spendable bool, dust u32, current dust limit u32, recursive-carried-plus-stash cores u64 and slivers u64. A nonspendable bank balance is displayed separately. Page: after u64,next u64 (0 absent), resources, count u8, up to32 sorted items with handles strictly greater than after. A next handle equals the last item and exists only on a full page. The session sees only already issued live carried item/container handles; open a carried bag through the existing container-tree route before refreshing to browse deeper entries.

Quote: canonical zero-occurrence51-byte pair request; first and second items; resources; base gold u64,dust u32,cores u8; target tier u8,success percent u8,protection percent u8. Pure ForgeQuote validation enforces pair identities, native classification/tier, operation constraints and current maximum tiers. Gold is the base authoritative cost before outcome-dependent convergence bonuses; all outcome effects and actual charges remain writer-owned.

Every read uses a short coherent fenced transaction and current actor/content generation before and after awaiting. Session/lease/item-scope changes invalidate client observations and nonce correlation. Legacy152 servers retain original paid-operation support with explicit preview-unavailable text. New attempts generate UUIDv7 locally using the platform secure random source; unresolved results retain exact original bytes for retry and prohibit editing into another paid attempt.


## Additive resource review (T117)

Original request tags0/1 and reply tags0/1/2 retain their exact bytes. Request tag2 adds one operation byte (5 dust to slivers,6 slivers to core,7 dust limit), for10bytes total including the nonce. Other operations are refused. Reply tag3 carries operation u8, full_resources bool u8, the existing Resources record, resulting dust u32, resulting limit u32, resulting slivers u64 and resulting cores u64. For DustLimit, full_resources=false explicitly omits unrelated inventory counts: those counters are placeholders and are not displayed. This path reuses the existing current-dust owner and does not require a backpack or issued item handles. Other resource quotes require full_resources=true. All scalars retain little endian encoding and the existing32768byte response bound. Refused remains tag0, including insufficient resources or a maximum dust limit. The real pure resource conversion/limit rules compute the exact transition from the fenced snapshot; the read does not reserve, charge, mint or mutate. The unchanged command181 writer independently checks current facts.

The client resource buttons first request this advisory transition, then open an explicit confirmation. Confirmation is single-use, tied to its dialog serial/current activity, expires locally after15seconds and freezes editing of other paid actions. Cancel/close sends no paid request. Confirm generates one secure UUIDv7 occurrence and emits the original canonical51byte command181; no paid retry is automatic. Servers without450 retain an explicit operation confirmation with a clearly unavailable price preview. Invalid/unknown outcomes retain the existing unresolved-attempt guard. Current dust, resource receipts and selected newest-first history entries open a separate result/history dialog; only decoded server receipts determine results. Inventory refresh retains a received result; scope/session end closes all dialogs. All native callbacks borrow weak mailbox/sender references.

## Additive tier reference effects

Request tag3 carries one nonzero currently issued item handle u64 (17bytes total). Reply tag4 carries the existing Item shape, tier-description count u8, then nonempty u16-length UTF8 strings up to128bytes each; exactly maximum_tier+1 entries (0..maximum_tier, at most11). This read uses the same current session/lease/actor/native-content and carried-instance fences as the candidate reader. Containers and unissued or unavailable items are refused. Descriptions reuse the existing inspection owner verbatim: these are reference/display values with existing provenance, not authority for combat effects or paid mutations. UI labels that distinction and uses the original current pair quote for eligibility/costs.

Exaltation result dialogs decode original181 receipts only. Actual target/donor tiers, consumed donor, success/failure, bonus code semantics and actual gold/core spending are shown without rerolling, predicting a result or retrying a paid action. A retained pre-submit reference description may explain the exact returned tier; absent/stale metadata is explicitly unavailable. Session/scope cleanup dismisses dialogs and cached reference descriptions. Unconfirmed or mismatched replies retain the original unresolved occurrence guard.

## Equipment groups for candidate selection

Command 6116 request tag 4 (BrowseSlots) carries the same exclusive after-handle u64 as tag 0. Reply tag 5 carries the tag 1 page body followed by one equipment group byte per item, in page order. Group 0 identifies a container. Eligible items use 1 head, 2 necklace, 3 backpack, 4 armor, 5 either hand, 6 legs, 7 feet, 8 ring or 9 ammo. The server derives groups from the currently admitted forge slot. An invalid group or a missing or surplus byte invalidates the reply.

Transfer and convergence fusion require matching groups. Convergence transfer allows different groups. The client can disable incompatible choices in either selection order. The paid writer still checks the current pair independently. Tag 0 requests retain the exact tag 1 response shape. A server that rejects the extended request can be queried again with tag 0.
