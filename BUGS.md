# C16c findings

- `crates/gameplay/dispatch/src/gameplay_transport/spell_presentation_publisher.rs:684` — Expected a magic-blue presentation frame after a committed Animate Dead cast. The capture loop forwards only sounds. The first live test could not establish the missing effect because its fixture omitted the dynamic presentation offer. The C16c publication fix is `f8ac56ef3f5fb6c148375d20f347e3be2145d951`. Verification pending.
