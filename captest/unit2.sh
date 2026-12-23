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
docker exec cap-pg postgres --version
export CARGO_BUILD_JOBS=3
for c in entities durability; do cargo test --locked -p oteryn-gameplay-$c --lib -- --test-threads=4 > /tmp/capout/t-$c.txt 2>&1; echo "test $c rc=$? $(grep -a '^test result' /tmp/capout/t-$c.txt)"; done
export CARGO_BUILD_JOBS=1
cargo clippy --locked -p oteryn-gameplay-entities --all-targets -- -D warnings > /tmp/capout/c-entities.txt 2>&1; echo "clippy entities rc=$?"
cargo clippy --locked -p oteryn-gameplay-dispatch --lib -- -D warnings > /tmp/capout/c-dispatch.txt 2>&1; echo "clippy dispatch lib rc=$?"
docker rm -f cap-pg >/dev/null 2>&1
echo RUN_END
