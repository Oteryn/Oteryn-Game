"""Read the runner and its sourced stages for tests that extract shell functions."""
import re


def runner_source(path):
    return re.sub(
        r'^source "\$GAME_SOURCE/tools/qualification/node_boot/(\w+\.sh)"$',
        lambda match: (path.parent / match[1]).read_text(),
        path.read_text(),
        flags=re.MULTILINE,
    )
