"""Shared helpers for fixtures that exercise the qualification runner."""

import importlib.util
import os
import re
import subprocess
from pathlib import Path

HERE = Path(__file__).resolve().parent
# NODE_BOOT_RUN_SH runs the run.sh tests against another copy (a saved baseline).
RUN_SH = Path(os.environ.get('NODE_BOOT_RUN_SH', HERE / 'run.sh'))



def read_runner(path):
    """Expand the sourced stage files for tests that extract runner functions."""
    return re.sub(
        r'^source "\$GAME_SOURCE/tools/qualification/node_boot/(provision_stack|stage_diagnostics|stage_scenarios)\.sh"$',
        lambda match: path.with_name(match[1] + ".sh").read_text().rstrip(),
        path.read_text(),
        flags=re.MULTILINE,
    )


RUN_TEXT = read_runner(RUN_SH)


def ready_log():
    from boot_stages import EXPECTED_STAGES, RECAP_STAGES

    event = "oteryn-game-server ts=0 level=info module=node event="
    stages = [f"{event}boot_stage stage={stage} ms=0" for stage in EXPECTED_STAGES + RECAP_STAGES]
    return "\n".join([
        f"{event}content_activated detail=activation_sequence=1 ",
        *stages,
        f'{event}readiness detail="ready=true ownership_generation=1"',
        "",
    ])


def load(name):
    spec = importlib.util.spec_from_file_location(name, HERE / f'{name}.py')
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def section(start, end):
    """The run.sh text from the line starting with `start` up to the line starting with `end`."""
    found = re.search(rf'(?ms)^{re.escape(start)}.*?(?=^{re.escape(end)})', RUN_TEXT)
    return found.group(0) if found else 'echo SECTION_MISSING; exit 99\n'


def function(name):
    found = re.search(rf'(?ms)^{name}\(\).*?^}}', RUN_TEXT)
    return found.group(0) if found else f'{name}() {{ echo FUNCTION_MISSING; return 99; }}'


def bash(script, env=None, cwd=None):
    base = {key: value for key, value in os.environ.items()
            if not key.startswith(('NODE_BOOT_', 'GITHUB_')) and key != 'CI'}
    base.update(env or {})
    return subprocess.run(['bash', '-c', script], capture_output=True, text=True, env=base,
                          cwd=cwd, timeout=60, check=False)
