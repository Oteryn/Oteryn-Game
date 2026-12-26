"""Render the full-stack node and layer the v2 peers onto shared Platform composition."""

import json
from pathlib import Path


def quote(value):
    return json.dumps(str(value))


def base_documents(base, uid, pg_port, game_port, world, channel, content, installed_at, endpoint, *,
                   listener_host="127.0.0.1", database_ip="127.0.0.1", required_capabilities=()):
    def database(role, directory, slot):
        return f'''[database]
transport_ip = {quote(database_ip)}
port = {pg_port}
tls_server_name = "localhost"
database = "oteryn_node_boot"
username = "{role}"
password_file = {quote(directory / 'pg-password')}
root_ca_file = {quote(directory / 'db-ca.pem')}
holder_slot = {slot}
'''

    character = f'''[character]
fence_directory = {quote(base / 'character')}
authority_scope_id = "character-primary"
issuer_identity = "game-ops"
'''
    secrets = base / "node/secrets"
    node = f'''qualification_fixture = true
[listener]
address = {quote(f"{listener_host}:{game_port}")}
entry_deadline_ms = 20000
max_connections = 256
max_handshake_units = 64
certificate_chain_file = {quote(secrets / 'localhost.pem')}
private_key_file = {quote(secrets / 'localhost.key')}
[scope]
world_id = {quote(world)}
channel_id = {quote(channel)}
assignment_wait_ms = 120000
preproduction_actor_capacity = 131072
{database('fse_runtime', secrets, 0)}{character}[control]
socket_path = {quote(base / 'run/control.sock')}
[audit_collector]
directory = {quote(base / 'audit')}
[readiness]
source_authority = "oteryn:runtime:node-boot"
route_revision = "route-s3b-1"
runtime_observation_revision = "runtime-1"
ruleset_revision = "rules-s3b-1"
content_revision = {quote(content)}
map_revision = "map-s3b-1"
world_policy_revision = "policy-s3b-1"
required_gameplay_capabilities = {json.dumps(required_capabilities)}
offer_revision = "offer-s3b-1"
[platform]
source_authority = "platform"
endpoint = {quote(endpoint)}
peer_name = "source.test"
trust_roots_file = {quote(secrets / 'server-ca.crt')}
client_certificate_file = {quote(secrets / 'client.crt')}
client_key_file = {quote(secrets / 'client.key')}
descriptor_revision = 1
installed_at = {installed_at}
[platform.public_projections]
enabled = false
character_online_sessions_enabled = false
world_daily_kills_enabled = false
world_daily_enabled = false
source_authority = "oteryn:game:primary"
client_certificate_file = {quote(secrets / 'public-projections.crt')}
client_key_file = {quote(secrets / 'public-projections.key')}
epoch_fence_file = {quote(base / 'run/public-projections-fence')}
[platform.world_event_outcomes]
enabled = false
[launch]
authorization_file = {quote(base / 'state/launch.json')}
s2_authorization_file = {quote(base / 'state/s2.json')}
'''
    ops = f'''[operator]
state_directory = {quote(base / 'state')}
service_uid = {uid}
{database('fse_control', base / 'ops', 1)}{character}'''
    return node, ops


def service_overlay(base, command_authority, projection_authority, epoch_fence):
    secrets = base / "node/secrets"
    return f'''
[platform.character_commands]
client_certificate_file = {quote(secrets / 'character-commands.crt')}
client_key_file = {quote(secrets / 'character-commands.key')}
source_authority = {quote(command_authority)}
[platform.character_services]
client_certificate_file = {quote(secrets / 'character-services.crt')}
client_key_file = {quote(secrets / 'character-services.key')}
source_authority = {quote(projection_authority)}
epoch_fence_file = {quote(epoch_fence)}
'''
