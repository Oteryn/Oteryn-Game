# STORE_V1 wire contract

STORE_V1 exposes only bounded client views and intents. Platform remains authoritative for coin balances, Wallet debit, order lines, purchase history, and pending-delivery entitlements. Account and Character identity come from the admitted session and are never accepted in these payloads. Game catalogue content is identified by its exact revision.

All strings are UTF-8. Unknown, duplicate, malformed, or over-bound fields are rejected. UUID fields are RFC 9562 UUIDv7 values. Pages contain at most 32 rows; cursors are opaque and at most 128 bytes.

## StoreCatalogueRequestV1

Command 183 request: required category key and optional opaque page cursor.

## StoreCataloguePageV1

Command 183 response: exact catalog revision, up to 32 offer rows (offer key, display title, positive price, and currency), optional next cursor, and Platform-read total and transferable coin balances. Transferable coins cannot exceed total coins.

## StoreHistoryRequestV1

Command 184 legacy request: optional opaque page cursor. An empty request starts the Platform-owned purchase history. The explicit field-2 marker described under StoreCoinHistoryRequestV1 selects the full coin ledger instead.

## StoreHistoryPageV1

For a legacy request, command 184 response: up to 32 Platform purchase rows (order UUIDv7, offer key, catalog revision, positive price, currency, and purchase time) and an optional next cursor.

## StorePurchaseHistoryRequestV1

Command 501 reuses the `StoreHistoryRequest` encoding. It lists only Game-recorded in-game purchases of the admitted account, newest first. An empty request starts the first page; a non-empty opaque cursor has the format `<purchased_at_ms decimal>.<32 lowercase hex purchase_request_id>`. The journal is display-only; Platform remains the coin and order ledger.

Command 501 optionally requests a page count with length-delimited field 3
containing the single byte 1. This field is exclusive to command 501.

## StorePurchaseHistoryPageV1

For a count request, optional varint field 3 is the account's total number of
32-entry pages before the cursor filter. An empty history has zero pages. A
single statement counts at most 32,769 matching rows, including a sentinel.
The count is omitted beyond 32,768 entries and on an empty continuation page.
Legacy queries omit this field. Command 184 retains its Platform cursor contract.


Command 501 reuses the `StoreHistoryPage` encoding and returns at most 32 Game-recorded in-game purchases of the admitted account, newest first. Its opaque continuation cursor has the format `<purchased_at_ms decimal>.<32 lowercase hex purchase_request_id>`. The journal is display-only; coin top-ups and payments remain on the Platform account page.

## StorePurchaseRequestV1

Command 185 request: UUIDv7 purchase request id, offer key, exact catalog revision, positive price, and currency. The same id is retained only for retries of the same confirmation binding.

With selected `HIRELING_MANAGEMENT_V1` (250), optional length-delimited field 6 carries Hireling customization. Its closed nested fields are: 1 = target Hireling UUIDv7; 2 = ASCII name (3–18 bytes); 3 = sex (1 male, 2 female). A new hire requires name and sex, a rename requires target and name, and a sex change requires target only (the sex toggles). Skill/outfit unlocks require no customization. Inapplicable, duplicate, unknown or malformed fields are rejected. The complete request remains bounded to 512 bytes; customization is at most 64 bytes.

Optional length-delimited field 7 carries the requested character name for
`store:character-name-change` only. It carries up to 128 bytes of UTF-8, with
syntax and availability determined by Game's CharacterName authority. Field 7
cannot be combined with field 6. Clients retain the exact name with the
confirmed request bytes for replay.

The Extra Services offers sell Character Sex Change for 120 coins and Character
Name Change for 250 coins. The current Channel session is fenced before a fresh
request reserves the target sex or the globally unique name. Game retains the
customization and quote under the purchase request ID. Platform debits and
records the order. Game commits the Character Authority transition and Store
receipt together, and the Store outbox publishes the receipt. A terminal
Platform refusal releases the reservation. Name syntax and availability
refusals use the existing `OfferUnavailable` Store result. A replay with the
same purchase request returns the original result.

Names follow Crystal `201189f` `data/modules/scripts/gamestore/init.lua:1475-1528,1888-1890`: letters/spaces, no leading space, at most one whitespace group, donor blocked words after removing spaces, and title casing. The normalized customization joins the immutable Game purchase binding. Platform continues to receive its existing unmodified purchase contract; it remains the only debit authority.

Hireling categories `houses.hirelings` and `houses.hireling-dresses` share the Store revision with the item and coin cosmetic sections. Before deployment, export the current Platform S-5 catalogue and run `python3 tools/content-schema/store-authoring/build_runtime_catalogue.py --platform-base <current-s5.json>` in the Game build checkout. The generator retains the Platform Premium Time offers in `rulesets/economy/store/platform-catalogue.json`; without `--platform-base` it keeps the ones already there. They are the web offers `premium-30d`, `premium-90d`, `premium-180d` and `premium-360d`: Platform sells them, and Game only registers their deliveries. Build Game from those combined bytes and import and activate those same bytes on Platform. Game quotes use the digest of the combined catalogue. All sixteen Hireling offers are generated from the pinned donor catalogue. Hireling purchases reserve the ten-slot character limit, character-wide entitlement or inactive target before requesting the debit. Uncertain results keep the reservation for a retry of the same request; terminal refusals release it. Accepted native lamp mint, Hireling identity or entitlement/change, immutable Store receipt and receipt outbox commit together. Replays never debit, mint, grant, rename or toggle twice.

Offers whose key starts with `store:house:` sell House furniture, casks and beds. Each Platform unit names the finished furniture as its grant key. The Game delivers every unit as one decoration kit (`oteryn:item.tibia.i23398`) into the Store Inbox and keeps the furniture beside the delivery receipt. Only the buyer can unwrap the kit in a House, wrap the furniture again or carry it away (Crystal `201189f` `data/modules/scripts/gamestore/init.lua:1761-1807`, `src/game/game.cpp:4897-5083`). `store:gold-pouch` is sold once per Character; a second purchase is refused with `OfferUnavailable` before the debit.

Catalogue and browse pages leave out potions and kegs whose potion the reader's vocation cannot drink. A level that is still too low hides nothing, and a purchase of a hidden offer is not refused for it.

Production Store producer activation remains outside E12 under PR #2783 ANSWER 6547428201 Q6; no new endpoint or balance authority is introduced.

For a new Hireling lamp or ordinary item, the pre-debit reservation checks the source item weight
against the existing derived carrying capacity and the 20-slot StoreInbox limit. Pending Store
item reservations count toward that limit. Ordinary item purchases start in a Channel.
The native delivery transaction checks the resulting Inbox count again. A later inventory change
can leave an accepted Platform operation pending for idempotent delivery retry. Game never performs a speculative coin refund or a second debit.

The Platform operation, Hireling UUID and lamp item UUID stay stable across delivery retries.
A native Inbox preparation is immutable and bounded by its actual session/command reference.
After a rejected command, a new real command therefore receives a separate native attempt ID,
derived from the stable operation and the complete new CommandRef. It does not reset an earlier
attempt's work budget. A committed Store receipt records its winning `native_transaction_id`;
the native mint, same-transaction audit and Hireling effect prove that one delivery. Exact-command
retries retain their native attempt, and an already committed operation returns its existing
Store receipt before preparing any more native work. Ordinary item deliveries also use a native
attempt ID per command and preserve the original Platform operation across retries.

## StorePurchaseResultV1

Without capability 753, command 185 has exactly six results: `ACCEPTED`, `STALE_QUOTE`, `OFFER_UNAVAILABLE`, `PURCHASE_DISABLED`, `INSUFFICIENT_BALANCE`, and `ACCOUNT_RESTRICTED`. Only `ACCEPTED` carries required Platform order and operation UUIDv7 values.

## StoreInboxClaimRequestV1

Command 186 request: one pending Store fulfilment-unit key. It neither represents nor reconstructs a purchase.

A request containing only varint field 2 with value 1 queries the admitted buyer's
Store Inbox. It projects the buyer's retained item deliveries still held in the
current Character's Inbox. Game resolves the Account, Character and World from
the session. The query does not submit a claim. The paged query uses value 2 in
field 2 and optionally sends the 16-byte continuation from the last page in
length-delimited field 3. Omit the continuation to start at the first page.

## StoreInboxClaimReceiptV1

Command 186 response: immutable Platform operation UUIDv7, fulfilment-unit key, closed result (`COMMITTED`, `REVOKED`, `NOT_CLAIMABLE`, or `REJECTED`), positive recovery generation, and decision time. A repeated operation republishes its stored receipt.

For a query request, the reply is a repeated length-delimited field 1 with up to 20
entries. Each entry has a 16-byte fulfilment-unit UUIDv7 in field 1 and a nonzero
item client ID (uint16) in field 2. The legacy query returns an empty result payload for an empty Inbox.
For the paged query, optional length-delimited field 2 carries the next page's
16-byte cursor. Optional length-delimited field 3 carries a four-byte big-endian
item definition reference for the native Hireling lamp USE action. Optional
varint field 4 with value 1 indicates that ordinary claims require returning to
the Channel. The client formats an ordinary entry's UUID as the key for a
separate claim request. Claims and receipt replies retain their existing wire form.

Display names follow Crystal `schema.sql:697–713` and `gamestore/init.lua:1475–1528`: they are validated text, not unique identities. Two purchases, including overlapping uncertain requests, may use the same canonical display name and receive distinct durable Hireling/lamp UUIDs.

## StoreCoinHistoryRequestV1

Command 184 additionally accepts an opt-in ledger request: optional length-delimited
field 1 is a canonical positive decimal ledger cursor, and required varint field 2
is exactly 1. Omit field 1 for the newest page. The marker distinguishes this view
from legacy purchase-history payloads; neither decoder accepts the other shape.
The existing STORE_V1 selection and request/result limits apply. No capability or
command is added. Game supplies the admitted Account to Platform's existing
ReadStoreHistoryPageV1 operation; a client cannot supply an Account.

## StoreCoinHistoryPageV1

For this opt-in request only, response field 1 repeats ledger-entry messages and
optional field 2 is the continuation cursor. A page contains at most 32 entries,
strictly descending by entry ID. A nonempty cursor equals the final entry ID;
omit it when no older entries exist. All entry fields are length-delimited:

| Field | Value |
| --- | --- |
| 1 | Canonical positive decimal Platform ledger entry ID |
| 2 | Platform transaction kind, including its OTHER mapping |
| 3 | Platform currency |
| 4 | Canonical signed decimal available-balance delta |
| 5 | Canonical signed decimal reserved-balance delta |
| 6 | Canonical unsigned decimal Platform creation timestamp, unchanged |
| 7 | Optional 16-byte order UUIDv7 |
| 8 | Optional offer key |
| 9 | Optional canonical decimal quantity, 1–100 |

Fields 1–6 are required. Fields 7–9 occur together exactly for STORE_PURCHASE and
STORE_REVERSAL. Delta magnitude is at most 9223372036854775807, matching Platform. Unknown, duplicate,
malformed and oversized data are rejected. No provider reference, payment data,
operator identity, other-account identity or Wallet mutation crosses this view.
Filtering and totals in the client describe the loaded page; pagination preserves
the opaque Platform boundary instead of synthesizing ledger rows from purchases.

## Store browser

Read-only command 6118 extends the existing capability with hierarchical categories, full-catalogue search/sorts and server-resolved artwork. See [store-browser-v1.md](store-browser-v1.md). Existing purchase and commercial authority rules above remain unchanged.

## Character name input

Capability 587 requires selected STORE_V1 (154) and the configured Store
client. It checks a name against the naming policy before the Character Name
Change is bought.
Crystal 201189f8 `data/modules/scripts/gamestore/init.lua:1779–1817` and the
[Fandom archive](https://tibia.fandom.com/wiki/Name_Change) document a
Store-supplied new name. Game applies its existing CharacterName policy
revision 1 and the reserved and blocked names of revision 2.

### Character name input request

Command 6337 takes up to 128 bytes of UTF-8 text, without a prefix or additional
fields. The server parses the exact text using CharacterName (ASCII letters
and single interior spaces, 2–29 bytes). It never trims or rewrites the input.

### Character name input result

One byte, 1 for a name that a Character may newly take and 0 for one that the
naming policy refuses. Invalid UTF-8 or
oversize framing yields Rejected without a payload. This request neither
reserves a name nor checks availability. It cannot debit the Wallet, rename
a Character, or start the paid Character Name Change. The
strict codecs and behaviour for command 185 remain unchanged.

## Paid delivery refusal (capability 753)

`STORE_PAID_AWAITING_DELIVERY_V1` (753, requires STORE_V1) adds
`StorePurchaseCode::PaidAwaitingDelivery = 7`. This code carries no order or
operation fields and is sent with a rejected command when a paid delivery
attempt is definitively refused, or while a paid service is still being processed
(see capability 802 below). The paid purchase and its reservation remain.
Clients without 753 receive the existing rejected command with an empty payload;
all six legacy purchase result encodings are unchanged.

The native client retains the exact confirmed purchase bytes across retryable
refusals, disconnect and fresh entry. It displays “Paid, awaiting delivery” for code 7.
After freeing Store Inbox space, **Retry purchase** submits those same bytes and
purchase request ID under a new real command. Platform is never debited again.
The stable operation receives a native attempt derived from the complete new
CommandRef; neither the rejected command nor its exhausted attempt is reissued.
A committed local delivery receipt is replayed before live intent reads. A restore
conflict is terminal for the purchase and its server-side marker is retained for
reconciliation. With capability 753, the server sends a rejected command with
the existing `OfferUnavailable` Store result (code 3). This tells the native
client to clear its saved confirmation and allow another purchase. Without
capability 753, the restore conflict reply is an empty rejection.
Store history has no pending-delivery field; this extension does not add one.

## Refusal reason of a paid service (capability 802)

`STORE_REFUSAL_REASON_V1` (802, requires STORE_V1) adds varint field 4 to the
result of command 185. It is present only with `OfferUnavailable` (code 3), when
Game refused a paid service after Platform charged it. Platform has then accepted
that refusal. The client shows the reason and says that the refund appears in the
coin history. It never says that the coins are already back: support may still have
to settle the refund.

| Value | Reason |
|---|---|
| 1 | the name is taken, reserved or not allowed |
| 2 | the service is already owned or active |
| 3 | the whole unit does not fit under a limit |
| 4 | the Character, the Hireling or the Account cannot receive it |
| 5 | the purchase was refunded before it was applied |
| 6 | another refusal |

Until Platform has accepted the refusal, the purchase is still being processed:
the client gets code 7 with capability 753, and an empty rejection without it. The
same purchase request ID returns the final result later. Clients without 802
receive the plain code 3. All other result encodings are unchanged.
