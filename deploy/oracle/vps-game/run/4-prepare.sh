. "$(dirname "$0")/env.sh"
step authorization
ops authorization issue --file launch-initial.json --binding vps-test-initial
ops s2 issue --node-config $IN/node/node.toml --file s2-fresh-store.json --namespace vps-test --authorization "Owner approved the test stack on the VPS, 2026-12-23"
ops character fresh-store --request fresh-store.json
ops character fresh-store --request fresh-store.json
ops character interpretation --profile oteryn-test-profile-1 --ruleset oteryn-test-ruleset-1 --content s3b-content-1 --starter newhaven-starter-r1
ops character active-interpretation
ops projection resync --raise-epoch true
sudo cat /opt/oteryn-game/projection/epoch-fence; echo
step grants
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
step done
