#!/bin/bash
# Run listed dispatch tests at commit $1; list file $2; result play/$3.txt. One shard build at a time.
B=/home/mole/oteryn-cache; W=$B/rs-wt/blmq; D=/home/mole/nbpar/qmcap/play; R=$D/$3.txt; X=$D/$3; P=$2
export PATH=/home/mole/.cargo/bin:$PATH
mkdir -p $X; : > $R; source $B/env.sh >/dev/null 2>&1
export CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=6 CARGO_TARGET_DIR=$B/target-blmq CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0
cd $W || exit 1
git checkout -q -f --detach $1 || { echo "checkout failed BASEDONE" >> $R; exit 1; }
echo "code ${1:0:10} $(date +%T)" >> $R
C=qmod-pg-base; docker rm -f $C > /dev/null 2>&1
PW=$(head -c 18 /dev/urandom | od -An -tx1 | tr -d ' \n')
docker run -d --rm --name $C -e POSTGRES_USER=oteryn_test_admin -e POSTGRES_PASSWORD=$PW -e POSTGRES_DB=postgres -p 127.0.0.1::5432 postgres:18.6-bookworm@sha256:bbf83594798e144bff365a9c191c5d779f181fb3135902064ab8ff11918020fc > /dev/null 2>&1
trap "docker rm -f $C > /dev/null 2>&1" EXIT
PORT=$(docker port $C 5432/tcp | head -1 | sed 's/.*://')
for i in $(seq 60); do docker exec $C pg_isready -h 127.0.0.1 -U oteryn_test_admin > /dev/null 2>&1 && break; sleep 1; done
URL="postgresql://oteryn_test_admin:$PW@127.0.0.1:$PORT/postgres"
: > $X/plan.txt
while read t; do echo "$(python3 tools/repository/check_dispatch_pg_shards.py 6 --test $t 2>/dev/null | tail -1) $t" >> $X/plan.txt; done < $P
one() { local L=$X/$(echo $2 | sed 's/.*postgres_tests:://; s/:/_/g').log
  timeout 900 $BIN --exact $2 --nocapture > $L 2>&1; local rc=$?
  echo "rc=$rc $(grep -ac '^test .* ok$\|\.\.\. ok$\|1 passed' $L) $2 | $(grep -aE -A1 'panicked|^Error|overflowed' $L | grep -vE 'ts=[0-9]' | head -2 | tr '\n' ' ' | cut -c1-260)" >> $R; }
export -f one; export X R
for s in $(awk 'NF==2{print $1}' $X/plan.txt | sort -u); do k=${s%%/*}
  while pgrep -f 'crate-name oteryn_gameplay_dispatch' > /dev/null || [ $(awk '/MemAvailable/{print int($2/1048576)}' /proc/meminfo) -lt 34 ]; do sleep 10; done
  export OTERYN_DISPATCH_PG_SHARD=$s; unset OTERYN_TEST_POSTGRES_ADMIN_URL
  cargo test -p oteryn-gameplay-dispatch --lib --no-run > $X/build-$k.log 2>&1; rc=$?; echo "shard $s build rc=$rc $(date +%T)" >> $R
  [ $rc = 0 ] || { grep -A9 '^error' $X/build-$k.log | cut -c1-300 | head -20 >> $R; continue; }
  cp $(grep -oE '/home/[^ )]*oteryn_gameplay_dispatch-[0-9a-f]+' $X/build-$k.log | tail -1) $X/bin-$k; export BIN=$X/bin-$k
  export OTERYN_TEST_POSTGRES_ADMIN_URL=$URL
  (cd $W/crates/gameplay/dispatch && awk -v s=$s '$1==s' $X/plan.txt | xargs -P 4 -L 1 bash -c 'one "$0" "$1"')
done
awk 'NF!=2' $X/plan.txt >> $R
echo BASEDONE >> $R
