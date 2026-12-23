#!/bin/bash
set +x; cd /home/user/Oteryn-Game
mkdir -p /tmp/capout; O=/tmp/capout
docker info >/dev/null 2>&1 || { (dockerd >/tmp/dockerd.log 2>&1 &); for i in $(seq 40); do docker info >/dev/null 2>&1 && break; sleep 1; done; }
pw=$(head -c 18 /dev/urandom | base64 | tr -dc A-Za-z0-9)
docker rm -f cap-pg >/dev/null 2>&1
docker run -d --rm --name cap-pg -e POSTGRES_USER=oteryn_test_admin -e POSTGRES_PASSWORD="$pw" -e POSTGRES_DB=postgres -p 127.0.0.1::5432 postgres:18.6-bookworm@sha256:bbf83594798e144bff365a9c191c5d779f181fb3135902064ab8ff11918020fc >/dev/null || { echo PG_FAIL; exit 1; }
port=$(docker port cap-pg 5432 | sed 's/.*://;q')
for i in $(seq 60); do docker exec cap-pg pg_isready -q -h 127.0.0.1 -U oteryn_test_admin && break; sleep 1; done
export OTERYN_TEST_POSTGRES_ADMIN_URL="postgresql://oteryn_test_admin:$pw@127.0.0.1:$port/postgres"
export CARGO_BUILD_JOBS=1 CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_TERM_COLOR=never
export CARGO_BUILD_JOBS=2
# The four authority cases that failed at f132b688af, each alone: on the repair, then on staging.
git fetch -q origin staging
back=$(git rev-parse HEAD)
for n in f132b688af1e5c3b6619a395c98468cc2f7f7e53 e6ec9e196489c0cddf2a92d1cdd3c8f91034d5f2; do
  git checkout -q --detach $n || { echo "CHECKOUT FAILED $n"; break; }
  for c in gpo_9_confiscation::postgres_confiscation_previews_and_commits_as_runtime \
    oramond_survey::oramond_survey_reuses_calibration_and_burns_only_the_selected_ground_probe \
    w05d_halloween_hare::w05d_hare_fires_once_after_house_bundle_reset_commits \
    worldchg_ordered_use::worldchg_ordered_use_postgres_fifth_jar_and_replay; do
    l=$O/four-${n:0:8}-${c%%::*}.txt
    cargo test --locked -p oteryn-game-server --test character_authority_postgres -- --test-threads=1 --nocapture $c > $l 2>&1
    echo "${n:0:10} ${c%%::*} rc=$? $(grep -a '^test result' $l) $(grep -aE '^Error|panicked at' $l | head -2 | tr '\n' ' ' | cut -c1-200)"
  done
done
git checkout -q --detach $back
docker rm -f cap-pg >/dev/null 2>&1
echo RUN_END
