# W19a

- NOT FIXED — `crates/gameplay/durability/src/durability/item_craft.rs:387`. Opening a nested Small Reward Box (39704) should return `Committed` and put all eight items in the player's main backpack. The framed PostgreSQL case returned `NothingToUse` after the player opened the parent container. The nested-source check accepts only legacy rules, and `apps/game-server/migrations/0881_event_container_craft.sql:91` only allows legacy receipt recipes for nested sources. Supporting the current reward-bag recipe requires a migration.
