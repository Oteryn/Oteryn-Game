"""Render the Game World bundle configuration for qualification."""
import json
import sys
from pathlib import Path


def render_world_config(pin, path, x, y, floor):
    return f'''[world_bundle]
path = {json.dumps(str(path))}
digest = {json.dumps(pin["digest"])}
project_format_version = {json.dumps(pin["project_format_version"])}
world_schema_version = {json.dumps(pin["world_schema_version"])}
content_revision = {json.dumps(pin["content_revision"])}
production = false
start_x = {int(x)}
start_y = {int(y)}
start_floor = {int(floor)}
'''


if __name__ == "__main__":
    pin, path, x, y, floor = sys.argv[1:]
    print(render_world_config(json.loads(Path(pin).read_text()), path, x, y, floor), end="")
