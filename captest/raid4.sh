#!/bin/bash
# Raid effect loop: red run of the new pass-count case on the old loop, then the raid cases,
# clippy and fmt on the new one. Builds only the raid test files.
set +x; cd /home/user/Oteryn-Game
O=/tmp/capout; mkdir -p $O; SRC=${CAP_SRC:-/tmp/capsrc}
N=8e6d036a30341c45881f7acdcc77876a67d1bbd6; OLD=f132b688af1e5c3b6619a395c98468cc2f7f7e53
[ "$(git rev-parse HEAD)" = $N ] || { echo "wrong checkout"; exit 1; }
python3 $SRC/filter_build.py || exit 1
D=crates/gameplay/dispatch/src/gameplay_transport
P=gameplay_transport::monk_save::postgres_tests::
export CAP_KEEP=raid_live,f_w04_query,worker_liveness_inventory
export CARGO_BUILD_JOBS=1 CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_TERM_COLOR=never
export CARGO_PROFILE_DEV_CODEGEN_UNITS=256 CARGO_PROFILE_TEST_CODEGEN_UNITS=256
export OTERYN_DISPATCH_PG_UNITS=separate OTERYN_DISPATCH_PG_SHARD=2/2
docker info >/dev/null 2>&1 || { (dockerd >/tmp/dockerd.log 2>&1 &); for i in $(seq 40); do docker info >/dev/null 2>&1 && break; sleep 1; done; }
pw=$(head -c 18 /dev/urandom | base64 | tr -dc A-Za-z0-9)
docker rm -f cap-pg >/dev/null 2>&1
docker run -d --rm --name cap-pg -e POSTGRES_USER=oteryn_test_admin -e POSTGRES_PASSWORD="$pw" -e POSTGRES_DB=postgres -p 127.0.0.1::5432 postgres:18.6-bookworm@sha256:bbf83594798e144bff365a9c191c5d779f181fb3135902064ab8ff11918020fc -c max_connections=300 >/dev/null || { echo PG_FAIL; exit 1; }
port=$(docker port cap-pg 5432 | sed 's/.*://;q')
for i in $(seq 60); do docker exec cap-pg pg_isready -q -h 127.0.0.1 -U oteryn_test_admin && break; sleep 1; done
export OTERYN_TEST_POSTGRES_ADMIN_URL="postgresql://oteryn_test_admin:$pw@127.0.0.1:$port/postgres"
docker exec cap-pg postgres --version
T="cargo test --locked -p oteryn-gameplay-dispatch --features test-support --lib"
show() { echo "$1 rc=$2 $(grep -a '^test result' $O/$1.txt) $(grep -aE '^error|signal:' $O/$1.txt | head -5 | tr '\n' ' ' | cut -c1-400)"; grep -aA2 'panicked at' $O/$1.txt | cut -c1-300 | head -30; }
git checkout -q $OLD -- $D/raid_live.rs $D/raid_live_tests.rs
$T -- --test-threads=2 --nocapture ${P}f_w04_query:: > $O/red.txt 2>&1; show red $?
git checkout -q $N -- $D/raid_live.rs $D/raid_live_tests.rs
$T -- --test-threads=2 --nocapture ${P}raid_live:: ${P}f_w04_query:: ${P}worker_liveness_inventory:: gameplay_transport::raid_live:: > $O/green.txt 2>&1; show green $?
docker rm -f cap-pg >/dev/null 2>&1
cargo clippy --locked -p oteryn-gameplay-dispatch --features test-support --all-targets -- -D warnings > $O/clippy.txt 2>&1; show clippy $?
git checkout -q -- crates/gameplay/dispatch/build.rs
cargo fmt --all --check > $O/fmt.txt 2>&1; echo "fmt rc=$?"
git status --short | head -5
echo RUN_END
