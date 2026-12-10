# Wave 3b coverage fill

## C20B death item settlement

- `crates/gameplay/durability/src/durability/player_death_items.rs:359` — Expected the writer to refuse an equipped item absent from the death receipt’s selection, preserve custody, and keep respawn pending. The writer accepted the helmet drop because the selection only filtered the optional custody join. Fix commit `7179ef3f9d5735cad48b1d3e07dffa36475b2290`.

## C20D respawn placement

- `crates/gameplay/durability/src/durability/character_death.rs:362` — Expected the placement owner to refuse an occurrence without a death receipt and an older occurrence while a newer respawn is pending. Both calls returned `true` before the fix. Both PostgreSQL regressions passed with `4020607e99dae07bb76f6f48beab7cb98d55f850`.

## I03 item LOOK replay

The PostgreSQL case replays LOOK before and after custody changes. The original response should replay while custody is current, and the retained inscription must be withheld once custody is stale.

## I06 corpse expiry and map handles

The lane observed StaleState from USE on the domain-17 corpse instance handle. The domain-1 corpse route used only entity keys, and retirement sent a map removal without clearing an open map corpse panel. CI must reproduce the original refusal and verify the subsequent open, retirement, and native replay assertions.

## M09 gathering, fishing and skinning

- `crates/gameplay/dispatch/src/gameplay_transport/item_craft.rs:701` selected sewer nails by location alone. At draw 10,000 with both bait types carried, the ordinary rod returned `NothingToUse` instead of `Committed` with one worm spent and one fish minted. Fixed and verified against PostgreSQL in `06a3110410c67ff43061c007b4d8377a346a193c`.

- `crates/gameplay/durability/src/durability/item_craft.rs:1143` omitted achievement progress after durable corpse skinning. Both the competing-command and interrupted-settlement tests committed one leather and observed Skin Deep at 499 instead of 500. Both passed against PostgreSQL with the fix in `eaf0d01c4b3553020c4044e723c14e5fa69918dd`, reaching 500 exactly once.

- `crates/gameplay/dispatch/src/gameplay_transport/item_craft.rs:512` returned an unresolved command when an unsupported tool or target reached the Ground sculpture check. The skinning wire test expected `NothingToUse` and observed `command_receipt_unresolved` followed by early EOF. The PostgreSQL capture and replay passed with fix `8ea8e3d78d10a5e91405b2eac6b5c88adfc27897`, returning `NothingToUse` for the wrong stake and spent corpse.
