. "$(dirname "$0")/env.sh"
step units
sudo install -o 0 -g 0 -m 0644 deploy/oracle/{game-supervisor.py,game-backup.py,prepare-game-db.py} /opt/oteryn-oracle/
sudo install -o 0 -g 0 -m 0644 deploy/oracle/oteryn-game{,-certificate,-backup,-db-certificate}.service deploy/oracle/oteryn-game-{certificate,backup,db-certificate}.timer /etc/systemd/system/
for u in oteryn-game oteryn-game-certificate; do
  sudo install -d -m 0755 /etc/systemd/system/$u.service.d
  printf '[Service]\nEnvironmentFile=/opt/oteryn-oracle/.env\n' | sudo tee /etc/systemd/system/$u.service.d/test-host.conf >/dev/null
done
sudo systemctl daemon-reload
step database; sudo python3 deploy/oracle/prepare-game-db.py
sudo env OTERYN_GAME_DB_MEMORY=3g OTERYN_GAME_IMAGE="$GAME_IMAGE" bash deploy/oracle/prepare-game.sh
sudo python3 deploy/oracle/check-game-db.py
sql -Atc "SELECT count(*), max(version), bool_and(success) FROM _sqlx_migrations"
step done
