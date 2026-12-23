#!/bin/bash
# The 28 cases only: builds the test files that hold them and nothing else, so the compiler needs
# less memory. No swap, no system change. Restores build.rs at the end.
set +x; cd /home/user/Oteryn-Game
O=/tmp/capout; mkdir -p $O; SRC=${CAP_SRC:-/tmp/capsrc}
python3 $SRC/filter_build.py || exit 1
P=gameplay_transport::monk_save::postgres_tests::
export CARGO_BUILD_JOBS=1 CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_TERM_COLOR=never
export CARGO_PROFILE_DEV_CODEGEN_UNITS=256 CARGO_PROFILE_TEST_CODEGEN_UNITS=256
export OTERYN_DISPATCH_PG_UNITS=separate OTERYN_DISPATCH_PG_SHARD=2/2
echo "head $(git rev-parse HEAD) cases $(wc -l < $SRC/failed.list)"
( while :; do awk '/MemAvailable/{print int($2/1024)}' /proc/meminfo; sleep 2; done > $O/mem.txt ) & MEM=$!
pg_up() {
  docker info >/dev/null 2>&1 || { (dockerd >/tmp/dockerd.log 2>&1 &); for i in $(seq 40); do docker info >/dev/null 2>&1 && break; sleep 1; done; }
  local pw=$(head -c 18 /dev/urandom | base64 | tr -dc A-Za-z0-9)
  docker rm -f cap-pg >/dev/null 2>&1
  docker run -d --rm --name cap-pg -e POSTGRES_USER=oteryn_test_admin -e POSTGRES_PASSWORD="$pw" -e POSTGRES_DB=postgres -p 127.0.0.1::5432 postgres:18.6-bookworm@sha256:bbf83594798e144bff365a9c191c5d779f181fb3135902064ab8ff11918020fc -c max_connections=300 >/dev/null || return 1
  local port=$(docker port cap-pg 5432 | sed 's/.*://;q')
  for i in $(seq 60); do docker exec cap-pg pg_isready -q -h 127.0.0.1 -U oteryn_test_admin && break; sleep 1; done
  export OTERYN_TEST_POSTGRES_ADMIN_URL="postgresql://oteryn_test_admin:$pw@127.0.0.1:$port/postgres"
  docker exec cap-pg postgres --version
}
part() { # name, file with cases
  local n=$1 f=$2 len; len=$(wc -l < $f)
  export CAP_KEEP=$(sed 's/::.*//' $f | sort -u | paste -sd,)
  : > $O/mem.txt
  cargo test --locked -p oteryn-gameplay-dispatch --features test-support --lib --no-run > $O/build-$n.txt 2>&1; local rc=$?
  echo "build $n cases=$len rc=$rc lowest free memory $(sort -n $O/mem.txt | head -1) MB"
  if [ $rc != 0 ]; then
    if grep -qE 'signal: 9|SIGKILL' $O/build-$n.txt && [ $len -gt 7 ]; then
      head -$((len/2)) $f > $O/$n-a.list; tail -n +$((len/2+1)) $f > $O/$n-b.list
      part $n-a $O/$n-a.list; part $n-b $O/$n-b.list
    else grep -aE '^error|signal' $O/build-$n.txt | head -10 | cut -c1-200; fi
    return
  fi
  pg_up || { echo "database did not start"; return; }
  cargo test --locked -p oteryn-gameplay-dispatch --features test-support --lib -- --exact --test-threads=2 --nocapture $(sed "s/^/$P/" $f) > $O/run-$n.txt 2>&1
  echo "run $n rc=$? $(grep -a '^test result' $O/run-$n.txt)"
  for t in $(sed -n '/^failures:$/,$p' $O/run-$n.txt | grep -aoE "^    ${P}[A-Za-z0-9_:]+" | sort -u); do
    cargo test --locked -p oteryn-gameplay-dispatch --features test-support --lib -- --exact --test-threads=1 --nocapture $t > $O/alone-${t##*::}.txt 2>&1
    echo "FAILED ${t#$P} alone rc=$? $(grep -aA1 'panicked at' $O/alone-${t##*::}.txt | tr '\n' ' ' | cut -c1-260) $(grep -a '^Error:' $O/alone-${t##*::}.txt | head -1 | cut -c1-200)"
  done
  docker rm -f cap-pg >/dev/null 2>&1
}
part all $SRC/failed.list
kill $MEM; git checkout -- crates/gameplay/dispatch/build.rs
echo RUN_END
