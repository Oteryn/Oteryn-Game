# Wave 3b coverage fill

## C20B death item settlement

- `crates/gameplay/durability/src/durability/player_death_items.rs:359` — Expected the writer to refuse an equipped item absent from the death receipt’s selection, preserve custody, and keep respawn pending. The writer accepted the helmet drop because the selection only filtered the optional custody join. Fix commit `7179ef3f9d5735cad48b1d3e07dffa36475b2290`.
