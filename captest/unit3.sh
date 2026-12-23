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
export CARGO_BUILD_JOBS=2
N=f132b688af1e5c3b6619a395c98468cc2f7f7e53; OLD=0ebe6003b3c006243f705b921c3a524141ed344c
[ "$(git rev-parse HEAD)" = $N ] || { echo "wrong checkout"; exit 1; }
T="cargo test --locked -p oteryn-game-server --test character_authority_postgres --"
# Red: the new test on the old publisher code. Then the code is put back.
git checkout -q $OLD -- crates/gameplay/durability/src
git rm -q --cached crates/gameplay/durability/src/durability/db/publisher_pass.rs 2>/dev/null
$T --exact bootstrap_is_atomic_and_audit_is_published_held_and_expired --nocapture > $O/red.txt 2>&1
echo "red (must fail) rc=$? $(grep -a '^test result' $O/red.txt) $(grep -aA1 'panicked at' $O/red.txt | tr '\n' ' ' | cut -c1-250)"
git checkout -q $N -- crates/gameplay/durability/src; git status --short | head -3
$T --test-threads=3 > $O/authority.txt 2>&1
echo "green authority target rc=$? $(grep -a '^test result' $O/authority.txt)"
cargo test --locked -p oteryn-gameplay-durability --lib -- --test-threads=4 holder publisher projection journal audit > $O/durability3.txt 2>&1
echo "durability filter rc=$? $(grep -a '^test result' $O/durability3.txt)"
cargo clippy --locked -p oteryn-gameplay-durability --all-targets -- -D warnings > $O/c-durability.txt 2>&1; echo "clippy durability rc=$?"
export CARGO_BUILD_JOBS=1
cargo clippy --locked -p oteryn-game-server --test character_authority_postgres -- -D warnings > $O/c-authority.txt 2>&1; echo "clippy authority test rc=$?"
cargo run --locked -p oteryn-architecture-check -- workspace . > $O/arch.txt 2>&1; echo "architecture-check rc=$? $(tail -1 $O/arch.txt | cut -c1-200)"
cargo fmt --all --check > $O/fmt.txt 2>&1; echo "fmt rc=$?"
docker rm -f cap-pg >/dev/null 2>&1
echo RUN_END
