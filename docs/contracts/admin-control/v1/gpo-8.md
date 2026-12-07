# GPO-8 Character outfit correction

## 1. Acceptance and activation

**Accepted for test, pre-production and staging.** Production requires a separate owner decision. [Platform proposal §4](https://github.com/Oteryn/Oteryn-Platform/blob/main/docs/contracts/PANEL_PROPOSED_GAME_OPERATIONS.md#4-outfit-correction) · [Platform capability matrix](https://github.com/Oteryn/Oteryn-Platform/blob/main/docs/architecture/PANELS_CAPABILITY_MATRIX.md)

`character.outfit.correct` operation version **1** uses the `oteryn.admin-control.v1` envelope and requires `game.player.outfit.correct` at **R2**. Platform submits signed requests. Game owns Character Appearance, validates its content and entitlements, and publishes the existing owner-only outfit projection. The command never grants a cosmetic.

The operation is disabled by default. Advertisement and execution require an explicit environment allowlist and a Game effect-authority provider. GameNode has a typed executor and a Character Appearance owner transaction. ADM delivery stays disabled pending the GPO-0 integration described in §5.

## 2. Request and result

Supply `target.account_ref`, `target.character_id`, and `target.world_id` using Game's account, Character and World identifiers. A `node_id`, when supplied, narrows routing. Channel custody comes from the independently resolved Game session. The caller supplies `reason.code`, `reason.text`, and `reason.ticket_ref`. The case reference is limited to 128 bytes.

Version 1 accepts the following fields.

| Field | Type and meaning |
| --- | --- |
| `outfit_key` | Game content outfit key |
| `colours` | Four unsigned 16-bit palette indices in head, body, legs, feet order |
| `addons` | Unsigned 8-bit mask with bit zero selecting addon one |
| `mount_key` | Game content mount key, or omitted/null for an unselected mount |
| `content_revision` | Exact active Game content revision |
| `expected_appearance_revision` | Canonical positive decimal string from the current selected appearance |
| `expected_entitlement_revision` | Game's `sha256:` cut of relevant unlock key/provenance pairs, sorted and deduplicated before compact JSON encoding and lowercase SHA-256 |
| `evidence_ref` | Opaque bounded case evidence reference, or `appearance-snapshot:<uuid>` for reversal |

Keys and opaque parameter references accept 1–128 ASCII letters, digits, or characters in `._:/-`. Game validates colours, addons, mounts, sex and current eligibility against effective content and applicable earned or purchased facts. Game resolves the live session from its Channel and admission custody records under the complete session and node generation fence. It refuses a missing restorable selection, stale entitlement or appearance revision, unsettled respawn, and non-current session custody.

The terminal success body has exactly `display_look`, `appearance_revision`, `character_revision`, and `projection_revision`. The look has `outfit_key`, `colours`, `addons`, and `mount_key`. Revisions are positive decimal strings. The projection revision identifies the resulting owner-only publication cut. The existing projection's mount disclosure rules apply. R2 has one synchronous terminal effect, so the request uses `dry_run: false` and an empty `approvals` array. This version has no progress or preview variant.

## 3. Refusals and replay

| Game decision | ADM status and code | Retryable |
| --- | --- | --- |
| Unknown outfit | `rejected / ADM_PRECONDITION_FAILED` | No |
| Invalid colour, addon, mount combination or unchanged look | `rejected / ADM_PRECONDITION_FAILED` | No |
| Cosmetic is ineligible for the current entitlement cut | `rejected / ADM_PRECONDITION_FAILED` | No |
| Prior look cannot be recovered or re-applied | `rejected / ADM_PRECONDITION_FAILED` | No |
| Content, appearance or entitlement cut changed | `rejected / ADM_PREVIEW_STALE` | No |
| Appearance or current session is busy | `rejected / ADM_BUSY` | Yes |
| Target binding mismatch | `rejected / ADM_TARGET_NOT_FOUND` | No |
| Invalid params or R2 controls | `rejected / ADM_INVALID_PARAMS`, `ADM_CONTROL_MISSING`, or `ADM_RISK_CLASS_MISMATCH` | No |
| Missing or revoked permission or scope | `rejected / ADM_FORBIDDEN` | No |
| Same issuer and operation ID with a different intent | `rejected / ADM_IDEMPOTENCY_CONFLICT` | No |
| Fresh effect outside its signed window | `expired / ADM_EXPIRED` | No |

The five panel labels in Platform §4 correspond to the four generic precondition rows and the busy row. ADM v1 supplies generic precondition evidence. Any finer public distinction requires a versioned contract extension. `ADM_PREVIEW_STALE` is the stale-cut result for the submitted expected revisions, including for this R2 operation without a dry run. Inherited ADM errors and retryability use the existing envelope.

The durable owner distinguishes `NotIssued`, `ReadFailed`, `IssuedUnknown`, and `Committed`. Only a proven committed receipt establishes success. Game deduplicates by stable authenticated issuer and logical operation ID, comparing the canonical business intent and the exact owner inputs. An exact authorized reconciliation returns the original stored receipt. Platform uses the original ID for reconciliation and submits any new change with a fresh operation ID. Neither retryability nor a missing response authorizes re-dispatch.

## 4. Audit, projection and reversal

Migration 3644 stores the restricted audit record and an opaque snapshot reference to the native appearance receipt. Its before image includes outfit key, ordered colours, addon mask, mount selection, original content provenance and prior selection revision. The appearance and Character revisions, checked entitlement cut, actor, account, world, case and evidence reference are retained in the same transaction as the correction and owner-only projection. Receipt and snapshot data require Game-authorized access. The public ADM result carries only the fields in §2.

For reversal, submit a newly authorized correction using `appearance-snapshot:<uuid>`, the saved prior selection and the corrected appearance revision. Game checks the snapshot's issuer, Character, account, world, resulting revision and exact saved look. Reversal uses the current content and entitlement rules and writes its own receipt.

## 5. Integration and fixtures

The GPO-0 adapter must authenticate the canonical ADM request, resolve its stable issuer, enforce environment policy, and provide `OutfitEffectAuthorization`. For a fresh commit the executor calls GPO-0’s strict `game_admin_authorize_effect` function in the effect transaction with the Game-resolved World, Channel, node, account and Character. The adapter must also fence the current delivery attempt and enlist its effect ledger in that transaction. Its terminal refusal proof and reconciliation read must preserve the original attempt. The adapter can commit its reconciliation read audit in the same transaction before Game returns the retained receipt. The GameNode executor uses the current runtime binding and its admitted content. The owner resolves live Character custody under the admission locks. The executor takes the Channel’s Character revision slot before a write and refreshes a still-current riding actor only for a fresh commit. Register the executor from the Channel’s composed owners with the GPO-0 authority provider before enabling the environment policy.

Copy the request, success, refusal envelopes and fixture public keys from [fixtures/gpo-8/](fixtures/gpo-8/). The Game commit containing this contract pins those files in tree `4482cd0f3a50abd904a59fa9d3b948bdb1a8a0a7`.

The [params schema](character.outfit.correct.params.schema.json) and [result schema](character.outfit.correct.result.schema.json) are pinned with the fixtures. The result schema version is **1**. Existing v1 operation result bodies retain their existing members.
