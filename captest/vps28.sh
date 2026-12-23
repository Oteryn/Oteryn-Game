#!/bin/bash
# VPS: the 28 holder cases on the repair and on staging, then the raid loop red and green.
# One tree after the other, one warm target directory, own container and throwaway database only.
set +x; umask 022
cd ~/oteryn-caplane || exit 1
exec 9>all.lock; flock -n 9 || { echo busy; exit 1; }
S=all.status; : > $S; mkdir -p out; chmod 755 out
REPAIR=${REPAIR:-f132b688af1e5c3b6619a395c98468cc2f7f7e53}; BASE=e6ec9e196489c0cddf2a92d1cdd3c8f91034d5f2
RAID=1f29807ad40cc1ddc34922566768ada255a529d4
B=claude/happy-davinci-ijz3wy
D=crates/gameplay/dispatch/src/gameplay_transport
say() { echo "$(date -u +%T) $*" >> $S; }
(cd src && git fetch -q origin staging $B-capload $B-capraid "+refs/heads/$B-captest:refs/remotes/origin/$B-captest") || { say "FETCH FAILED"; exit 1; }
trap 'docker rm -f capbuild-vps capcase-pg >/dev/null 2>&1; docker network rm capcase-net >/dev/null 2>&1; (cd src && git checkout -qf HEAD -- .); say END' EXIT
docker rm -f capbuild-vps capcase-pg >/dev/null 2>&1
docker network create capcase-net >/dev/null 2>&1
pw=$(head -c 18 /dev/urandom | base64 | tr -dc A-Za-z0-9)
docker run -d --rm --name capcase-pg --network capcase-net --cpus 2 --memory 2g -e POSTGRES_USER=oteryn_test_admin -e POSTGRES_PASSWORD="$pw" -e POSTGRES_DB=postgres \
  postgres:18.6-bookworm@sha256:bbf83594798e144bff365a9c191c5d779f181fb3135902064ab8ff11918020fc -c max_connections=300 >/dev/null || { say "DATABASE FAILED"; exit 1; }
for i in $(seq 60); do docker exec capcase-pg pg_isready -q -h 127.0.0.1 -U oteryn_test_admin && break; sleep 1; done
export OTERYN_TEST_POSTGRES_ADMIN_URL="postgresql://oteryn_test_admin:$pw@127.0.0.1:5432/postgres"
cat > inner.sh <<'I'
#!/bin/bash
# inner.sh NAME LOG command... ; prints the peak of anonymous memory plus swap
n=$1 log=$2; shift 2
( m=0; while :; do a=$(awk '$1=="anon"{print $2}' /sys/fs/cgroup/memory.stat); s=$(cat /sys/fs/cgroup/memory.swap.current); t=$(( (a+s)/1048576 )); [ $t -gt $m ] && { m=$t; echo $m > /tmp/peak; }; sleep 1; done ) & w=$!
"$@" > "$log" 2>&1; rc=$?
kill $w
echo "$n rc=$rc peak=$(cat /tmp/peak)MB oom_kills=$(awk '$1=="oom_kill"{print $2}' /sys/fs/cgroup/memory.events)"
exit $rc
I
run() { # name, command...
  local n=$1; shift
  docker run --rm --name capbuild-vps --network container:capcase-pg --cpus 6 --memory 15g --memory-swap 23g -v ~/oteryn-caplane/src:/src -v ~/oteryn-caplane/out:/out \
    -v ~/oteryn-caplane/inner.sh:/inner.sh:ro -v capcargo-vps:/usr/local/cargo/registry -v captarget-vps:/target -e OTERYN_TEST_POSTGRES_ADMIN_URL -e CAP_KEEP \
    -e OTERYN_DISPATCH_PG_UNITS=separate -e OTERYN_DISPATCH_PG_SHARD=2/2 -e CARGO_TARGET_DIR=/target -e CARGO_BUILD_JOBS=2 -e CARGO_INCREMENTAL=0 \
    -e CARGO_PROFILE_DEV_DEBUG=0 -e CARGO_PROFILE_TEST_DEBUG=0 -e CARGO_TERM_COLOR=never -w /src capbuild-vps:1 bash /inner.sh "$n" "/out/$n.txt" "$@" > last.txt 2>&1
  local rc=$?; say "$(tail -1 last.txt | cut -c1-200) $(grep -a '^test result' out/$n.txt | tail -1)"; return $rc
}
T="cargo test --locked -p oteryn-gameplay-dispatch --features test-support --lib"
P=gameplay_transport::monk_save::postgres_tests::
tree() { # sha ; clean checkout with the test file filter
  # An unchanged tree keeps its files, so that cargo does not build it again.
  [ "$(git -C src rev-parse HEAD)" = "$1" ] && grep -q CAP_KEEP src/crates/gameplay/dispatch/build.rs && return
  (cd src && git checkout -qf "$1" && git show origin/$B-captest:captest/filter_build.py > ../filter_build.py && python3 ../filter_build.py) || { say "CHECKOUT FAILED $1"; exit 1; }
}
alone() { # name ; each failed case once alone
  for t in $(sed -n '/^failures:$/,$p' out/$1.txt | grep -aoE "^    [A-Za-z0-9_:]+" | sort -u); do
    run "$1-alone-${t##*::}" $T -- --exact --test-threads=1 --nocapture "$t"
    say "  $(grep -aA1 'panicked at' "out/$1-alone-${t##*::}.txt" | tr '\n' ' ' | cut -c1-260) $(grep -a '^Error:' "out/$1-alone-${t##*::}.txt" | head -1 | cut -c1-200)"
  done
}
built() { run "$1" $T --no-run && return; grep -aE '^error|signal' out/$1.txt | head -5 | cut -c1-200 >> $S; say "STOP: build failed, not repeated"; exit 1; }
(cd src && git show origin/$B-captest:captest/failed.list) > failed.list
for which in ${ONLY:-repair staging}; do
  sha=$REPAIR; [ $which = staging ] && sha=$BASE
  tree $sha; export CAP_KEEP=$(sed 's/::.*//' failed.list | sort -u | paste -sd,)
  say "TREE $which $sha"; built build-$which
  run cases-$which $T -- --exact --test-threads=2 --nocapture $(sed "s/^/$P/" failed.list); alone cases-$which
done
[ -n "$NORAID" ] && exit 0
tree $RAID; export CAP_KEEP=raid_live,f_w04_query,worker_liveness_inventory
say "TREE raid loop $RAID, old loop first"
if [ -z "$NORED" ]; then
(cd src && git checkout -q f132b688af1e5c3b6619a395c98468cc2f7f7e53 -- $D/raid_live.rs $D/raid_live_tests.rs)
built build-raid-red; run raid-red $T -- --test-threads=2 --nocapture ${P}f_w04_query::
grep -aA2 'panicked at' out/raid-red.txt | cut -c1-500 | head -6 >> $S
fi
(cd src && git checkout -q $RAID -- $D/raid_live.rs $D/raid_live_tests.rs)
# The unit tests sit in the other shard; mount them here too (test selection only).
(cd src && sed -i "s/^#\[cfg(all(test, not(oteryn_pg_shard_secondary)))\]/#[cfg(test)]/" $D/raid_live.rs)
built build-raid; run raid-green $T -- --test-threads=2 --nocapture ${P}raid_live:: ${P}f_w04_query:: ${P}worker_liveness_inventory:: gameplay_transport::raid_live::; alone raid-green
run raid-clippy cargo clippy --locked -p oteryn-gameplay-dispatch --features test-support --all-targets -- -D warnings
grep -aE '^error' out/raid-clippy.txt | head -5 | cut -c1-200 >> $S
