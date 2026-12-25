# Gameplay mutation qualification

Run `tools/qualification/mutants/run.sh --check` from the repository root to test
the packages in `baseline.json`. The check fails on any increase in
non-equivalent misses, incomplete results, a timeout, or a stale exclusion.

Run `tools/qualification/mutants/run.sh --shards 2 housing economy` to measure
selected packages. Omit package names in measure mode to run the complete
gameplay selection, including the content callbacks and quests. Shards of a
package run concurrently. Each shard mutates a scratch copy and runs the
mutated package's own Cargo tests. Set `TMPDIR` to
a disk with space for one workspace copy and build per shard. The script requires
Python 3, Bash, GNU timeout and the repository Rust toolchain. It installs the
pinned cargo-mutants release with its locked dependencies when needed.

Every run prints a private output directory containing `summary.json` with
per-crate and per-file counts, plus upstream logs and diffs by shard. Keep the
run directory outside Git. Use its raw counts to review misses, timeouts and
compiler-rejected mutations. Add baseline entries from `ratchet_missed` after
a completed package run and triage. Lower an existing entry when the count
falls.
An equivalent mutant can be recorded in `exclusions.json` as a package suffix,
the exact upstream mutant name, and a one-line reason. The tool still runs each
excluded mutant and rejects the entry once it stops surviving.
