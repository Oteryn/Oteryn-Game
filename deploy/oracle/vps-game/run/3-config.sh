. "$(dirname "$0")/env.sh"
step config; sudo bash "$KIT/install-game.sh" "${ROUTE_REVISION:?}"
step premium
sudo install -o 0 -g 0 -m 0600 /dev/stdin /opt/oteryn-oracle/game-premium.env <<X
OTERYN_PREMIUM_SNAPSHOT_URL=https://platform-internal.test.oteryn.internal:8443
OTERYN_PREMIUM_CLIENT_IDENTITY_PEM=$IN/node/secrets/premium.pem
OTERYN_PREMIUM_PLATFORM_CA_PEM=$IN/node/secrets/platform-roots.pem
X
rt config --quiet; sudo grep -n 'image:' $RUNTIME
step certificate; sudo systemctl start oteryn-game-certificate.service
sudo ls -l /opt/oteryn-game/node/secrets/gameplay.crt /opt/oteryn-game/node/secrets/gameplay.key
sudo openssl x509 -in /opt/oteryn-game/node/secrets/gameplay.crt -noout -subject -issuer -enddate
step done
