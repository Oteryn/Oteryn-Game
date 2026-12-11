import importlib.util
import json
import sys
from pathlib import Path

import pytest

PREPARE = Path(__file__).resolve().parents[2] / "game_platform/prepare.py"
SPEC = importlib.util.spec_from_file_location("game_platform_prepare", PREPARE)
prepare = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(prepare)


def test_store_toggle_is_opt_in(tmp_path, monkeypatch):
    executable = tmp_path / "portal"
    executable.touch(mode=0o700)
    (tmp_path / "portal-meta.json").write_text(json.dumps({"executable": str(executable)}))
    monkeypatch.setenv("NODE_BOOT_GAME_PORT", "17181")
    monkeypatch.delenv("GAME_PLATFORM_PORTAL_ENV_FILE", raising=False)
    monkeypatch.delenv("FULL_STACK_STORE", raising=False)
    monkeypatch.setattr(sys, "argv", [str(PREPARE), str(tmp_path), "a", "b", "world", "channel",
                                     "fresh", "recovery", "fresh-id", "recovery-id"])
    prepare.main()
    on = (tmp_path / "portal-exec").read_text()
    assert "PRODUCTS_ENTITLEMENTS_STORE_PURCHASE_ENABLED=true" in on
    assert "store-catalog" in (tmp_path / "seed-plan.json").read_text()

    monkeypatch.setenv("FULL_STACK_STORE", "0")
    prepare.main()
    assert (tmp_path / "portal-exec").read_text() == on.replace("PURCHASE_ENABLED=true", "PURCHASE_ENABLED=false")
    assert "store-catalog" not in (tmp_path / "seed-plan.json").read_text()


def test_launcher_exports_quote_values_and_reject_shell_names(tmp_path):
    path = tmp_path / "extra.json"
    path.write_text(json.dumps({"OTERYN_PUBLIC_ORIGIN": "x; $(exit 1)", "SSL_CERT_FILE": "/some path"}))
    assert prepare.launcher_exports(path) == (
        "export OTERYN_PUBLIC_ORIGIN='x; $(exit 1)'\nexport SSL_CERT_FILE='/some path'\n"
    )
    assert prepare.launcher_exports(None) == ""
    path.write_text(json.dumps({"BASH_ENV": "/some path"}))
    with pytest.raises(ValueError, match="invalid_portal_environment"):
        prepare.launcher_exports(path)


def test_store_section_removal_preserves_other_tables(tmp_path):
    path = tmp_path / "game.toml"
    path.write_text('[platform]\norigin = "local"\n\n[platform.store]\nkey = "test"\n\n[platform.account_characters]\nx = 1\n')
    prepare.strip_store(path)
    assert path.read_text() == '[platform]\norigin = "local"\n\n[platform.account_characters]\nx = 1\n'
