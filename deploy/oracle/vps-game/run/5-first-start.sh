. "$(dirname "$0")/env.sh"
wait_log() { for _ in $(seq 1 "$2"); do if rt logs game 2>/dev/null | grep -qE "$1"; then return 0; fi
  [ "$(sudo docker inspect -f '{{.State.Running}}' oteryn-oracle-runtime-game-1)" = true ] || break; sleep 2; done
  rt logs game | grep -E 'level=error|boot_failed' | tail -20; echo "not seen: $1"; exit 1; }
step start; rt up -d --no-deps game
wait_log 'event=awaiting_assignment' 150
line=$(rt logs game | grep -m1 'event=registered ')
NODE=$(grep -oP 'node_id=\K[0-9a-f-]{36}' <<<"$line"); REV=$(grep -oP 'registration_revision=\K[0-9]+' <<<"$line"); echo "$NODE $REV" | tee "$KIT/run/node.txt"
ops assignment assign "${REPORT[@]}" --node-identity node-1.test.oteryn.internal --request assign-1.json --world $WORLD --channel $CHANNEL --node-id "$NODE" --revision "$REV"
wait_log 'event=readiness .*ready=true|event=boot_failed' 300
rt logs game | grep -E 'event=(listener_bound|readiness|boot_failed)' | tail -3
step epoch
MAP=ebd49bdf87a4c9adb74a8c242faf95dd2382595fbccb2ec7211d64ea9d9c220a
sql -At <<SQL
SELECT game_world_reset_initialize('$WORLD'::uuid, decode('$MAP','hex'), 'sha256:$MAP',
  server_artifact_digest, client_artifact_digest, frame_binding_digest, 'TIBIA_SERVER_SAVE_BERLIN_06', 1)
FROM game_content_activations WHERE world_id='$WORLD' AND channel_id='$CHANNEL' AND activation_sequence=1;
SQL
step done
