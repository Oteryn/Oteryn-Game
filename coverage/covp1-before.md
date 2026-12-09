# Coverage baseline

Base commit `1884bdb4911d30b20dd57b00f0ceea404d67f0b7`.

Ran `cargo llvm-cov --locked -p <package> --lib --lcov --output-path <file>` once per owned package and combined the per-package LCOV records in `/tmp/before.lcov`.

Counts use hand-written function declarations with bodies in production source. Demangled LCOV function entries are matched to their source declaration by path and line. Multiple instantiations of a declaration count once, and any nonzero instantiation counts as covered. Generated items, closures, test-only source and trait signatures without bodies are excluded.

## Unique source functions and uncovered declarations


### characters 26/27 96.30%

- `crates/gameplay/characters/src/character_authority_audit.rs:39 character_authority_audit::encode_bootstrap`

### character-recovery-fence 22/23 95.65%

- `crates/gameplay/character-recovery-fence/src/lib.rs:69 <SealedCharacterRecoveryFence>::record`

### admission-evidence 2/21 9.52%

- `crates/gameplay/admission-evidence/src/lib.rs:26 <Request>::recovery`
- `crates/gameplay/admission-evidence/src/lib.rs:31 <Request>::operation`
- `crates/gameplay/admission-evidence/src/lib.rs:43 <Request>::bindings`
- `crates/gameplay/admission-evidence/src/lib.rs:102 binding`
- `crates/gameplay/admission-evidence/src/lib.rs:105 authority`
- `crates/gameplay/admission-evidence/src/lib.rs:111 uuid`
- `crates/gameplay/admission-evidence/src/lib.rs:131 <Text as core::fmt::Debug>::fmt`
- `crates/gameplay/admission-evidence/src/lib.rs:144 <Text>::as_str`
- `crates/gameplay/admission-evidence/src/lib.rs:209 <Output>::string`
- `crates/gameplay/admission-evidence/src/lib.rs:236 encode_request`
- `crates/gameplay/admission-evidence/src/lib.rs:295 <Parser>::ws`
- `crates/gameplay/admission-evidence/src/lib.rs:304 <Parser>::byte`
- `crates/gameplay/admission-evidence/src/lib.rs:312 <Parser>::hex`
- `crates/gameplay/admission-evidence/src/lib.rs:327 <Parser>::text`
- `crates/gameplay/admission-evidence/src/lib.rs:376 <Parser>::literal`
- `crates/gameplay/admission-evidence/src/lib.rs:384 number`
- `crates/gameplay/admission-evidence/src/lib.rs:398 text`
- `crates/gameplay/admission-evidence/src/lib.rs:404 boolean`
- `crates/gameplay/admission-evidence/src/lib.rs:411 decode_response`
