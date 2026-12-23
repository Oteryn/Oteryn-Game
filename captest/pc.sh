#!/bin/bash
# PC (WSL): check one repair head. HEAD_SHA is required. One build at a time, own containers and
# throwaway database only. Results: ~/oteryn-cap-pc/all.status, logs in out/.
set +x; umask 022
B=claude/happy-davinci-ijz3wy; W=~/oteryn-cap-pc
mkdir -p $W/out; cd $W || exit 1; chmod 755 out
exec 9>all.lock; flock -n 9 || { echo busy; exit 1; }
S=all.status; : > $S; say() { echo "$(date -u +%T) $*" >> $S; }
[ -n "$HEAD_SHA" ] || { say "HEAD_SHA missing"; exit 1; }
[ -d src/.git ] || git clone -q --reference-if-able ~/code/Oteryn-Game --dissociate --single-branch -b staging https://github.com/Oteryn/Oteryn-Game.git src || { say "CLONE FAILED"; exit 1; }
(cd src && git fetch -q origin "+refs/heads/$B-${BR:-capload}:refs/remotes/origin/$B-${BR:-capload}" "+refs/heads/$B-captest:refs/remotes/origin/$B-captest" && git checkout -qf "$HEAD_SHA") || { say "CHECKOUT FAILED"; exit 1; }
for f in cases.list filter_build.py; do git -C src show origin/$B-captest:captest/$f > $f; done
printf 'FROM rust:1.100.1-bookworm\nRUN apt-get update && apt-get install -y --no-install-recommends cmake pkg-config clang && rustup component add clippy rustfmt\n' | docker build -q -t capbuild-pc:1 - >/dev/null || { say "IMAGE FAILED"; exit 1; }
trap 'docker logs cappc-pg > out/pg.txt 2>&1; docker rm -f capbuild-pc cappc-pg >/dev/null 2>&1; say END' EXIT
docker rm -f capbuild-pc cappc-pg >/dev/null 2>&1
pw=$(head -c 18 /dev/urandom | base64 | tr -dc A-Za-z0-9)
docker run -d --rm --name cappc-pg --cpus 3 --memory 3g -e POSTGRES_USER=oteryn_test_admin -e POSTGRES_PASSWORD="$pw" -e POSTGRES_DB=postgres \
  postgres:18.6-bookworm@sha256:bbf83594798e144bff365a9c191c5d779f181fb3135902064ab8ff11918020fc -c max_connections=300 -c fsync=off -c synchronous_commit=off -c full_page_writes=off -c log_min_duration_statement=5000 >/dev/null || { say "DATABASE FAILED"; exit 1; }
for i in $(seq 60); do docker exec cappc-pg pg_isready -q -h 127.0.0.1 -U oteryn_test_admin && break; sleep 1; done
export OTERYN_TEST_POSTGRES_ADMIN_URL="postgresql://oteryn_test_admin:$pw@127.0.0.1:5432/postgres"
run() { # name, command...
  local n=$1; shift
  docker run --rm --name capbuild-pc --network container:cappc-pg --cpus 8 --memory 24g --memory-swap 28g -v $W/src:/src -v cappc-cargo:/usr/local/cargo/registry -v cappc-target:/target \
    -e OTERYN_TEST_POSTGRES_ADMIN_URL -e CAP_KEEP -e OTERYN_DISPATCH_PG_UNITS=separate -e OTERYN_DISPATCH_PG_SHARD=${SHARD:-2/2} -e GIT_CONFIG_COUNT=1 -e GIT_CONFIG_KEY_0=safe.directory -e GIT_CONFIG_VALUE_0=/src -e CARGO_TARGET_DIR=/target -e CARGO_BUILD_JOBS=4 -e CARGO_INCREMENTAL=0 \
    -e CARGO_PROFILE_DEV_DEBUG=0 -e CARGO_PROFILE_TEST_DEBUG=0 -e CARGO_TERM_COLOR=never -w /src capbuild-pc:1 "$@" > out/$n.txt 2>&1
  local rc=$?; say "$n rc=$rc $(grep -a '^test result' out/$n.txt | tail -1)"
  [ $rc = 0 ] || grep -aE '^error' out/$n.txt | head -4 | cut -c1-200 >> $S
  return $rc
}
say "HEAD $HEAD_SHA"
# Small crates first: a compile error stops the run before the expensive build.
run fmt cargo fmt --all --check || exit 1
export CAP_KEEP=$(sed 's/::.*//' cases.list | sort -u | paste -sd,)
(cd src && python3 ../filter_build.py)
P=gameplay_transport::monk_save::postgres_tests::; T="cargo test --locked -p oteryn-gameplay-dispatch --features test-support --lib"
run build $T --no-run || exit 1
run entities cargo test --locked -p oteryn-gameplay-entities --lib || exit 1
run durability cargo test --locked -p oteryn-gameplay-durability --lib -- --test-threads=4 holder publisher projection journal audit || grep -aq '^test result' out/durability.txt || exit 1
if [ -n "$RED" ]; then # the new test must fail when the read runs inside its caller again
  R=src/crates/gameplay/durability/src/durability/db_tests/holder_retry_tests.rs
  sed -i 's/\.run_read_as_task(|holder/.run(|holder/' $R; git -C src diff --quiet -- crates/gameplay/durability && { say "RED EDIT MISSING"; exit 1; }
  run red cargo test --locked -p oteryn-gameplay-durability --lib -- a_read_returns_the_holder
  say "  $(grep -aA1 'panicked at' out/red.txt | tr '\n' ' ' | cut -c1-250)"; git -C src checkout -q -- crates/gameplay/durability
fi
run cases $T -- --exact --test-threads=2 --nocapture $(sed "s/^/$P/" cases.list)
grep -a LANE_WAIT out/cases.txt >> $S
for t in $(sed -n '/^failures:$/,$p' out/cases.txt | grep -aoE "^    [A-Za-z0-9_:]+" | sort -u); do
  say "  $t"; n=alone-${t##*::}; run $n $T -- --exact --nocapture $t
  say "    $(grep -aA3 'panicked at' out/$n.txt | tr '\n' ' ' | cut -c1-300) $(grep -a '^Error' out/$n.txt | head -1 | cut -c1-200)"
done
if [ -n "$RED" ]; then # without the kept lane the step never ends; without the period every round reads
  D=src/crates/gameplay/dispatch/src/gameplay_transport
  sed -i 's/keep_lane: expected_generation.is_some(),/keep_lane: false,/' $D/paced_movement.rs; sed -i 's/now() + FIRING_DISCOVERY_PERIOD;/now();/' $D/raid_live.rs
  run red-dispatch $T -- --nocapture field_step_ends_while_other_owners an_idle_world_reads_its_raid_firings
  grep -aE -A2 'panicked at|^Error' out/red-dispatch.txt | head -8 | cut -c1-250 >> $S; git -C src checkout -q -- crates/gameplay/dispatch/src
fi
run lib $T -- --test-threads=4 gameplay_transport:: --skip $P
git -C src checkout -qf HEAD -- crates/gameplay/dispatch/build.rs; unset CAP_KEEP
run authority4 cargo test --locked -p oteryn-game-server --test character_authority_postgres -- --test-threads=1 --nocapture bootstrap_is_atomic_and_audit gpo_9_confiscation:: oramond_survey:: w05d_halloween_hare:: worldchg_ordered_use::
run clippy cargo clippy --locked -p oteryn-gameplay-entities -p oteryn-gameplay-durability --all-targets -- -D warnings
run clippy-lib cargo clippy --locked -p oteryn-gameplay-dispatch --lib --bins --examples -- -D warnings
for shard in 1 2 3 4; do SHARD=$shard/4 run clippy-tests-$shard cargo clippy --locked -p oteryn-gameplay-dispatch --tests -- -D warnings -A unused; done
run arch cargo run --locked -p oteryn-architecture-check -- workspace .
