# Coverage after tests

| Owned crate | Baseline | After |
| --- | ---: | ---: |
| characters | 26/27 (96.30%) | 27/27 (100%) |
| character-recovery-fence | 22/23 (95.65%) | 23/23 (100%) |
| admission-evidence | 2/21 (9.52%) | 21/21 (100%) |

The counts use the same source declarations as [the baseline](covp1-before.md). For each package, `cargo llvm-cov --locked -p <package> --lib --lcov --output-path <file>` collected the unit tests. A second invocation with `--test integration --no-clean` added the integration tests to the same profile. The combined LCOV records are in `/tmp/after.lcov`.

The tests use the public APIs of the owned crates. The live callers include durability's bootstrap audit write (`crates/gameplay/durability/src/durability/character_authority/bootstrap_character.rs:133`), offline administration's retained seal read (`apps/game-server/src/node/offline_admin/character.rs:156`), and native admission transport's wire codec calls (`crates/gameplay/native-admission-source/src/lib.rs:178` and `:180`). Formatting the decoded authority exercises the hand-written `Text` debug implementation used in response diagnostics, including the response assertions in `apps/game-server/tests/integration_rest/admission_evidence_wire.rs:490`.

## DEAD CODE

None among the baseline gaps.

## UNREACHABLE error arms

- `crates/gameplay/admission-evidence/src/lib.rs:145` — `Text::as_str` cannot receive invalid UTF-8 through the public API. The parser validates its bytes before exposing a `Text`.
- `crates/gameplay/admission-evidence/src/lib.rs:255` — The final UTF-8 conversion in `encode_request` cannot fail. The output contains ASCII delimiters and escapes or complete UTF-8 encodings of Rust `char` values.
- `crates/gameplay/admission-evidence/src/lib.rs:492` — The lookup for an expected response binding cannot miss. The binding names are fixed by `Request::bindings` and each appears in `NAMES`.
- `crates/gameplay/admission-evidence/src/lib.rs:516` — A successful unpadded Base64 decode of 43 input bytes writes exactly 32 bytes. A malformed key fails in the preceding decode.

## Bugs found

None reproduced.

## Red-proof results

Each mutation compiled and failed the named test. The same test passed after the original body was restored.

| Test | Temporary mutation | Observed failure |
| --- | --- | --- |
| `fresh_account_request_preserves_json_string_bindings` | `Output::string` encoded newline as `\u000b` | The request differed from the expected newline escape `\u000a`. |
| `recovery_observation_decodes_bound_account_facts` | `boolean` inverted the decoded flag | The observation reported `allowed: true` for a source denial. |
| `seal_exposes_the_successor_retained_across_reopen` | `SealedCharacterRecoveryFence::record` returned a stale record | The accessor reported generation 1, a zero event ID, and issue time 0. The retained successor was generation 2 with its event ID and issue time 200. |
| `bootstrap_audit_payload_identifies_the_initial_active_character` | `encode_bootstrap` wrote revision 2 | The decoded initial event failed the revision 1 assertion. |

## Validation

The six coverage runs passed 59 tests in total. The existing opt-in creature cadence benchmark remained skipped. PostgreSQL preflight passed. The owned test targets exercise wire data, rule outputs, and retained filesystem state.

`cargo fmt --all --check` and Clippy with `--locked --all-targets -- -D warnings` passed for the requested scope.
