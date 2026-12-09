# C18a defects

- `crates/gameplay/dispatch/src/gameplay_transport/ordinary_combat/prepare.rs:458` — A held opponent on another floor should return `TargetIllegal`. It returned `Rejected` after entering the same-floor sight calculation. Fixed in `e1a375771eea8486e9daf00fee058e1bbb812439`.
- `crates/gameplay/dispatch/src/gameplay_transport/ordinary_combat.rs:97` — An explicit Flame Strike against a legal held player should cast and record harm. Target resolution excluded the player and returned `TargetIllegal`. Fixed in `e1a375771eea8486e9daf00fee058e1bbb812439`.
