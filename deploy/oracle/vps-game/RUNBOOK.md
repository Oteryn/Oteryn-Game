# Runbook: Oteryn Game TEST stack on Platform's deploy scripts
> Updated for Platform a9870671 (#2295): use the scripts in `run/` (1 to 6). Steps 1 (build), 2 (sed), 4 (extra SQL, HBA line) and 6 (sed) are no longer needed; the image comes from GHCR.

- Game: `e6ec9e196489c0cddf2a92d1cdd3c8f91034d5f2` (`refs/rx/staging`). For another commit, read "New Game version" first.
- Platform: PR #2294, head `96f23d31e6e2d3064327c15ed8b34cbf8c88f8d3`, directory `deploy/oracle`. Platform file names below are in that directory.
- There is one stack, Platform's. Our own compose file and `gen-secrets.sh` are gone.

Labels: **[run]** executed in the local rehearsal, **[read]** only read in the source, **[agreed]** agreed between the coordinators, **[open]** not verified.

## Mismatches between Platform's scripts and Game e6ec9e19

### These stop the installation or a start

| # | Mismatch | Where | Who fixes it | What this runbook does |
| --- | --- | --- | --- | --- |
| 1 | **Six database roles are missing.** `prepare-game.sh` fails at migration 3076 with `permission denied to create role` [run]. The migration login has no CREATEROLE, and only two of the eight admin roles are created in advance. | Platform `prepare-game-db.py:235,248-251`. Game migrations `3076:5`, `3660:6`, `3672:57`, `3673:990`, `3689:21`, `4131:6` | Platform | Step 4 adds them with `game-roles-extra.sql`. All 939 migrations then pass [run] |
| 2 | **All Game certificates have the same subject**, `CN=Oteryn test host`. The node exits: ``invalid value for `platform.store` `` [run]. Game needs a different subject and key for the Store identity. | Platform `prepare-test-host.py:128`. Game `apps/game-server/src/node/serve.rs:712` | Platform | Step 2 changes that one line in the checkout [run] |
| 3 | **No amd64 Game image exists.** Game CI builds arm64 only, and only from `main`. | Game `.github/workflows/oracle-operations.yml:24,49` | Game | Step 1 builds it on the host |
| 4 | **The supervisor cannot do a first start.** It needs the ID of an earlier node, always issues with `--supersedes`, and always runs `assignment replace`. | Platform `game-supervisor.py:503,523-524,611-613,656`; README `1601-1602` points to a section for moved data only | Platform, or keep the manual start | Steps 7 to 10: first start by hand, then the supervisor takes over [run] |
| 5 | **Game stays down when the portal is not reachable at a Game start**, for example after a host reboot. After about 45 seconds the supervisor writes `reconciliation-required` and exits with 78, which systemd does not retry [run]. | Platform `game-supervisor.py:180-195`, `oteryn-game.service:15` | Platform: wait for the listener, or retry the report | "Game does not start again" below [run] |

### These break a function

| # | Mismatch | Where | Who fixes it | What this runbook does |
| --- | --- | --- | --- | --- |
| 6 | **Premium does not work.** The Store sells `PREMIUM_TIME`, but the Game container gets no `OTERYN_PREMIUM_*` variable, so every player counts as Free. | Platform `game-runtime.compose.yml:29-31`. Game `crates/gameplay/social/src/premium/client.rs:31-33` | Platform | Step 6 adds three lines to the installed file. The node starts with them [run]; a Premium request is [open] |
| 7 | **World chat relay stays off.** The runtime login lacks `SET` on three log parameters. | Platform `prepare-game-db.py:231-252`. Game `apps/game-server/migrations/0122_chat_relay_leases.sql:18-25` | Platform | Included in `game-roles-extra.sql` [run] |
| 8 | **The backup fails on a new database.** The script creates no `daily` directory [run] and no HBA line for local replication. Platform's README names both as manual work. | Platform `prepare-game-db.py:254-261`, `game-backup.py:29-32`, README `342-344` | Platform | Steps 4 and 11; the backup then completes [run] |
| 9 | **Platform's update steps leave out Game's pins.** `node.toml` holds the World bundle digest and the content revision, and the database holds the active content. A new image can need all three changed. | Platform README `1733-1744` and `57-64` | Platform README, with Game | "New Game version" below |
| 10 | **`character restore` fails with the control login:** `permission denied for function game_bazaar_escrows_invalid` [run]. | Game `apps/game-server/migrations/0995_bazaar_domain_proofs.sql:684,760,813` | Game | "Restore" below uses the owner login |
| 11 | **The certificate issuer is not fixed.** Caddy can change to another authority when Let's Encrypt fails. The client trusts one root only, so testers would be locked out. | Platform `Caddyfile` (no issuer set) [read] | Platform | Step 12 checks the root |

### Names, paths and manual files

| Point | Result | Who fixes it |
| --- | --- | --- |
| Directories `/opt/oteryn-game` and `/opt/oteryn-game-ops` | No Platform script creates or fills them (`game-supervisor.py:26`, README `240-243`). `install-game.sh` does [run] | Platform (add a step) or keep our script |
| `migration-baseline.json` | No Platform script writes it (`game-supervisor.py:611`). Step 10 does [run] | Platform |
| Production name `game.oteryn.com` | Default in `game-supervisor.py:40` and `Caddyfile`. The test host needs `.env` **and** the systemd drop-in for both units (README `1556-1568`), or no certificate is found | Platform: nothing on this host if `.env` and drop-in are set |
| `/var/lib/docker/volumes/oteryn-oracle-edge_caddy_data` | Fixed path in `game-supervisor.py:39`. Correct only when Docker uses `/var/lib/docker`; step 1 checks it | Platform (read the path from Docker); nothing if the default is used |
| Names with `oracle` in containers, networks, launch files | Harmless; keep them. Other scripts look for exactly these names | nobody |
| arm64 image names in both compose files | `prepare-game.sh:37,59-65` replaces them [run] | nobody |
| Database certificate | Valid for 30 days only (`prepare-game-db.py:21`). Without the timer of step 11, Game loses the database after a month | Platform README should name the timer as required; operator enables it |

### Checked, no mismatch

| Point | Result |
| --- | --- |
| Image tag, label, architecture | Needs exactly `oteryn-game:<40 hex>-amd64`, revision label = same SHA, Docker host amd64 (`prepare-game.sh:12-26`). A wrong or missing suffix was refused, the right one accepted [run] |
| Which role runs migrations | `oteryn_game_owner`, not a superuser, over verified TLS (`prepare-game-db.py:269`). `prepare-game.sh:52-55` gives the control role CREATE only during the migration. Enough once roles of row 1 exist [run] |
| Runtime and control logins | `oteryn_game_runtime_login`, `oteryn_game_control_login`. Node and ops worked with them; the only refusal was row 10 [run]. `check-game-db.py` passed [run] |
| Superuser | Local socket only (`prepare-game-db.py:254-258`). Therefore projection and restore commands use `oteryn_game_owner` [run] |
| New launch authorization at each start | The supervisor issues one, rewrites `authorization_file`, starts, replaces the assignment, waits for ready. Three starts under the supervisor: one with the portal up, one refused with it down, one recovered [run] |
| Log lines the supervisor waits for | Both patterns match this Game version [run] |
| `node.toml` rewritten as 1001:0600 | Node and root ops both still read it [run] |
| `max_connections = 50` | Enough for one node and ops [run]; not tested with players |

`prepare-game.sh` itself takes **no file from Game**, only `OTERYN_GAME_IMAGE` and `OTERYN_GAME_DB_MEMORY`. The files here are for the compose services and the supervisor.

## Client trust: is `OTERYN_DEV_ROOT` still needed?

**Yes.** Also with a public certificate. The client reads one file and trusts only that; it never uses the system's certificate store (`crates/session-tcp/src/lib.rs:140-155`, `apps/client/src/native_entry.rs:156`) [read]. Without it, login stops after the gateway step.

- **File for testers:** the public root in which the served chain ends. For Let's Encrypt that is **ISRG Root X1** (`https://letsencrypt.org/certs/isrgrootx1.pem`): both default chains end there, according to letsencrypt.org/certificates on 2026-12-23. Confirm with step 12 before you send it.
- The file must hold exactly **one** certificate, PEM or DER. Two are refused (`lib.rs:193-216`).
- Do **not** send `/opt/oteryn-staging/character-services-tls/ca.crt`. That is the internal CA between Game and Platform.
- Do not use the server certificate or an intermediate; those change.
- In the login window the field is "Trust certificate path (PEM / DER)".

Tester settings:

```text
OTERYN_PLATFORM_URL=https://test.oteryn.com
OTERYN_GATEWAY_URL=https://test-gateway.oteryn.com
OTERYN_OAUTH_CLIENT_ID=oteryn-game-client-staging      # must equal the client_id Platform registered in PORTAL_OAUTH_CONFIG
OTERYN_DEV_ROOT=<full path to isrgrootx1.pem>
```

## What was rehearsed

The commands of steps 4 to 11 were extracted from this file and run in order, with `systemctl` replaced by a small stand-in script. Local Docker on Ubuntu 24.04 amd64, with Platform's `prepare-game-db.py`, `prepare-game.sh`, `check-game-db.py`, `game-supervisor.py` and `game-backup.py` unchanged, `prepare-test-host.py` with the one-line fix, and Platform's compose files. The Game image held **debug** binaries of this commit on an Ubuntu base; it was not built by `game.Dockerfile`. A small stand-in answered on 172.18.0.12:8443: it accepted assignment reports and returned 503 to everything else. The edge certificate came from a throwaway CA. There was no systemd.

**Not run:** the real image build, the real portal, the edge, systemd units and timers, any client login, anything on the VPS.

---

# Procedure

Run as `ubuntu`, in one shell, from the root of the reviewed Platform checkout. Stop at the first command that fails. Put this folder on the host and set `KIT` to it.

```sh
set -o pipefail
export KIT=$HOME/vps-game
export GAME_SHA=e6ec9e196489c0cddf2a92d1cdd3c8f91034d5f2
export GAME_IMAGE=oteryn-game:$GAME_SHA-amd64
WORLD=01a2a271-e280-750b-b5ab-8e2544e287b3
CHANNEL=01a2a271-e28a-7d98-8fba-602bdd9fb205
IN=/srv/oteryn/game; INOPS=/srv/oteryn/game-ops      # container paths
RUNTIME=/opt/oteryn-oracle/game-runtime.compose.yml
CONTROLLER=/opt/oteryn-oracle/state/game-controller
REPORT=(--report-config $INOPS/report.toml --node-config $IN/node/node.toml)
rt()  { sudo docker compose -f $RUNTIME "$@"; }
ops() { rt run --rm -T --no-deps ops "$@"; }
sql() { sudo docker exec -i -u postgres oteryn-oracle-game-postgres-1 psql -Xq -v ON_ERROR_STOP=1 -d oteryn_game "$@"; }
```

`ops` exit codes: 2 usage, 3 input, 4 identity, 5 unavailable, 6 rejected, 7 outcome unknown. After 7 never start a new request; reconcile the old one.

## 1. Check the host and build the image

```sh
docker version --format '{{.Server.Arch}}'                 # amd64
docker info --format '{{.DockerRootDir}}'                  # /var/lib/docker
docker network inspect oteryn-oracle_private --format '{{range .IPAM.Config}}{{.Subnet}}{{end}} {{range .Containers}}{{.Name}}={{.IPv4Address}} {{end}}'
stat -c '%U %a' /opt                                       # root 755
```

The network must be 172.18.0.0/16. If it does not exist, create it as in Platform README step 1. 172.18.0.11 and 172.30.84.0/24 must be free.

Build **before** the other services run; the build needs about 15 GB of memory (Platform README `1756-1759`). Use Game's own Dockerfile. Platform's `deploy/oracle/game.Dockerfile` lacks the World, NPC and gameplay files that the compose file reads.

```sh
git -C <oteryn-game clone> archive --format=tar "$GAME_SHA" | docker build -f deploy/oracle/game.Dockerfile \
  --platform linux/amd64 --build-arg GAME_SOURCE_SHA="$GAME_SHA" -t "$GAME_IMAGE" -
docker image inspect "$GAME_IMAGE" --format '{{.Architecture}} {{index .Config.Labels "org.opencontainers.image.revision"}}'
```

Good: `amd64` and the full SHA. `-f` names the file **inside the archive**, so Game's file is used although you stand in the Platform checkout [read]. Prove it, because `prepare-game.sh` accepts either image:

```sh
docker run --rm --entrypoint cat "$GAME_IMAGE" /opt/oteryn-game/npc-data/PROJECT_SHA256; echo      # 64 hex characters
```

If you received an image file instead: `docker load --input image.tar`.

## 2. Certificates

First correct the subject (mismatch 2). Skip the `sed` if Platform has fixed it.

```sh
sed -i "s#'/CN=Oteryn test host', '-out', request#f'/CN={stem}', '-out', request#" deploy/oracle/prepare-test-host.py
grep -c "f'/CN={stem}'" deploy/oracle/prepare-test-host.py          # 1
D=test.oteryn.internal
sudo python3 deploy/oracle/prepare-test-host.py --internal-name platform-internal.$D \
  game-evidence.$D node-1.$D game-ops.$D game-characters.$D game-character-commands.$D \
  game-character-services.$D game-store.$D game-premium.$D game-restore.$D
sudo sh -c 'for f in /opt/oteryn-staging/game-peers/*.crt; do openssl x509 -in "$f" -noout -subject; done' | sort | uniq -d
```

Good: the last command prints nothing. If the script ran before with the old line, move `/opt/oteryn-staging/game-peers` away and run it again. The CA stays the same.

## 3. Platform first

Platform's team does README "Test host", steps 1 to 6, **without** `prepare-game.sh`. Before you go on, these must be true:

- The portal and its listener on 172.18.0.12:8443 run, and the edge runs.
- `/opt/oteryn-oracle/.env` holds the test names and `OTERYN_GAME_MEMORY=5g`.
- The edge has a certificate for `test-game.oteryn.com`.
- The World, Channel and route are published. Copy `route_revision` from that receipt:

```sh
export ROUTE_REVISION=<from the receipt; we calculated rt.1.5ffe3990179dac7507e11ccf838c0a85>
```

Install the supervisor and the units, but do not start them:

```sh
sudo install -o 0 -g 0 -m 0644 deploy/oracle/{game-supervisor.py,game-backup.py,prepare-game-db.py} /opt/oteryn-oracle/
sudo install -o 0 -g 0 -m 0644 deploy/oracle/oteryn-game{,-certificate,-backup,-db-certificate}.service \
  deploy/oracle/oteryn-game-{certificate,backup,db-certificate}.timer /etc/systemd/system/
for u in oteryn-game oteryn-game-certificate; do
  sudo install -d -m 0755 /etc/systemd/system/$u.service.d
  printf '[Service]\nEnvironmentFile=/opt/oteryn-oracle/.env\n' | sudo tee /etc/systemd/system/$u.service.d/test-host.conf
done
sudo systemctl daemon-reload
```

## 4. Database and migration

```sh
sudo python3 deploy/oracle/prepare-game-db.py
sudo install -o 999 -g 999 -m 0600 "$KIT/game-roles-extra.sql" /opt/oteryn-oracle/game-db/init/20-game-roles-extra.sql
echo 'local replication postgres peer' | sudo tee -a /opt/oteryn-oracle/game-db/config/pg_hba.conf
sudo env OTERYN_GAME_DB_MEMORY=3g OTERYN_GAME_IMAGE="$GAME_IMAGE" bash deploy/oracle/prepare-game.sh
sudo python3 deploy/oracle/check-game-db.py
sql -Atc "SELECT count(*), max(version), bool_and(success) FROM _sqlx_migrations"
```

Good: `Game database migrated over verify-full TLS`, three times `PASS`, and `939|5217|t` [run].

If `prepare-game.sh` already ran and failed with MIGRATION_FAILED (603 migrations), the init directory is no longer read. Add the roles by hand and repeat [run]:

```sh
# only after a failed first run:
sudo cat "$KIT/game-roles-extra.sql" | sudo docker exec -i -u postgres oteryn-oracle-game-postgres-1 psql -Xq
```

Set `OTERYN_GAME_DB_MEMORY=3g` on every later run too.

## 5. Game directories and configuration

```sh
sudo "$KIT/install-game.sh" "$ROUTE_REVISION"
```

Good: a list of names with owner and mode, then `install-game: done`. It copies the certificates of step 2 and the passwords of step 4 to the places that `node.toml` and `ops.toml` name. It never prints a value and refuses to run twice.

## 6. Premium variables and the game certificate

```sh
sudo sed -i '/^      OTERYN_STEP_WAIT_RECEIPTS: /a\      OTERYN_PREMIUM_SNAPSHOT_URL: https://platform-internal.test.oteryn.internal:8443\n      OTERYN_PREMIUM_CLIENT_IDENTITY_PEM: /srv/oteryn/game/node/secrets/premium.pem\n      OTERYN_PREMIUM_PLATFORM_CA_PEM: /srv/oteryn/game/node/secrets/platform-roots.pem' $RUNTIME
sudo grep -c 'OTERYN_PREMIUM_' $RUNTIME                    # 3
sudo systemctl start oteryn-game-certificate.service
sudo ls -l /opt/oteryn-game/node/secrets/gameplay.crt /opt/oteryn-game/node/secrets/gameplay.key
```

Do the `sed` once only. Good: both certificate files exist, owner 1001, mode 0600. If not, the edge has no certificate yet: `sudo journalctl -u oteryn-game-certificate.service`. Later updates change only the image lines, so the three variables stay.

## 7. Prepare the first start (once)

```sh
ops authorization issue --file launch-initial.json --binding vps-test-initial
ops s2 issue --node-config $IN/node/node.toml --file s2-fresh-store.json --namespace vps-test --authorization "<your approval text>"
ops character fresh-store --request fresh-store.json
ops character fresh-store --request fresh-store.json
ops character interpretation --profile oteryn-test-profile-1 --ruleset oteryn-test-ruleset-1 --content s3b-content-1 --starter newhaven-starter-r1
ops character active-interpretation
ops projection resync --raise-epoch true
sudo cat /opt/oteryn-game/projection/epoch-fence; echo
```

Good, in this order: `authorization=issued`, `descriptor_issuance=recorded revision=1`, twice `character_recovery=admitted generation=1`, `character_interpretation=configured revision=1`, the four agreed tokens, a number, and the same number again [run].

Do not replace the evidence certificate after `s2 issue`. The node then stops with "S2 custody failed at descriptor" [run].

## 8. Grants, World policy, content

`world_type`: 1 optional PvP, 2 open, 3 hardcore, 4 retro open, 5 retro hardcore. **Decide first; the row cannot be changed later.** The other values are those of Game's qualification stack.

```sh
WORLD_TYPE=1
sql <<SQL
INSERT INTO game_control_scope_grants SELECT 'oteryn_game_control_login', '$WORLD', '$CHANNEL', op FROM unnest(ARRAY[1,2,3,4]::smallint[]) op;
INSERT INTO game_control_field_policy_grants VALUES ('oteryn_game_control_login', '$WORLD', 'policy-test-1');
SET SESSION AUTHORIZATION oteryn_game_control_login;
INSERT INTO game_spell_field_world_policies
 (world_id, world_policy_revision, world_type, protection_level, in_fight_ms, source_pin, control_role, decision_identity)
VALUES ('$WORLD', 'policy-test-1', $WORLD_TYPE, 8, 60000, '99902524e052f37574194466c2949c576e4ab269', session_user, 'vps-test');
SQL
ops content activate --request content-1.json --world $WORLD --channel $CHANNEL --sequence 1 --previous empty
```

Good: `content_activation=recorded activation_sequence=1` [run].

## 9. First start by hand

```sh
rt up -d --no-deps game
until rt logs game | grep -q 'event=awaiting_assignment'; do
  [ "$(sudo docker inspect -f '{{.State.Running}}' oteryn-oracle-runtime-game-1)" = true ] || { rt logs game | grep level=error; break; }
  sleep 1; done
line=$(rt logs game | grep -m1 'event=registered ')
NODE=$(grep -oP 'node_id=\K[0-9a-f-]{36}' <<<"$line"); REV=$(grep -oP 'registration_revision=\K[0-9]+' <<<"$line"); echo "$NODE $REV"
ops assignment assign "${REPORT[@]}" --node-identity node-1.test.oteryn.internal --request assign-1.json \
  --world $WORLD --channel $CHANNEL --node-id "$NODE" --revision "$REV"
until rt logs game | grep -qE 'event=readiness .*ready=true|event=boot_failed'; do sleep 1; done
rt logs game | grep -E 'event=(listener_bound|readiness|boot_failed)' | tail -3
```

Give the assignment within 15 minutes. Good: `assignment=committed ownership_generation=1`, `report=ReportScopeAssignmentV1 … result=accepted`, `listener_bound`, `ready=true`. It took about 20 seconds to register and 2 minutes more to be ready with debug binaries [run].

If `assign` exits with 7, the Game assignment stands, but Platform gives no route. Repeat only the report: `ops assignment report "${REPORT[@]}" --node-identity node-1.test.oteryn.internal --world $WORLD --channel $CHANNEL`.

Create the first World reset epoch, once, after the assignment. Prey and daily state need it:

```sh
MAP=ebd49bdf87a4c9adb74a8c242faf95dd2382595fbccb2ec7211d64ea9d9c220a
sql -At <<SQL
SELECT game_world_reset_initialize('$WORLD'::uuid, decode('$MAP','hex'), 'sha256:$MAP',
  server_artifact_digest, client_artifact_digest, frame_binding_digest, 'TIBIA_SERVER_SAVE_BERLIN_06', 1)
FROM game_content_activations WHERE world_id='$WORLD' AND channel_id='$CHANNEL' AND activation_sequence=1;
SQL
```

Good: `t` [run].

## 10. Hand over to the supervisor

```sh
rt stop game
printf '{"previous":"%s","world_id":"%s","channel_id":"%s","node_identity":"node-1.test.oteryn.internal"}\n' "$NODE" $WORLD $CHANNEL \
  | sudo install -o 0 -g 0 -m 0600 /dev/stdin $CONTROLLER/migration-baseline.json
sudo systemctl enable --now oteryn-game.service
sudo journalctl -u oteryn-game.service -f          # wait for oracle_game_ready, then Ctrl-C
```

Good: `oracle_game_ready node_id=…` with a new node ID, about 2 minutes in the rehearsal [run without systemd]. From now on **never** use `rt up`, `rt stop` or `docker restart` for Game. Use `sudo systemctl stop|start|restart oteryn-game.service`; each start gets its own authorization.

## 11. Timers and the first backup

```sh
sudo docker exec oteryn-oracle-game-postgres-1 install -d -o postgres -g postgres -m 0700 /var/lib/oteryn-postgres-backup/daily
sudo systemctl start oteryn-game-backup.service oteryn-game-db-certificate.service
sudo systemctl enable --now oteryn-game-backup.timer oteryn-game-certificate.timer oteryn-game-db-certificate.timer
sudo cat /opt/oteryn-oracle/state/game-backup/last-complete
```

Good: a time stamp [backup: run without systemd]. The backup holds the database only, and it stays on this host. Also copy these to a safe place, encrypted: `/opt/oteryn-game`, `/opt/oteryn-game-ops`, `/opt/oteryn-oracle/game-db`, `$CONTROLLER` and `/opt/oteryn-staging`. They contain keys. Old backups are never deleted automatically.

## 12. Checks

```sh
curl -fsSo isrgrootx1.pem https://letsencrypt.org/certs/isrgrootx1.pem
for target in 172.18.0.11:7172 test-game.oteryn.com:443; do
  openssl s_client -connect $target -servername test-game.oteryn.com -verify_hostname test-game.oteryn.com \
    -alpn oteryn-game/1 -tls1_3 -no-CApath -no-CAstore -CAfile isrgrootx1.pem </dev/null 2>/dev/null | grep -E 'Verif|ALPN'; done
sudo openssl x509 -in /opt/oteryn-game/node/secrets/gameplay.crt -noout -issuer -enddate
rt logs --since 2m game | grep -c PLATFORM_UNAVAILABLE
sudo ss -ltnp | grep -E ':(7172|5432)\b'
```

Good: for both targets `Verification: OK` and `ALPN protocol: oteryn-game/1`; `0` lines with PLATFORM_UNAVAILABLE; nothing from the last command. If verification fails, the issuer is not Let's Encrypt or its chain changed: find the matching root before you tell testers anything.

Direct health call, once Game is ready [run]:

```sh
sudo python3 - <<'PY'
import socket
s = socket.socket(socket.AF_UNIX); s.settimeout(10); s.connect('/opt/oteryn-game/run/control.sock')
s.sendall(b"health\n"); s.shutdown(socket.SHUT_WR); print(s.makefile().read())
PY
```

**First Character:** log in to `https://test.oteryn.com` and create it there. The portal sends the command to Game. Then log in with the client. Both are [open].

---

# Operation

In a new shell, first load the variable block at the start of "Procedure" again (`rt`, `ops`, `$CONTROLLER` and the others).

## Game does not start again

`sudo journalctl -u oteryn-game.service -n 30` and `sudo cat $CONTROLLER/reconciliation-required`.

**"assignment/report unresolved"**: the portal was not reachable when Game started. This is likely after a host reboot. When the portal runs again [run]:

```sh
sudo rm $CONTROLLER/reconciliation-required
sudo systemctl start oteryn-game.service
```

The supervisor first repeats the stored report, then starts a new node. Keep `current.json` and the files in `/opt/oteryn-game/state`.

**Any other text:** do not delete the marker yet. "node exited without a registered receipt" means the authorization may be used up. Read `rt logs game` and look for the node in `game_node_registrations`, then ask the Game team.

**"certificate" in the journal:** the edge has no valid certificate; systemd retries every 30 seconds.

## New Game version

Follow Platform README `1733-1744` with these additions. Ask the Game team for a new copy of this folder first.

1. After `systemctl stop`, run `game-roles-extra.sql` from the new folder (command in step 4). A newer version can need more roles.
2. After the image `sed`, compare the pins. In `/opt/oteryn-game/node/node.toml` set `[world_bundle]` and `[readiness] map_revision`, `content_revision` to the values of the new template. Keep owner 1001 and mode 0600.
3. If gameplay content changed, run `ops content activate` with a new request file, `--sequence` one higher, and the current one as `--previous`. Game's own deploy guide requires this order [read].
4. Then `systemctl start`.

The old image refuses a migrated database. Going back means restoring the backup.

## Restore

Not rehearsed as a whole; do it together with the Game team.

1. `sudo systemctl stop oteryn-game.service`, then one more backup.
2. Restore `game.dump` into a new `oteryn_game` database with owner `oteryn_game_owner`. Repeat the `REVOKE ALL … FROM PUBLIC` and `GRANT CONNECT` lines of `prepare-game-db.py:239-240`.
3. Report the restore with the owner login (mismatch 10):

```sh
sudo sed -e 's/^username = "oteryn_game_control_login"/username = "oteryn_game_owner"/' \
  -e 's#game-ops/pg-password#game-ops/projection-pg-password#' /opt/oteryn-game-ops/ops.toml \
  | sudo install -o 0 -g 0 -m 0600 /dev/stdin /opt/oteryn-game-ops/ops-restore.toml
rt run --rm -T --no-deps --entrypoint /usr/local/bin/oteryn-game-ops ops --config $INOPS/ops-restore.toml \
  character restore --request restore-1.json --restore-point <unix-seconds-of-the-backup> --backup-label <label> \
  --notice-config $INOPS/restore-notice.toml --node-config $IN/node/node.toml
ops projection resync --raise-epoch true
sudo rm /opt/oteryn-game-ops/ops-restore.toml
```

The owner login passed the database checks and sent the notice; Platform's answer was not tested [run up to there]. If it stops halfway, repeat it with the same request file.

4. Add `store_purchases = "disabled_restored_backup"` as the first line of `node.toml`, and raise `assignment_epoch` in `node.toml` and `report.toml` together [read].
5. **Never put old fence files back over newer ones** (`fence-parent`, `projection`, `account-closure`). The supervisor's `current.json` must name the last node that the restored database knows [open].

If the test data has no value, a clean start is simpler. Agree on a new World and Channel first, because Platform keeps the old records.

# Open points

1. **Real image:** `game.Dockerfile` was not built for amd64 here. Its first run will be the first proof.
2. **Real portal:** evidence, runtime status, commands, services, Store, Premium and restore notices were never exchanged with it.
3. **Edge and client:** no client has logged in. The certificate files that Caddy writes were imitated.
4. **`route_revision`:** use the one in Platform's receipt.
5. **World type:** the owner must choose it before step 8.
6. **Repeated warnings:** with the stand-in, debug binaries used a full CPU core. Jobs such as `journal_pass` kept retrying, and PostgreSQL ended some slow transactions. The database refused nothing for missing rights. Watch this with the release image and the real portal.
7. **Memory:** 2.1 GB for Game without players. The 5 GB and 3 GB limits are not measured under load.
8. **Fixed addresses:** the network has no reserved range, so another container on `oteryn-oracle_private` could take 172.18.0.11 while Game is stopped.
