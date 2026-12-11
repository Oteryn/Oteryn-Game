# Generic server modal v1 (CGMECH T159 / O040)

Game owns dialog content, identities, choices and accepted answers. The client only
presents the descriptor and returns opaque control ids. A modal answer grants no
authority: its rule callback must use the existing fenced gameplay owner.

Capability 450 supplies commands 736 (query), 737 (answer), and 6196 (start a
Hireling Store selection).
The transport uses the existing gated command envelope; no legacy frame changes.

## Request

The legacy query has an empty payload. A query with exactly one byte `01`
(`QUERY_WITH_TERMINAL_REPLY`) opts this physical connection into terminal modal
acknowledgements. Other query payloads are invalid. An accepted opt-in is retained
until that connection closes; later empty queries do not revoke it. A new client
may fall back to empty queries after an old server explicitly rejects `01`.
Transport failure, malformed replies and unknown outcomes do not confirm opt-in.

An answer is a little-endian nonzero u32 dialog id,
a u8 button id, and a u8 choice-present flag. Flag 0 ends the payload; flag 1 is
followed by the u8 choice id. Other flags and trailing bytes are invalid.

The current connection owner must verify the exact pending dialog and both ids.
An ordinary button requires a listed choice when choices exist. The declared
cancel button may be selected without a choice. A stale or unknown answer has
no effect. Reconnection must not inherit a prior connection's pending dialog.

## Reply

The first byte discriminates: 0 means no dialog; 1 precedes a dialog descriptor;
2 precedes an accepted answer encoded as above. For an opted-in connection only,
3 precedes the same exact answer and confirms that its rule committed a terminal
logout (`AnsweredAndLoggedOut`). No reply permits trailing bytes.

The client recognizes a terminal acknowledgement only with `Accepted` status,
an accepted opt-in and an exact match to its pending answer. It then ends play as
`LoggedOut` before further commands or socket reads. Cancel, refused/unknown
answers, mismatched replies and ordinary tag 2 never imply logout. Legacy
connections receive only tags 0 through 2; terminal rules are unavailable to them.

A descriptor contains, in order: u32 dialog id, title, message, choice list,
button list, cancel-button-present flag and optional u8 cancel id, then an
image-present flag and optional image. Integers are little endian. Strings have
a u16 byte length followed by UTF-8. Lists have a u8 count followed by u8 id /
string pairs. Presence flags accept only 0 and 1.

Bounds: title and labels 256 bytes, message 8192 bytes, 32 choices, 8 buttons.
The id is nonzero, the button list is nonempty and ids are unique within each
list. Text is nonempty and contains no NUL. A declared cancel id must name a
button. Images carry u16 width / height and exactly width * height * 4 RGBA
bytes; both edges are 1..96. The complete reply is at most the existing 64 KiB command-result budget. Inline pixels
are data, never a URL or executable content.

## Rules and bed skill selection

The connection hub retains one typed rule selection: the existing Hireling
Store request or the exact bed placement, revision and current item fence. A rule offer cannot
replace another pending dialog. Query returns the same descriptor until a
validated answer finishes it. Completed answers replay the same acknowledgement
without invoking a rule again. The root is the physical connection's registered
`(GameSessionId, connection_generation)` and is discarded on disconnect.

With capabilities 11 and 450 selected and terminal replies opted in, ordinary USE of a native House bed
offers **Choose a Skill**. The producer accepts a resolved map item handle or
the ordinary static `WorldObjectTarget` from the map snapshot. It proves the
current House actor, exact lease/scope/connection fence, bundle and reset,
visible reciprocal bed pair in that House, and adjacent same-floor position.
Static targets must also carry the current object revision. The retained
placement, revision and session fence come from that server proof, never from the answer.
Both offer and callback use the same immutable base plus durable House decoration
facts as the House map snapshot, including bed-kit definition changes and revisions.
This path works without the separate Hireling capabilities.

Choices preserve the source order: Axe, Club, Distance, Fist, Magic Level and
Sword, each paired with Shielding. Okay requires a listed skill; Cancel has no
gameplay effect. USE returns the existing `BedChooseSkill` disposition. The
native modal client discovers the descriptor through its existing five-second
query polling and submits command 737 with the opaque dialog/button/choice ids.

Okay calls the same native sleep owner as command 31. At the callback turn it
requires the original offer's complete item fence, so a House handoff cannot
authorize an old dialog in a new session. It rechecks the retained revision,
current bed pair and distance, Premium, combat
logout locks, current transport/session/character fences, and House custody.
The durable transaction owns ACL and bed occupancy checks and atomically saves
the final rest state, reserves the canonical bed head, records the sleep receipt,
and releases the session. A proved refusal leaves the selection available for
correction or cancellation. An uncertain durable result closes the connection
without a false refusal or acknowledgement. A known committed release sends
the typed terminal modal acknowledgement and ends as a clean logout; final socket-write failure
still ends as logout and cannot start another control-loss transition.

Rule source: Crystal `201189f871d23597b82caf88fd611454a2ddefb8`,
`src/game/game.cpp:261-272,10912-10990`, defines the six choices, Okay/Cancel,
and the selected-skill callback to native bed sleep. The reciprocal pair and
House ownership rules remain those of the existing bed owner documented from
`src/items/bed.cpp:91-100,112-175` at the same pin. This is OTS compatibility
evidence (`OTS_HYPOTHESIS_ONLY`), without adding a new training rule or reward.

## Hireling Store selection

Command 6196 uses the command 185 Store purchase request and optional Hireling
customization encoding. It requires selected capabilities 450, 154 and 250 and
the exact current connected actor. Only the admitted Hireling rename and sex-change
offers are accepted. Rename can supply a valid name without a Hireling identity.
A session that selected 490 can also omit the customization and collect the name
in a server dialog. Sex change supplies no customization. The quote and purchase-request UUID are
retained unchanged until the answer. No debit or reservation occurs at this step.
The client retains its confirmed request until a terminal reply. Opening the
selector preserves the purchase UUID.

A successful response is a modal descriptor with Select and Cancel buttons.
On initial checkout the server maps choice ids to the player's bounded owned
Hireling list. If the purchase UUID already has a reservation for a Hireling,
the selector offers only that original identity. Repeating the same pending
request returns the same descriptor. A different request cannot replace it.
Query 736 returns the pending descriptor.

With capability 753 selected, if the fenced read finds neither a Hireling
target nor a purchase journal for this character and UUID, command 6196 returns
`Rejected` with the existing Store purchase result `OfferUnavailable` (code 3,
with no order or operation fields). The client then releases the saved confirmation.
Without 753 the refusal has an empty payload. An empty rejection or unknown
outcome leaves the saved confirmation retryable.

Cancel (button ID 2) closes the selector. With capability 753 selected, Select
uses button ID 3 when the fenced read, serialized with checkout for the same
purchase UUID, proved the Store purchase journal absent for this character.
Select uses button ID 1 otherwise, including for peers without 753. Both Select
IDs use the existing dialog and answer encodings. For a restored confirmation, an acknowledged
Cancel releases the saved request only when the current selector supplied the
proof and the client has not attempted Select since then. An attempted Select
invalidates the proof, and an existing journal covers reserved, committed and
terminally refused checkouts.
Select resolves the stored identity and invokes the ordinary command 185 purchase
owner, which rechecks the quote, ownership, lamp state, session fences, purchase
mode and funds. Its existing purchase UUID and receipts prevent repeated debit or
delivery. An uncertain result keeps the exact submitted answer retryable. A
decoded terminal result acknowledges the answer, and the next query presents the
purchase result as an informational dialog. Disconnect discards pending connection
state and preserves purchases retained by the durable Store owner.

With 490 selected, a rename request omitting both customization and the base
request's name field opens a single-line text dialog with a 3–18 byte bound.
Cancel clears it. Continue checks the name with the existing Hireling name
rules, acknowledges the checked 737 answer and makes the Hireling selector
available through query 736. The same answer can recover its acknowledgement
while the selector is pending. An invalid name leaves the prompt available for
correction. The first step retains the original quote and purchase-request UUID
and performs no Store purchase. Without 490, a rename request still requires
the name in the Hireling customization field.

Rule sources: `docs/reference/tibia-manual/interface.md` (official interface
capture, 2026-09-28) and `products.md:115-119` (Hireling name and sex services).
Crystal `201189f871d23597b82caf88fd611454a2ddefb8`,
`data/libs/systems/hireling.lua:676-708` defines choices and Select/Cancel;
`data/modules/scripts/gamestore/init.lua:1914-1975,1981-2020` requests a missing
name before selection, consumes the selected Hireling for rename and sex change
and refuses an active Hireling. Canary
`47dfd51f45280a59a1d3e50ba7edd573d7234446` has the same selection helper.
The OTS callback behavior is compatibility evidence (`OTS_HYPOTHESIS_ONLY`);
the official manual owns the service semantics. Exercise rewards and GM teleport
are outside this slice: the former needs the donor's reward eligibility producer;
the latter already exists behind `staff-tools-v1.md`'s off-host signature over a
canonical request containing the exact destination Character. Selecting another
target cannot reuse that signature, and Game cannot mint a new signing authority.

## Validation

`server_modal_wire_round_trip_validates_choices_buttons_and_image_bounds` covers
choice/button identity, optional cancellation, image length, duplicate controls,
canonical flags and trailing data. End-to-end transport evidence belongs to the
client-gap rows when the owner and native UI are connected.

`server_modal_hireling_store_selection_dispatches_cancel_rename_and_sex_once`
drives the real connection dispatcher and PostgreSQL Store owner, including
cancellation, duplicate answers, an uncertain Platform response and V1 reply
bytes for a connection without 490.
`server_modal_hireling_rename_collects_name_before_purchase` covers the input
dialog, correction, cancellation, exact acknowledgement replay and the single
Store purchase after Hireling selection.
`store_hireling_confirmation_queues_server_modal_selection` drives the native
Store confirmation into the play queue. `store_hireling_without_identity_requests_server_choice_before_purchase`
covers the frozen quote retry and capability fallback.

`server_modal_bed_rules_keep_exact_source_and_require_listed_skill`,
`server_modal_rule_cancel_replay_and_connection_generation_are_isolated`, and
`server_modal_proved_bed_refusal_allows_cancel_without_abandoning_uncertain_answer`
cover pending selection identity, listed controls, exact retry, cancellation,
and connection isolation. `server_modal_terminal_reply_and_query_opt_in_are_exact`
checks canonical query options and both acknowledgement encodings.
`server_modal_terminal_rules_require_connection_opt_in_and_replay_exactly`
checks that legacy queries cannot expose terminal rules, opt-in is connection
scoped and the terminal receipt replays unchanged.
`server_modal_house_reply_keeps_terminal_receipt_and_unknown_close` verifies
that House result encoding preserves the terminal modal receipt and closes an
uncertain callback without manufacturing a success or refusal.
`c10_production_bed_sleep_logout_fresh_login_saved_rest_postgres`
uses its genuine native House admission, without Hireling capabilities, to drive
the map snapshot's static USE target, legacy refusal and opt-in, stale revision refusal, query/replay,
invalid choice, Cancel/replay with zero sleep receipts, then a new selection and
the acknowledged clean logout. Its existing transaction rollback, released claims,
canonical bed head, saved rest and fresh-admission wake assertions remain in force.

## Dialog input and answer value (capability 490)

Capability 490 `SERVER_MODAL_INPUT_V1` requires 450. Sessions without it send
and receive byte-identical V1 payloads.

Every dialog descriptor sent to a selected connection is followed by an input
block: `kind:u8` (0 none, 1 amount, 2 single-line text, 3 multi-line edit). For
kinds 1–3 it continues with `minimum:u32le, maximum:u32le` and the initial
value. A value is `0` (none), `1` followed by `amount:u64le`, or `2` followed by
`len:u16le` and UTF-8 text. For an amount the limits bound the number; for text
they bound its byte length, with `maximum` at most 1024
(`MAX_INPUT_TEXT_BYTES`). Text never contains NUL, and single-line text never
contains CR or LF. An initial value matches the kind and lies within the
limits (an initial text may be shorter than `minimum`). Other replies (tags 0,
2, 3) are unchanged.

A selected connection's answer (command 737) is the V1 answer followed by a
value as above and `dont_show_again:u8` (0 or 1); the payload is at most 1035
bytes, the command 737 registry bound. The hub checks it against the pending
dialog before the V1 answer reaches the dialog's owner: the declared cancel
button carries no value, a dialog with input requires a value the input
accepts, and a dialog without input takes none. An uncertain submission's
retry must repeat the same value and choice. The owner receives the checked
value and the "don't show again" choice with its selection. A connection
without 490 is never offered an input dialog.

The Hireling rename name prompt uses `offer_rule_with_input`. The subsequent
Hireling selector and the Bed rule dialog use input kind 0.
`server_modal_input_value_reaches_the_owner_only_when_checked` covers the hub
checks and the delivered value.
