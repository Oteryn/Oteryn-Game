. "$(dirname "$0")/env.sh"
step host; docker version --format '{{.Server.Arch}}'; docker info --format '{{.DockerRootDir}}'; stat -c '%U %a' /opt
git rev-parse HEAD; git status --porcelain | head
docker network inspect oteryn-oracle_private --format '{{range .IPAM.Config}}{{.Subnet}}{{end}} {{range .Containers}}{{.Name}}={{.IPv4Address}} {{end}}'
step subjects; sudo sh -c 'for f in /opt/oteryn-staging/game-peers/*.crt; do openssl x509 -in "$f" -noout -subject; done' | sort
step image; docker tag ghcr.io/oteryn/oteryn-full-stack-game:$GAME_SHA $GAME_IMAGE
docker image inspect $GAME_IMAGE --format '{{.Architecture}} {{index .Config.Labels "org.opencontainers.image.revision"}} {{.Id}}'
docker run --rm --entrypoint cat $GAME_IMAGE /opt/oteryn-game/npc-data/PROJECT_SHA256; echo
step 'env names'; sudo sed -n 's/=.*//p' /opt/oteryn-oracle/.env
step units; ls /etc/systemd/system | grep oteryn || true
step done
