. "$(dirname "$0")/env.sh"
read -r NODE _ < "$KIT/run/node.txt"
rt logs game | grep -q 'event=readiness .*ready=true' || { echo 'first node was never ready'; exit 1; }
rt stop game
printf '{"previous":"%s","world_id":"%s","channel_id":"%s","node_identity":"node-1.test.oteryn.internal"}\n' "$NODE" $WORLD $CHANNEL | sudo install -o 0 -g 0 -m 0600 /dev/stdin $CONTROLLER/migration-baseline.json
sudo systemctl enable --now oteryn-game.service
for _ in $(seq 1 180); do sudo journalctl -u oteryn-game.service --since -15min --no-pager | grep -q oracle_game_ready && break; sudo systemctl is-failed -q oteryn-game.service && break; sleep 3; done
sudo journalctl -u oteryn-game.service --since -15min --no-pager | tail -8
step timers
sudo systemctl start oteryn-game-backup.service oteryn-game-db-certificate.service
sudo systemctl enable --now oteryn-game-backup.timer oteryn-game-certificate.timer oteryn-game-db-certificate.timer
sudo cat /opt/oteryn-oracle/state/game-backup/last-complete; echo
step checks
curl -fsSo "$KIT/isrgrootx1.pem" https://letsencrypt.org/certs/isrgrootx1.pem
for t in 172.18.0.11:7172 test-game.oteryn.com:443; do echo $t; openssl s_client -connect $t -servername test-game.oteryn.com -verify_hostname test-game.oteryn.com -alpn oteryn-game/1 -tls1_3 -no-CApath -no-CAstore -CAfile "$KIT/isrgrootx1.pem" </dev/null 2>/dev/null | grep -E 'Verif|ALPN' || true; done
rt logs --since 2m game | grep -c PLATFORM_UNAVAILABLE || true
sudo ss -ltnp | grep -E ':(7172|5432)\b' || true
step done
