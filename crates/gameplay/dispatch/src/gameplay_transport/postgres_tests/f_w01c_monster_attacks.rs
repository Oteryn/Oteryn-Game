//! W01c scenarios share one mounted test suite so all cases run in the same PostgreSQL shard.
#[path = "f_w01c_monster_attacks/f_w01c_melee_refusals.rs"]
mod f_w01c_melee_refusals;
#[path = "f_w01c_monster_attacks/f_w01c_reconnect.rs"]
mod f_w01c_reconnect;
#[path = "f_w01c_monster_attacks/f_w01c_retained_attack.rs"]
mod f_w01c_retained_attack;
#[path = "f_w01c_monster_attacks/f_w01c_spell_refusals.rs"]
mod f_w01c_spell_refusals;
#[path = "f_w01c_monster_attacks/f_w01c_spell_replay.rs"]
mod f_w01c_spell_replay;
