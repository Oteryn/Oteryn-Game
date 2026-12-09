# S13a bugs

- crates/gameplay/dispatch/src/gameplay_transport/ordinary_combat/prepare.rs:529 and crates/gameplay/dispatch/src/gameplay_transport/ordinary_combat.rs:916 (base). Protect Party should cast with the caster and the adjacent-floor member at distance 36, excluding the member at 37. Resolution selected two recipients, but lowering returned Rejected because it looked up the off-floor member in the same-floor combat bindings. Fixed by 74a8c015649d86803d52d15d4b0b8b4f7c02f88e.
