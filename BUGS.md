# E03 gold converters

- NOT FIXED — `crates/gameplay/dispatch/src/gameplay_transport/timed_item_clock.rs:221`. Crystal `201189f8`, `data/scripts/actions/items/magic_gold_converter.lua:35-47`, schedules the next automatic scan after 300 ms. The live PostgreSQL owner probe reported `expected 300 ms, observed 997..=1000 ms`. The 1,000 ms gate also schedules equipment checkpoints and quest timers. Matching Crystal requires separating the converter schedule from those mechanics.
