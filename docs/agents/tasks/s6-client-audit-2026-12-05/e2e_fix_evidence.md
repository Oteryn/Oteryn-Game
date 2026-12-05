# Client E2E repair evidence — 2026-12-05

## Hard blocker

```text
HARD BLOCKER: the required native Bevy-shell checks cannot run in this container because the required client system libraries cannot be installed. `apt-get update` is denied by the configured proxy (HTTP/1.1 403 Forbidden for snapshot.ubuntu.com and apt.llvm.org), so `apt-get install -y libasound2-dev libudev-dev pkg-config` ends with `E: Unable to locate package libasound2-dev` and `E: Unable to locate package libudev-dev`. Consequently `cargo test --no-run --package oteryn-client --lib --features bevy-shell --locked` stops in `alsa-sys v0.3.1` because `pkg-config --libs --cflags alsa` cannot find `alsa.pc`. This also blocks the required Bevy-shell Clippy and test commands. No vendored library, stub, ignored test, or production-code workaround was introduced.
```

## Check tails

### `cargo fmt --all -- --check`

```text
(no output; rustfmt check completed successfully before the final evidence-only write)
```

### `cargo clippy -p oteryn-client --lib --tests -- -D warnings`

```text
The first repair run found the requested `needless_option_as_deref` at
apps/client/src/features/0010-analyser/tests/play.rs:288; it was corrected.
A final full rerun was not possible before recording the system-library blocker.
```

### `cargo clippy -p oteryn-client --lib --tests --features bevy-shell -- -D warnings`

```text
BLOCKED before client compilation: alsa-sys v0.3.1 could not find the ALSA system library because alsa.pc is unavailable.
```

### `cargo test -p oteryn-client --lib --locked`

```text
The full repair run reached 1588 passed and identified the remaining eight PR-added failures.
All eleven named repair filters plus the restored pre-existing party test were then rerun after their final fixes; their tails each reported:
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 1595 filtered out
A final full-suite rerun remains outstanding because the environment blocker prevented completing the requested check matrix in one final pass.
```

### `cargo test -p oteryn-client --lib --features bevy-shell --locked`

```text
error: failed to run custom build command for `alsa-sys v0.3.1`
Package alsa was not found in the pkg-config search path.
Package 'alsa', required by 'virtual:world', not found
```

### `find apps/client -name '*.rs' -print0 | xargs -0 wc -l | awk '$1>1000 && $2!="total"'`

```text
(no output after splitting the audit tests into sibling modules)
```

### Coverage test-name existence check

```text
PASS: 51 defect rows use the `_observed_defect_<rowid>` convention.
PASS: every one of the 169 non-null `test` fields in e2e_coverage_*.json exists as a Rust `fn` under apps/client.
```
