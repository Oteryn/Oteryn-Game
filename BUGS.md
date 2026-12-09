# C16c findings

- `crates/gameplay/dispatch/src/gameplay_transport/spell_presentation_publisher.rs:684` — Expected a magic-blue presentation frame after a committed Animate Dead cast. The live PostgreSQL test received the committed reply and then hit EOF while waiting for the effect. The capture loop forwarded only sounds. The C16c publication fix is `f8ac56ef3f5fb6c148375d20f347e3be2145d951`. Verification pending.
