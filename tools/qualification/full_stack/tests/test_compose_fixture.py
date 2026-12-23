import json
import sys
import tomllib
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))
from compose_fixture import (
    bootstrap_intent,
    capacity_settings,
    certificates,
    game_config,
    portal_config,
    report_endpoints,
    seed_plan,
    seed_report,
    validate_bootstrap_intent,
    verify_route,
)


WORLD = "01934f10-7c02-7001-805b-3b1122334401"
CHANNEL = "01934f10-7c03-7001-805b-3b1122334401"
ACCOUNTS = ("01934f10-7c00-7000-8000-000000000001", "01934f10-7c00-7000-8000-000000000002")
DATABASE = "portal_e2e_123456789abc"


@pytest.fixture
def topology(tmp_path):
    work = tmp_path / "work"
    work.mkdir(mode=0o700)
    config = work / "platform-e2e/test.env"
    config.parent.mkdir(parents=True)
    config.write_text("OTERYN_ENV=testing\nOTERYN_ACCOUNT_LOGIN=false\n")
    certificates(work)
    portal_config(work, "https://localhost:48101", "http://127.0.0.1/callback",
                  WORLD, CHANNEL, DATABASE, *ACCOUNTS)
    return work


def test_portal_configuration_pins_tickets_and_disables_store(topology):
    portal_env = topology / "config/portal.env"
    env = dict(line.split("=", 1) for line in portal_env.read_text().splitlines())
    assert env["PRODUCTS_ENTITLEMENTS_STORE_PURCHASE_ENABLED"] == "false"
    assert env["PRODUCTS_ENTITLEMENTS_STORE_DELIVERY_ENABLED"] == "false"
    assert env["OTERYN_ACCOUNT_LOGIN"] == "true"
    assert env["PORTAL_NATIVE_ADMISSION_GRANTS_ENABLED"] == "true"
    assert env["OTERYN_SMTP_HOST"] == "edge"
    assert json.loads(env["PORTAL_OAUTH_CONFIG"])["clients"][0]["redirect_uris"] == ["http://127.0.0.1/callback"]
    assert json.loads(env["GAME_AUTH_NATIVE_RUNTIME_STATUS_IDENTITIES"]) == {
        "runtime-status.game.e2e.oteryn.test": [f"{WORLD}/{CHANNEL}"],
    }
    assert portal_env.stat().st_mode & 0o077 == 0
    items = {name: value for name, _, value in seed_plan(topology, WORLD, CHANNEL, "48102")}
    assert items["route"]["port"] == 48102
    assert items["channelDirectory"] == {
        "worldId": WORLD, "channelId": CHANNEL, "name": "Entry-1", "pvpType": "OPTIONAL_PVP", "region": "local",
    }
    assert items["characterServiceCredit"]["accountId"] == ACCOUNTS[0]
    assert items["admission"]["directory"] == "/portal-state/admission"


def test_game_uses_project_addresses_and_read_only_config_paths(topology):
    results = topology / "seed"
    results.mkdir()
    (results / "route.json").write_text(json.dumps({
        "worldId": WORLD, "channelId": CHANNEL, "port": 48102, "routeRevision": "rt.1.test",
    }))
    (results / "admission.json").write_text(json.dumps({"env": {
        "PORTAL_NATIVE_ADMISSION_KEY_CUSTODY_FILE": "/portal-state/admission/admission-custody.bin",
        "PORTAL_NATIVE_ADMISSION_KEY_WRAPPING_KEY_FILE": "/portal-state/admission/admission-wrapping.key",
        "GAME_AUTH_NATIVE_EVIDENCE_HIGH_WATER_DIRECTORY": "/portal-state/witness",
    }}))
    admission = topology / "portal-state/admission"
    admission.mkdir()
    for file in ("admission-custody.bin", "admission-wrapping.key"):
        (admission / file).touch()
    seed_report(topology, DATABASE, 0, 0)
    assert sorted(file.name for file in (topology / "config/admission").iterdir()) == [
        "admission-custody.bin", "admission-wrapping.key",
    ]
    report_endpoints(topology, "48103", "48104")
    report = json.loads((topology / "portal-report.json").read_text())
    assert report["baseUrls"]["internal"] == "https://127.0.0.1:48103"
    repository = Path(__file__).resolve().parents[4]
    game_config(topology, "172.27.0.2", "172.27.0.3", repository / "content/world/pins/oteryn.json")
    config = topology / "config"
    node, ops, assignment = (tomllib.loads((config / name).read_text())
                             for name in ("node.toml", "ops.toml", "assignment-report.toml"))
    assert node["database"]["transport_ip"] == ops["database"]["transport_ip"] == "172.27.0.3"
    assert node["listener"]["address"] == "0.0.0.0:17181"
    assert node["platform"]["endpoint"] == assignment["endpoint"] == "172.27.0.2:18543"
    assert node["readiness"]["route_revision"] == "rt.1.test"
    assert node["readiness"]["required_gameplay_capabilities"] == [11, 18, 21, 30]
    assert node["readiness"]["map_revision"] == node["world_bundle"]["digest"]
    assert node["world_bundle"]["path"] == "/opt/oteryn-game/world.otbundle"
    assert node["character"]["fence_directory"] == ops["character"]["fence_directory"] == "/qualification/state/character"
    assert ops["operator"]["state_directory"] == "/qualification/state/operator"
    assert node["platform"]["character_services"]["epoch_fence_file"] == "/qualification/state/run/lcfa-epoch-fence"
    assert "store" not in node["platform"]



@pytest.mark.parametrize("binding", ["accountId", "operationId", "targetWorldId"])
def test_bootstrap_requires_each_platform_response_binding(binding):
    args = bootstrap_intent(ACCOUNTS[0], WORLD, "operation", "Qualification One")
    reply = {key: args[key] for key in ("accountId", "operationId", "targetWorldId")}
    validate_bootstrap_intent(args, reply)
    with pytest.raises(ValueError, match="binding mismatch"):
        validate_bootstrap_intent(args, {**reply, binding: "unexpected"})


@pytest.mark.parametrize("fault", [None, "identity", "revision", "replay", "conflict", "post-conflict"])
def test_route_qualification_checks_the_initial_record_replay_and_conflict(topology, fault):
    seed = topology / "seed"
    seed.mkdir()
    expected = next(value for label, _, value in seed_plan(topology, WORLD, CHANNEL, "48102") if label == "route")
    route = {**expected, "routeRevision": "rt.1." + "a" * 32}
    initial = route.copy()
    if fault == "identity":
        initial["host"] = "127.0.0.2"
    if fault == "revision":
        initial["routeRevision"] = "invalid"
    (seed / "route.json").write_text(json.dumps(initial))
    calls = []
    replies = iter([
        (0, {**route, "extra": True} if fault == "replay" else route),
        (0, {"error": "conflict"}) if fault == "conflict" else (2, {"error": "conflict"}),
        (0, {**route, "port": 48103} if fault == "post-conflict" else route),
    ])

    def invoke(args):
        calls.append(args)
        return next(replies)

    if fault:
        with pytest.raises(ValueError, match="Platform"):
            verify_route(topology, invoke)
    else:
        verify_route(topology, invoke)
        assert calls == [expected, {**expected, "port": 48103}, expected]


def test_capacity_settings_reach_only_a_disposable_capacity_project():
    asked = {"CAPACITY_PLATFORM_ADMISSIONS_PER_MINUTE": "400",
             "FULL_STACK_CAPACITY_TRUSTED_PEERS": "172.20.0.4,172.20.0.1"}
    capacity = asked | {"COMPOSE_PROJECT_NAME": "ofs-capacity-n1", "FULL_STACK_CAPACITY_ACCOUNTS": "200"}
    assert capacity_settings(capacity) == {
        "PORTAL_NATIVE_ADMISSION_REQUESTS_PER_MINUTE": "400",
        "TRUSTED_PROXIES": "172.20.0.4,172.20.0.1",
        "GATEWAY_TRUSTED_PROXIES": "172.20.0.4,172.20.0.1",
    }
    assert capacity_settings(capacity | {"COMPOSE_PROJECT_NAME": "ofs-1"}) == {}
    assert capacity_settings(asked | {"COMPOSE_PROJECT_NAME": "ofs-capacity-n1"}) == {}
    for wrong in ({"CAPACITY_PLATFORM_ADMISSIONS_PER_MINUTE": "601"},
                  {"FULL_STACK_CAPACITY_TRUSTED_PEERS": "0.0.0.0/0"}):
        with pytest.raises(ValueError):
            capacity_settings(capacity | wrong)
