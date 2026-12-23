#!/usr/bin/env bash
# Oteryn Game TEST node, step 5 of RUNBOOK.md. Run once, as root, on the VPS, after
# Platform's prepare-test-host.py and prepare-game.sh. It creates /opt/oteryn-game and
# /opt/oteryn-game-ops, copies certificates and passwords into them and installs the four
# configuration files beside this script. It prints file names only, never a value, and
# refuses to run over an existing tree.
#
#   sudo ./install-game.sh <route_revision from Platform's publish receipt>
set -euo pipefail
set +x
umask 077
export LC_ALL=C

BASE=/opt/oteryn-game                 # mounted in game and ops as /srv/oteryn/game
OPS=/opt/oteryn-game-ops              # mounted in ops only as /srv/oteryn/game-ops
DB=/opt/oteryn-oracle/game-db         # made by prepare-game-db.py
PEERS=/opt/oteryn-staging/game-peers  # made by prepare-test-host.py
CA=/opt/oteryn-staging/character-services-tls/ca.crt
DOMAIN=test.oteryn.internal
HERE="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
S="$BASE/node/secrets"

die() { printf 'install-game: %s\n' "$1" >&2; exit 1; }
[[ $EUID == 0 ]] || die 'run as root'
[[ ${1:-} =~ ^rt\.[1-9][0-9]*\.[0-9a-f]{32}$ ]] || die 'give the route_revision, for example rt.1.<32 hex digits>'
ROUTE_REVISION=$1
for d in "$BASE" "$OPS"; do [[ ! -e $d && ! -L $d ]] || die "$d exists; nothing was changed"; done
# The node and ops refuse a path below a symlink or a group- or other-writable directory.
[[ ! -L /opt && $(stat -c %u /opt) == 0 ]] && (( (8#$(stat -c %a /opt) & 8#022) == 0 )) || die '/opt is not safe'
# purpose:identity:who. n = node (1001), o = ops (root)
identities=(
  platform-client:game-evidence:n runtime-status:node-1:n projection:game-characters:n
  character-commands:game-character-commands:n character-services:game-character-services:n
  store-client:game-store:n premium:game-premium:n authority:game-ops:o restore-notice:game-restore:o
)
for f in "$CA" "$DB/client/ca.crt" "$DB/secrets/"{runtime,control,owner}-password \
         "$HERE/"{node,ops,report,restore-notice}.toml.template; do
  [[ -f $f && ! -L $f ]] || die "missing: $f"
done
for entry in "${identities[@]}"; do
  IFS=: read -r _ name _ <<<"$entry"
  for e in crt key; do [[ -f $PEERS/$name.$DOMAIN.$e ]] || die "missing: $PEERS/$name.$DOMAIN.$e"; done
done

install -d -o 0 -g 0 -m 0755 "$BASE" "$BASE/node" "$BASE/state" "$BASE/fence-parent"
install -d -o 1001 -g 1001 -m 0700 "$S" "$BASE/node/audit" "$BASE/fence-parent/fence" \
  "$BASE/run" "$BASE/projection" "$BASE/account-closure"
install -d -o 0 -g 0 -m 0700 "$OPS"

node() { install -o 1001 -g 1001 -m 0600 "$1" "$2"; }
ops()  { install -o 0 -g 0 -m 0600 "$1" "$2"; }

for entry in "${identities[@]}"; do
  IFS=: read -r purpose name who <<<"$entry"
  for e in crt key; do
    if [[ $who == n ]]; then node "$PEERS/$name.$DOMAIN.$e" "$S/$purpose.$e"
    else ops "$PEERS/$name.$DOMAIN.$e" "$OPS/$purpose.$e"; fi
  done
done
ops "$PEERS/node-1.$DOMAIN.crt" "$OPS/runtime-status.crt"
cat "$S/premium.crt" "$S/premium.key" | node /dev/stdin "$S/premium.pem"
node "$CA" "$S/platform-roots.pem"
ops  "$CA" "$OPS/platform-roots.pem"

node "$DB/client/ca.crt" "$S/db-ca.pem"
ops  "$DB/client/ca.crt" "$OPS/db-ca.pem"
node "$DB/secrets/runtime-password" "$S/pg-password"
ops  "$DB/secrets/runtime-password" "$OPS/store-services-pg-password"
ops  "$DB/secrets/control-password" "$OPS/pg-password"
ops  "$DB/secrets/owner-password"   "$OPS/projection-pg-password"

# Chat relay key ring: key ID, activation time in microseconds, 32-byte key.
{ printf '1 0 '; openssl rand -base64 32; } | node /dev/stdin "$S/chat-relay.keys"
printf 0 | node /dev/stdin "$BASE/projection/epoch-fence"
printf 0 | node /dev/stdin "$BASE/account-closure/epoch-fence"

sed "s/<ROUTE_REVISION>/$ROUTE_REVISION/; s/<INSTALLED_AT_UNIX_SECONDS>/$(date +%s)/" \
  "$HERE/node.toml.template" | node /dev/stdin "$BASE/node/node.toml"
for n in ops report restore-notice; do ops "$HERE/$n.toml.template" "$OPS/$n.toml"; done
if grep -nE '^[^#]*<[A-Z_]+>' "$BASE/node/node.toml" "$OPS"/*.toml; then die 'a placeholder is left'; fi

find "$BASE" "$OPS" -printf '%M %U %p\n' | sort -k3
printf 'install-game: done\n'
