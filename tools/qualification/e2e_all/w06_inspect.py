"""Read the W06 actor role and exact corpse identity on the fixture control socket."""

from pathlib import Path
import re
import sys

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "node_boot"))
from provision import _request


if __name__ == "__main__":
    socket_path, command = sys.argv[1:]
    if not re.fullmatch(r"inspect-damage [0-9a-f-]{36} [0-9a-f]{32} [1-9][0-9]{0,19} w06\n", command):
        sys.exit("invalid W06 inspection request")
    response = _request(socket_path, command, 128)
    if not re.fullmatch(rb"(trigger|companion|warden) [0-9a-f]{32}\n", response):
        sys.exit("W06 actor inspection refused")
    sys.stdout.buffer.write(response)
