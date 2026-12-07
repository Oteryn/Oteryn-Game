# GPO-8 Character outfit correction

## 1. Acceptance and activation

**Accepted for test, pre-production and staging.** Production requires a separate owner decision. [Platform proposal §4](https://github.com/Oteryn/Oteryn-Platform/blob/main/docs/contracts/PANEL_PROPOSED_GAME_OPERATIONS.md#4-outfit-correction) · [Platform capability matrix](https://github.com/Oteryn/Oteryn-Platform/blob/main/docs/architecture/PANELS_CAPABILITY_MATRIX.md)

`character.outfit.correct` operation version **1** uses the `oteryn.admin-control.v1` envelope and requires `game.player.outfit.correct` at **R2**. Platform submits signed requests. Game owns Character Appearance, validates its content and entitlements, and publishes the existing owner-only outfit projection. The command never grants a cosmetic.

The operation is disabled by default. Deployment requires the GPO-0 agent and migration 3636, the operation grant in the environment’s agent policy, and `admin.outfit_correction_enabled = true` on the GameNode. Both the accepted Game grant and an authenticated registered delivery are required for a new effect.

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

The terminal success body has exactly `display_look`, `appearance_revision`, `character_revision`, and `projection_revision`. The look has `outfit_key`, `colours`, `addons`, and `mount_key`. The receipt returns the accepted mount selection. The owner projection continues to publish the outfit, colours and addons. Revisions are positive decimal strings. The projection revision identifies the resulting owner-only publication cut. R2 has one synchronous terminal effect, so the request uses `dry_run: false` and an empty `approvals` array. This version has no progress or preview variant.

## 3. Refusals and replay

| Game decision | ADM status and code | Retryable |
| --- | --- | --- |
| Unknown outfit | `rejected / OUTFIT_UNKNOWN` | No |
| Invalid colour, addon, mount combination or unchanged look | `rejected / APPEARANCE_COMBINATION_INVALID` | No |
| Cosmetic is ineligible for the current entitlement cut | `rejected / COSMETIC_NOT_ENTITLED` | No |
| Prior look cannot be recovered or re-applied | `rejected / APPEARANCE_NOT_REVERSIBLE` | No |
| Content, appearance or entitlement cut changed | `rejected / ADM_PREVIEW_STALE` | No |
| Appearance or current session is busy | `rejected / APPEARANCE_STATE_BUSY` | Yes |
| Target binding mismatch | `rejected / ADM_TARGET_NOT_FOUND` | No |
| Invalid params or R2 controls | `rejected / ADM_INVALID_PARAMS`, `ADM_CONTROL_MISSING`, or `ADM_RISK_CLASS_MISMATCH` | No |
| Missing or revoked permission or scope | `rejected / ADM_FORBIDDEN` | No |
| Same issuer and operation ID with a different intent | `rejected / ADM_IDEMPOTENCY_CONFLICT` | No |
| Fresh effect outside its signed window | `expired / ADM_EXPIRED` | No |

`ADM_PREVIEW_STALE` is the stale-cut result for the submitted expected revisions, including for this R2 operation without a dry run. Inherited ADM errors and retryability use the existing envelope.

The durable owner distinguishes `NotIssued`, `ReadFailed`, `IssuedUnknown`, and `Committed`. Only a proven committed receipt establishes success. Game deduplicates by stable authenticated issuer and logical operation ID, comparing the canonical business intent and the exact owner inputs. An exact authorized reconciliation returns the original stored receipt. Platform uses the original ID for reconciliation and submits any new change with a fresh operation ID. Neither retryability nor a missing response authorizes re-dispatch.

## 4. Audit, projection and reversal

Migration 3644 stores the restricted audit record and an opaque snapshot reference to the native appearance receipt. Its before image includes outfit key, ordered colours, addon mask, mount selection, original content provenance and prior selection revision. The appearance and Character revisions, checked entitlement cut, actor, account, world, case and evidence reference are retained in the same transaction as the correction and owner-only projection. Receipt and snapshot data require Game-authorized access. The public ADM result carries only the fields in §2.

For reversal, submit a newly authorized correction using `appearance-snapshot:<uuid>`, the saved prior selection and the corrected appearance revision. Game checks the snapshot's issuer, Character, account, world, resulting revision and exact saved look. Reversal uses the current content and entitlement rules and writes its own receipt.

## 5. Integration and fixtures

The socket resolves the issuer and canonical digest through the shared GPO-0 attempt lock and proves the same binding again in the effect transaction. The executor takes the Channel’s shared Character revision slot and refreshes the still-current riding actor for a fresh commit. The transaction checks the Game-resolved World, Channel, node, account and Character using GPO-0’s strict `game_admin_authorize_effect` function and writes the original ADM receipt through `game_admin_record_effect_attempt`. Game audits successful receipt reads under the original delivery lock.

GameNode seals the five Character Appearance refusals under the same shared attempt lock. The GPO-0 agent seals generic ADM no-effect results and publishes the shared proof for both sets of refusals. It recovers lost responses or changed ownership through the authenticated effect ledger. Use the GPO-0 delivery protocol and shared migration with the GameNode opt-in before advertising this operation in any environment.

The deployment controller establishes the route owner and epoch for `world/<world-id>`. The current Game grant names the administrator, operation version 1, permission, and exact target with `node_id`, `world_id`, `channel_id`, `account_ref` and `character_id`. The shared attempt, grant and reconciliation interfaces were checked against [Game GPO-0 commit b5dbc6542c74](https://github.com/Oteryn/Oteryn-Game/tree/b5dbc6542c741751d1e86e6172def94f598a41cb).

Copy the request, success, refusal envelopes and fixture public keys from [fixtures/gpo-8/](fixtures/gpo-8/). The Game commit containing this contract pins those files in tree `762ff9aef048fd02b3931c5a1f3d73f25a00728a`.

The [params schema](character.outfit.correct.params.schema.json) and [result schema](character.outfit.correct.result.schema.json) are pinned with the fixtures. The result schema version is **1**. Existing v1 operation result bodies retain their existing members.

Game qualification uses the agent's `outfit_correction` and GameServer's `gpo_8_executor` test filters. The mounted `character_authority_postgres` cases cover atomic writes, replay, refusals and session fencing. Live qualification of the registered delivery and shared no-effect proof requires migration 3636, migration 3644 and `OTERYN_TEST_POSTGRES_ADMIN_URL`.

Cloud verification passed the contract and signed-fixture tests, the schema golden check and both focused runtime filters. It compiled the PostgreSQL target with the 23 mounted GPO-8 cases.
