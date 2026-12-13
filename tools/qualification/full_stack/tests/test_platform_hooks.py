import importlib.util
import json
import subprocess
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
    monkeypatch.delenv("FULL_STACK_E2E", raising=False)
    monkeypatch.setattr(sys, "argv", [str(PREPARE), str(tmp_path), "a", "b", "world", "channel",
                                     "fresh", "recovery", "fresh-id", "recovery-id"])
    prepare.main()
    on = (tmp_path / "portal-exec").read_text()
    assert "PRODUCTS_ENTITLEMENTS_STORE_PURCHASE_ENABLED=true" in on
    assert "store-catalog" in (tmp_path / "seed-plan.json").read_text()

    monkeypatch.setenv("FULL_STACK_STORE", "0")
    prepare.main()
    assert (tmp_path / "portal-exec").read_text() == on.replace("PURCHASE_ENABLED=true", "PURCHASE_ENABLED=false")
    steps = json.loads((tmp_path / "seed-plan.json").read_text())["steps"]
    assert all(step["entity"] not in {"store-catalog", "coin-credit"} for step in steps)

    monkeypatch.setenv("FULL_STACK_E2E", "1")
    prepare.main()
    steps = json.loads((tmp_path / "seed-plan.json").read_text())["steps"]
    assert all(step["entity"] != "store-catalog" for step in steps)
    credits = [step for step in steps if step["entity"] == "coin-credit"]
    assert len(credits) == 1
    assert credits[0]["name"] == "characterServiceCredit"
    assert credits[0]["args"]["accountId"] == "a"
    assert credits[0]["args"]["amount"] > 0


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


@pytest.mark.parametrize(
    ("mode", "verify_status", "use_override"),
    [(None, 0, False), (None, 1, False), ("0", 0, False), ("1", 1, True)],
)
def test_platform_overrides_require_full_stack_mode(tmp_path, monkeypatch, mode, verify_status, use_override):
    override = tmp_path / "override-portal"
    override.touch(mode=0o700)
    prebuilt = tmp_path / "prebuilt/platform/oteryn-portal"
    prebuilt.parent.mkdir(parents=True)
    prebuilt.touch(mode=0o700)
    ref = "a" * 40
    result_file = tmp_path / "platform-result"
    metadata = tmp_path / "portal-meta.json"
    for name, value in {
        "WORK": tmp_path,
        "GAME_SOURCE": PREPARE.parents[3],
        "PLATFORM_SOURCE": tmp_path / "platform-source",
        "GAME_PLATFORM_PREBUILT_DIR": prebuilt.parents[1],
        "GAME_PLATFORM_BINARY_OVERRIDE": override,
        "GAME_PLATFORM_REF": ref,
        "GAME_PLATFORM_RESULT_FILE": result_file,
        "NODE_BOOT_FAILURE_LOG_DIR": "",
        "VERIFY_STATUS": verify_status,
    }.items():
        monkeypatch.setenv(name, str(value))
    monkeypatch.delenv("FULL_STACK_E2E", raising=False)
    if mode is not None:
        monkeypatch.setenv("FULL_STACK_E2E", mode)

    result = subprocess.run(
        ["bash", "-euc", '''
            source "$1"
            python3() {
                if [[ "$1" == "$GAME_SOURCE/tools/qualification/node_boot/prebuilt.py" ]]; then
                    [[ $# == 6 && "$2 $3" == 'verify platform' && "$4" == "$GAME_PLATFORM_PREBUILT_DIR" \
                        && "$5" == --platform-source && "$6" == "$PLATFORM_SOURCE" ]] || return 2
                    printf 'checked prebuilt Platform artifact\\n' >&2
                    return "$VERIFY_STATUS"
                fi
                command python3 "$@"
            }
            game_platform_ref
            game_platform_binary
        ''', "bash", str(PREPARE.with_name("lifecycle.sh"))],
        capture_output=True, text=True, timeout=10, check=False,
    )
    pin = "90681496a9bfcb11bb735a629a16267b20abc528"
    assert result.stdout.splitlines() == [ref if use_override else pin]
    assert result.stderr == ("" if use_override else "checked prebuilt Platform artifact\n")
    if verify_status and not use_override:
        assert result.returncode == 1
        assert not metadata.exists()
        assert result_file.read_text() == "GAME_PLATFORM_RESULT=FAIL flow=preflight reason=invalid_prebuilt_platform\n"
    else:
        assert result.returncode == 0
        assert json.loads(metadata.read_text()) == {"executable": str(override if use_override else prebuilt)}
