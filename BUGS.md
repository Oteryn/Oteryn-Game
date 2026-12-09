# C16c findings

- `crates/gameplay/dispatch/src/gameplay_transport/spell_presentation_publisher.rs:684` — Expected a magic-blue presentation frame after a committed Animate Dead cast. The capture loop forwards only sounds. Fix commit `f8ac56ef3f5fb6c148375d20f347e3be2145d951`. Temporarily suppressing only the C16c visual with presentation negotiated reproduced `Error: "deadline has elapsed"`. The published effect passed the exact effect and position assertions and produced the captured wire payload.

- `crates/gameplay/dispatch/src/gameplay_transport/native_companion_item_cast.rs:356` — Expected `RequirementNotMet` with 199 of the Rat’s required 200 mana. The live PostgreSQL case returned `TargetIllegal`. Fix commit `e7cb5cf906be8e8e031d147a427dff0656cbc220`. The PostgreSQL case passed with `RequirementNotMet` and unchanged mana, charges, and ownership.
