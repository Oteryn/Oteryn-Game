# Wave 3b coverage fill

## C20B death item settlement

- `crates/gameplay/durability/src/durability/player_death_items.rs:359` — Expected the writer to refuse an equipped item absent from the death receipt’s selection, preserve custody, and keep respawn pending. The writer accepted the helmet drop because the selection only filtered the optional custody join. Fix commit `7179ef3f9d5735cad48b1d3e07dffa36475b2290`.

## C20D respawn placement

- `crates/gameplay/durability/src/durability/character_death.rs:362` — Expected the placement owner to refuse an occurrence without a death receipt and an older occurrence while a newer respawn is pending. Both calls returned `true` before the fix. Both PostgreSQL regressions passed with `4020607e99dae07bb76f6f48beab7cb98d55f850`.

## I03 item LOOK replay

The PostgreSQL case replays LOOK before and after custody changes. The original response should replay while custody is current, and the retained inscription must be withheld once custody is stale.

## I06 corpse expiry and map handles

The lane observed StaleState from USE on the domain-17 corpse instance handle. The domain-1 corpse route used only entity keys, and retirement sent a map removal without clearing an open map corpse panel. CI must reproduce the original refusal and verify the subsequent open, retirement, and native replay assertions.
