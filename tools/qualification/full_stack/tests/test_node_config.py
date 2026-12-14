import importlib.util
import tomllib
from pathlib import Path


QUALIFICATION = Path(__file__).resolve().parents[2]


def load(path):
    spec = importlib.util.spec_from_file_location(path.stem, path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def test_full_stack_node_uses_distinct_v2_peers_and_shared_epoch_without_store(tmp_path):
    config = load(QUALIFICATION / "full_stack/node_config.py")
    composition = load(QUALIFICATION / "game_platform/composition.py")
    prepare = load(QUALIFICATION / "game_platform/prepare.py")
    report = {
        "baseUrls": {"internal": "https://127.0.0.1:18543"},
        "seed": {"route": {"routeRevision": "rt.1.test", "worldId": "world", "channelId": "channel"}},
        "clients": {"runtime-status": {"san": "runtime-status.game.e2e.oteryn.test"}},
    }
    text, ops = config.base_documents(tmp_path, 123, 15433, 17181, "world", "channel", "content", 1, "127.0.0.1:18543")
    text, assignment = composition.node_documents(report, text, tmp_path)
    node = tmp_path / "node.toml"
    node.write_text(text)
    prepare.strip_store(node)
    roster = tomllib.loads(node.read_text())["platform"]["account_characters"]
    node.write_text(node.read_text() + config.service_overlay(tmp_path, "oteryn-game-e2e", "oteryn-game-e2e-services",
                                                             roster["epoch_fence_file"]))
    parsed = tomllib.loads(node.read_text())
    assert parsed["readiness"]["route_revision"] == "rt.1.test"
    assert parsed["database"]["username"] == "fse_runtime"
    assert tomllib.loads(ops)["database"]["username"] == "fse_control"
    assert tomllib.loads(assignment)["scope"][0]["node_identities"] == ["runtime-status.game.e2e.oteryn.test"]
    platform = parsed["platform"]
    assert "store" not in platform
    commands = platform["character_commands"]
    services = platform["character_services"]
    assert services["epoch_fence_file"] == roster["epoch_fence_file"]
    assert commands["source_authority"] == roster["source_authority"]
    assert services["source_authority"] != commands["source_authority"]
    assert {Path(peer["client_certificate_file"]).stem for peer in (commands, services, roster)} == {
        "character-commands", "character-services", "lcfa",
    }
    assert len({peer["client_key_file"] for peer in (commands, services, roster)}) == 3
