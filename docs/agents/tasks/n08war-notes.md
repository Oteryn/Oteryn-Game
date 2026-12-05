# n08war item 38 notes

Item 38 cannot be implemented additively on the wire yet because durable storage has only one
shared `stake_gold` value for both Guilds. The declaration writes that one value in
`crates/gameplay/durability/src/durability/guild_war.rs`, and the schema defines only that column
in `apps/game-server/migrations/3554_guild_war_escrow.sql`. Independent declaring and opposing
stakes need a storage change before two authoritative values can be exposed.
