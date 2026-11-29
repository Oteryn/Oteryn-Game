# Sourced after Platform report validation and Game's secret directory installation.
# Use the upstream harness's dedicated coins certificate on the real internal listener.
openssl x509 -in "$PORTAL_E2E_OUT/certs/ca.pem" -outform DER -out "$WORK/coin-ca.der"
openssl x509 -in "$PORTAL_E2E_OUT/certs/clients/coins.pem" -outform DER -out "$WORK/coin-client.der"
openssl pkcs8 -topk8 -nocrypt -in "$PORTAL_E2E_OUT/certs/clients/coins.key" \
  -outform DER -out "$WORK/coin-key.der"
for coin_file in coin-ca.der coin-client.der coin-key.der; do
  secret_to "$SERVICE_UID" "$WORK/$coin_file" "$BASE/node/secrets/$coin_file"
done
python3 - "$BASE/node/secrets" "$WORK" "$WP5_PORT" "$WP5_SOURCE_AUTHORITY" "$WP5_SERVER_NAME" \
  > "$WORK/coin-source.json" <<'PY_COIN'
import json
from pathlib import Path
import sys

secrets, work, port, authority, peer = sys.argv[1:]
root = Path(secrets)
config = dict(
    market_enabled=True,
    transfers_enabled=True,
    endpoint=f"127.0.0.1:{port}",
    source_authority=authority,
    peer_name=peer,
    trust_roots_der=[str(root / "coin-ca.der")],
    client_certificate_der=str(root / "coin-client.der"),
    client_key_der=str(root / "coin-key.der"),
)
print(json.dumps(config))
# The seam process runs as the qualification operator, independently of the node.
probe_root = Path(work)
config.update(
    trust_roots_der=[str(probe_root / "coin-ca.der")],
    client_certificate_der=str(probe_root / "coin-client.der"),
    client_key_der=str(probe_root / "coin-key.der"),
)
(probe_root / "coin-probe.json").write_text(json.dumps(config))
PY_COIN
secret_to "$SERVICE_UID" "$WORK/coin-source.json" "$BASE/node/secrets/coin-source.json"
NODE_GAMEPLAY_ENV+=("OTERYN_COIN_SOURCE_CONFIG=$BASE/node/secrets/coin-source.json")
