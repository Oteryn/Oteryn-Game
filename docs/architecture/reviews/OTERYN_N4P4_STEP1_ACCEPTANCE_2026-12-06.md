# N4P-4 step 1 Game architecture acceptance record

- **Status:** `ACCEPTED — Game owner 2026-12-09 (owner acting as architect); testing and pre-production only`
- **Date:** 2026-12-06
- **Environment scope:** testing and pre-production only. The owner decision of
  2026-12-09 authorizes the G1 implementation for testing and pre-production; this
  record grants no production enablement, deployment, key, certificate or route authority.
- **Platform pin:** every Platform reference in this record is pinned to commit
  [`13bc306f2144b96617e4bdce54b839d453b14f79`](https://github.com/Oteryn/Oteryn-Platform/tree/13bc306f2144b96617e4bdce54b839d453b14f79).
- **Governing request:** Platform issue #1559 excerpt supplied with this review;
  no unpinned live issue state was used.

This is the requested Game-side architecture review for N4P-4 step 1. The
Game owner signed this record on 2026-12-09, acting also as Game architect, so
the dispositions below are acceptances for testing and pre-production. They are
not activation or production authority.

## Reviewed Platform material

1. [ADR 0045, Native Gateway recovery grants and multiple channels per World](https://github.com/Oteryn/Oteryn-Platform/blob/13bc306f2144b96617e4bdce54b839d453b14f79/docs/architecture/adr/0045-native-gateway-recovery-and-multichannel-login.md).
2. [Native Gateway login contract, amendment N4P-4, §19](https://github.com/Oteryn/Oteryn-Platform/blob/13bc306f2144b96617e4bdce54b839d453b14f79/docs/contracts/OTERYN_V2_NATIVE_GATEWAY_LOGIN_CONTRACT.md#19-amendment-n4p-4-candidate-protocol-3-multiple-channels-per-world-and-reauthenticated-recovery),
   including the ready-to-dispatch G1 packet in §19.14.
3. [Native remembered-device session contract, DB-1](https://github.com/Oteryn/Oteryn-Platform/blob/13bc306f2144b96617e4bdce54b839d453b14f79/docs/contracts/OTERYN_V2_NATIVE_REMEMBERED_DEVICE_SESSION_CONTRACT.md#classes-proof-and-one-family-enrollment-db-1).

The recovery-locator contract is the deliverable named in the implementation
packet, at `docs/contracts/OTERYN_GAME_RECOVERY_LOCATOR_PRODUCER_V1.md`
(renamed from `OTERYN_GAME_RECOVERY_LOCATOR_V1.md` on the owner's decision of
2026-12-09).

## Proposed dispositions

| Item | Proposed disposition | Game invariant checked | Notes and conditions |
|---|---|---|---|
| ADR 0045 | **ACCEPT-WITH-NOTES** | Platform may authorize only a bounded attempt; current Game authority alone creates or replaces gameplay control, with one linearized winner (`docs/architecture/FND-04_IDENTITY_GAME_SESSION_ADMISSION_CHARACTER_LEASE_CONTRACT.md:13-19`). Game keeps `RuntimeScopeAuthority`, `GameSessionId` and `connection_generation` distinct (`ibid.:74-90`). | Accept the additive protocol 3 design, purpose-separated recovery key, evidence-only recovery routing and distinct per-channel routes for testing/pre-production. A locator, endpoint or handle never becomes Game authority. Production and channel transitions remain outside this acceptance. Device binding remains a blocker beyond testing. |
| Gateway login contract §19 | **ACCEPT-WITH-NOTES** | Fresh admission and recovery remain separate profiles with no silent reinterpretation (`docs/architecture/FND-04_IDENTITY_GAME_SESSION_ADMISSION_CHARACTER_LEASE_CONTRACT.md:130-136`). The recovery grant omits `channel_id` and other placement authority (`docs/contracts/FND-04_REAUTHENTICATED_RECOVERY_GRANT_PROFILE_V1.md:150-154`), while Game resolves current placement (`ibid.:301-311`). | Accept the protocol 3 and recovery issuance contract for testing/pre-production. The response's `channel_id` and endpoint are routing evidence only. The three keys are `antica`, `obscura` and `pythera`; `WorldId` and `ChannelId` remain separate. Protocol 2 remains unchanged. |
| G1 recovery locator producer | **ACCEPT-WITH-NOTES** | Runtime evidence is accepted only from the latest assigned node and matching ownership generation (`docs/contracts/OTERYN_GAME_NATIVE_RUNTIME_STATUS_PRODUCER_V1.md:114-119`). Character control transitions retain one linearized Game winner (`docs/architecture/FND-04_IDENTITY_GAME_SESSION_ADMISSION_CHARACTER_LEASE_CONTRACT.md:13-19`), and reconnect authority retains `connection_generation` and `ControlLossEpoch` (`ibid.:40-56`). | Accept the producer contract recorded in `docs/contracts/OTERYN_GAME_RECOVERY_LOCATOR_PRODUCER_V1.md`. The placement transaction must write the latest per-Character outbox state under the Character guard, `RuntimeScopeAuthority` generation, `connection_generation`, `ControlLossEpoch` and Character session-generation fence. Delivery is evidence-only, asynchronous and never gates a placement COMMIT. Implementation is authorized for testing and pre-production by the owner decision of 2026-12-09. |
| G2 fresh-authentication clarification | **ACCEPT-WITH-NOTES** | The Game profile requires that Platform freshly authenticated the AccountId but expressly does not make Platform evidence proof of Game session, placement, controller health or runtime authority (`docs/contracts/FND-04_REAUTHENTICATED_RECOVERY_GRANT_PROFILE_V1.md:13-24`). Recovery COMMIT revalidates the current Game fences and consumes the nonce only on success (`ibid.:343-363`). | Accept “freshly authenticated” as including the Platform device-bound handle described by §19 and DB-1: created from a committed fresh ticket redemption, bounded by the live family and security generations, and proven on each recovery request by the bound device key. Game consumes only the signed recovery grant; it never receives or interprets the handle, family bearer or device proof. This reading does not weaken any Game revalidation. |
| DB-1 device key and session class | **ACCEPT-WITH-NOTES** | Credentials, proofs, nonces, private keys and private fence values do not enter ordinary telemetry (`docs/architecture/FND-04_IDENTITY_GAME_SESSION_ADMISSION_CHARACTER_LEASE_CONTRACT.md:138-145`). Recovery and fresh entry remain purpose-separated (`docs/contracts/FND-04_REAUTHENTICATED_RECOVERY_GRANT_PROFILE_V1.md:26-35`). | Accept the session/remembered classes, one-family enrollment, fixed Ed25519 family key and ticket-family binding as the Platform prerequisite for recovery. Session material remains process-memory-only with the 12-hour ceiling; remembered persistence remains explicit opt-in. This does not accept production rollout, and recovery beyond testing remains blocked on the complete device-binding path and its independent security review. |

## Cross-check conclusions

- **Authority stays in Game.** Platform chooses a routing target and issues a
  bounded recovery attempt; Game still resolves ownership, World, actor,
  session, controller, placement and runtime authority before COMMIT.
- **World and Channel remain distinct.** A locator carries both identifiers.
  The `channel_id` identifies the committing scope and is never promoted into
  the recovery grant. The named channel keys are deployment/display registry
  facts, not interchangeable identifiers.
- **Session-generation fencing is unchanged.** The G1 write is a consequence
  of an already-authorized placement transaction and succeeds or rolls back
  with it. The reporter cannot create a placement or advance a Game fence.
- **Failure is denial, not retargeting.** Ordinary delivery lag may leave no
  accepted usable locator entry, including an entry ignored because its account
  differs from the handle account; the contract records bound-channel fallback
  as routing evidence in those cases. An undelivered update does not
  invalidate an existing accepted entry: Platform keeps using that entry as
  the routing target; stale routing is rejected by Game. A conflicted or
  unusable locator cannot authorize a substitute channel. Fallback never
  bypasses issuance, current readiness, or Game's ownership, session, placement
  and runtime checks. Unverifiable ownership is distinct from delivery lag and
  remains an open sign-off question below.

## Sign-off

| Role | Decision | Name/date |
|---|---|---|
| Game architect | ACCEPT (owner acting as architect) | Game owner, 2026-12-09 |
| Game owner | ACCEPT, testing and pre-production only | Game owner, 2026-12-09 |

The owner's words, answering the batched sign-off questions:
„Masz zgody na to co wyżej pytałeś” (“You have the consents you asked for above”). The same
decision fixes the locator numeric bounds at `1..=2^53−1`, keeps every
non-success response unacknowledged without parsing its body, renames the
locator contract and leaves open gap 4 to Platform.

## Open gaps

1. **Resolved (2026-12-09):** both sign-off rows are completed by the Game owner.
2. G1 implementation, resource-limit registry rows, cross-repository lock and
   runtime tests are not part of this documentation step; the implementation
   follows in its own PR under the owner decision.
3. Production enablement and Game channel-transition behavior require separate
   authority and are not resolved here.
4. Left to Platform by the owner (2026-12-09); it does not block the Game
   producer. Platform must reconcile the apparent tension between Gateway
   contract §19.4 step 4, §19.6.3 item 5 and §19.6.4 over whether
   bound-channel fallback is available while ownership is unverifiable. This
   record does not assert the missing Platform interpretation; any fallback
   remains subject to issuance, readiness and every Game-side check.
