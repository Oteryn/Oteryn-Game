# W01c defects found by PostgreSQL wire replay

- `crates/gameplay/dispatch/src/gameplay_transport/monster_profile_cycle/physical_spell.rs:509` — A settled Hunter arrow should publish one projectile (client ID 3) and one HP delta. The connection published one HP delta and zero presentation batches. Fix `6c915e7e285b12646424f40ea18e44c48c9085d3`.
- `crates/gameplay/dispatch/src/gameplay_transport/monster_profile_cycle/source_items.rs:70` — A committed Fire Elemental field should invalidate the existing ground projection so the connection can publish the field. The source Item owner confirmed the durable occurrence, but the connection retained the pre-cast ground view and the replay timed out. Fix `d09af49e1d878c421cf17668161581b0c3dae0d4`.
