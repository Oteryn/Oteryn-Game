# STORE_SERVICES_AMENDMENT_V1

Status: PROPOSED to Platform. Until Platform accepts it, none of these keys is in the
active Game catalogue or in the Platform price list, and none is sold.

It adds eight keys to the `SERVICE` profile of Store v1
(`OTERYN_V2_STORE_SERVICE_KIND_AMENDMENT_2026-12-22.md`). The routes, members, byte limits,
digests and receipt codes of that profile do not change.

## Keys

Every offer has one unit. The unit has `product_id` `oteryn.store.character_service`,
`product_version` `1`, `unit_kind` `SERVICE`, `grant_revision` `1` and `quantity` 1. Its
`grant_key` equals the `offer_key`, and the offer has `max_quantity` 1. The number in a key is
part of the service: it is never the quantity of the unit. Game answers a unit whose two keys
differ with a refusal.

| Offer and grant key | What Game grants | Proposed price (coins) |
| --- | --- | --- |
| `store:blessings:all-regular-1` | 1 charge of each of the 8 blessings, Twist of Fate included | 130 |
| `store:blessings:all-regular-5` | 5 charges of each of the 8 blessings, Twist of Fate included | 650 |
| `store:blessings:twist-of-fate-5` | 5 charges of Twist of Fate | 40 |
| `store:death-redemption` | The experience of the last death that all regular blessings would have saved | 260 |
| `store:temple-teleport` | The next login enters at the home temple | 15 |
| `store:permanent-weekly-task-expansion` | The permanent weekly task expansion of the Character | 450 |
| `store:instant-reward-access-30` | 30 Daily Reward claims away from a shrine | 100 |
| `store:main-character-change` | The buyer becomes the main Character of its account | not decided |

## Refusals

Game checks the rule before the purchase, when it can still answer without a debit, and again
when it decides the unit. A refusal of the unit is one `REJECTED` receipt with one of these
codes:

| Case | Keys | `result_code` |
| --- | --- | --- |
| Limit reached: a blessing would exceed 5 charges | the three `store:blessings:` keys | `STORE_SERVICE_LIMIT_REACHED` |
| Limit reached: the unused claims would exceed 90 | `store:instant-reward-access-30` | `STORE_SERVICE_LIMIT_REACHED` |
| Already waiting: an earlier teleport is not used yet | `store:temple-teleport` | `STORE_SERVICE_LIMIT_REACHED` |
| Already owned | `store:permanent-weekly-task-expansion` | `STORE_SERVICE_ALREADY_OWNED` |
| Already the main Character | `store:main-character-change` | `STORE_SERVICE_ALREADY_OWNED` |
| Nothing to redeem: no such death in the last 24 hours, or it is redeemed | `store:death-redemption` | `STORE_SERVICE_TARGET_INELIGIBLE` |

The codes that every service already has keep their meaning: `STORE_SERVICE_TARGET_INELIGIBLE`
(the Character cannot receive the service or did not reserve it), `STORE_LINE_REVOKED`,
`STORE_ACCOUNT_NOT_FOUND`, `STORE_GRANT_UNKNOWN`, `STORE_INTENT_INVALID`, `STORE_UNSUPPORTED`
and `STORE_OPERATION_CONFLICT`. `STORE_SERVICE_NAME_UNAVAILABLE` stays with the name change.

Death Redemption and the weekly task expansion are granted in a session of the buyer. Until
then the unit has no receipt, and Platform keeps the order open.

## Refund

The settlement is the one of the `SERVICE` profile:

- A `REJECTED` `DELIVER` receipt with any code above except `STORE_OPERATION_CONFLICT` refunds
  the whole price of the order once. Nothing was granted, and nothing will be.
- `STORE_OPERATION_CONFLICT` refunds nothing and goes to manual review.
- A `COMMITTED` `DELIVER` receipt is final. A later use, loss or expiry of the service is no
  reason for a refund.
- Platform can take a unit back with `REVOKE_UNCLAIMED`. Game answers `STORE_OK` with
  `revoked_quantity` 1 if it had not granted the unit; the delivery then always answers
  `STORE_LINE_REVOKED`. If Game had granted it, the answer is `STORE_LINE_ALREADY_CLAIMED`, and
  there is no refund, also when the buyer has not used the service yet.
- A repeated operation returns the first receipt unchanged.

## Fixtures

`crates/gameplay/dispatch/src/gameplay_transport/store/services_amendment_v1/`:

- `intent.<service>.json`: the `DELIVER` intent of each key;
- `receipt.<service>.committed.json` and `receipt.<service>.refused.json`: the receipt of the
  grant, and of the refusal that the service's own rule gives;
- `intent.revoke-temple-teleport.json` with its two receipts, and
  `receipt.temple-teleport.revoked.json`: the refund of one unit, the same for every key.

The canonical bytes are compact JSON in file member order, as in `store-service-v1`, and
`binding_digest` is the SHA-256 of the intent's canonical bytes. The test
`store/services_amendment_tests.rs` proves that Game reads these intents and writes exactly
these receipts.
