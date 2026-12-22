#!/usr/bin/env python3
"""Assemble one native release for the ADM-03 host (README.md, "Native staged releases").

usage: stage_release.py --server-binary FILE --world-bundle FILE --content-revision TOKEN DESTINATION

Creates DESTINATION/<package_digest> and prints the digest. The gameplay inputs, the
NPC catalogue and the content pins come from the repository that holds this script.
Build both files from the same clean checkout. The script signs nothing, reads no
key and installs nothing.
"""
import argparse
import hashlib
import json
import os
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile

REPOSITORY = pathlib.Path(__file__).resolve().parents[2]
WORLD_PIN = REPOSITORY / "content/world/pins/oteryn.json"
STAGING = REPOSITORY / "deploy/synology-game"
MANIFEST = "SHA256SUMS"
# The limits and path rules of crates/admin/agent/src/host_lifecycle/staged.rs.
MAX_MANIFEST_BYTES = 1024 * 1024
MAX_ENTRIES = 4096
MAX_BYTES = 4 * 1024 * 1024 * 1024
# MAX_FILE_BYTES of crates/world-bundle/src/bundle.rs.
MAX_BUNDLE_BYTES = 1024 * 1024 * 1024
PATH_PART = re.compile(r"[A-Za-z0-9_-][A-Za-z0-9._-]*")
# The value rules of crates/admin/agent/src/host_lifecycle/configuration.rs.
TOKEN = re.compile(r"[A-Za-z0-9._:-]{1,128}")
BUNDLE_TOKEN = re.compile(r"[A-Za-z0-9._:/-]{1,128}")
DIGEST = re.compile(r"[0-9a-f]{64}")


def file_sha256(path):
    with open(path, "rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


def bundle_digest(path):
    """The digest in the last 32 bytes, recomputed as `digest_of` in crates/world-bundle."""
    with open(path, "rb") as source:
        size = os.fstat(source.fileno()).st_size
        if size > MAX_BUNDLE_BYTES:
            raise ValueError("the World bundle is larger than the node reads")
        header = source.read(6)
        source.seek(0)
        version = 8 if header[4:] == b"\x08\x00" else 9
        state = hashlib.sha256(f"OTERYN_WORLD_BUNDLE/v{version}\0".encode())
        left = size - 32
        while left > 0 and (chunk := source.read(min(left, 1024 * 1024))):
            state.update(chunk)
            left -= len(chunk)
        trailer = source.read(33)
    digest = state.digest()
    if left != 0 or digest != trailer:
        raise ValueError("the World bundle is damaged or has another format")
    return digest.hex()


def content_pins(pin, content_revision):
    """nodespec/content.toml: the nine keys that a release may set."""
    start = pin["entry_start"]
    if pin["schema"] != "OTERYN_WORLD_PIN/v2" or pin["production"] is not False:
        raise ValueError("the World pin must be a non-production v2 pin")
    texts = [
        (TOKEN, content_revision),
        (DIGEST, pin["digest"]),
        (BUNDLE_TOKEN, pin["content_revision"]),
        (BUNDLE_TOKEN, pin["project_format_version"]),
        (BUNDLE_TOKEN, pin["world_schema_version"]),
    ]
    for rule, value in texts:
        if not isinstance(value, str) or not rule.fullmatch(value):
            raise ValueError(f"the node refuses the revision {value!r}")
    for key, low, high in (("x", 0, 65535), ("y", 0, 65535), ("floor", -15, 15)):
        if type(start[key]) is not int or not low <= start[key] <= high:
            raise ValueError(f"the node refuses entry_start.{key}")
    return f"""[readiness]
content_revision = "{content_revision}"
map_revision = "{pin['digest']}"

[world_bundle]
content_revision = "{pin['content_revision']}"
digest = "{pin['digest']}"
project_format_version = "{pin['project_format_version']}"
start_floor = {start['floor']}
start_x = {start['x']}
start_y = {start['y']}
world_schema_version = "{pin['world_schema_version']}"
"""


def seal(release):
    """Set the modes, write SHA256SUMS and return the package digest."""
    release.chmod(0o755)
    entries = 1  # SHA256SUMS
    size = 0
    files = []
    for path in release.rglob("*"):
        name = path.relative_to(release).as_posix()
        parts = name.split("/")
        entries += 1
        if len(name) > 512 or len(parts) > 16 or not all(map(PATH_PART.fullmatch, parts)):
            raise ValueError(f"the host refuses the path {name!r}")
        if path.is_symlink() or not (path.is_dir() or path.is_file()):
            raise ValueError(f"{name} is not a regular file or directory")
        if path.is_dir():
            if not any(path.iterdir()):
                raise ValueError(f"{name} is an empty directory, which no manifest line covers")
            path.chmod(0o755)
            continue
        status = path.stat()
        if status.st_nlink != 1:
            raise ValueError(f"{name} has another hard link")
        path.chmod(0o755 if parts[0] == "bin" else 0o644)
        size += status.st_size
        files.append(name)
    lines = [f"{file_sha256(release / name)}  {name}\n" for name in sorted(files)]
    manifest = "".join(lines).encode()
    if entries > MAX_ENTRIES or size > MAX_BYTES or len(manifest) > MAX_MANIFEST_BYTES:
        raise ValueError("the release exceeds the limits of the host")
    (release / MANIFEST).write_bytes(manifest)
    (release / MANIFEST).chmod(0o644)
    return hashlib.sha256(manifest).hexdigest()


def stage(server_binary, world_bundle, content_revision, destination, world_pin=WORLD_PIN):
    pin = json.loads(world_pin.read_bytes())
    pins = content_pins(pin, content_revision)
    npc_pin = STAGING / "npc-data.pin.json"
    if json.loads(npc_pin.read_bytes())["project_revision"] != pin["content_revision"]:
        raise ValueError("the NPC pin and the World pin name different projects")
    destination = destination.resolve(strict=True)
    with tempfile.TemporaryDirectory(prefix=".stage-", dir=destination) as temporary:
        release = pathlib.Path(temporary) / "release"
        for directory in ("bin", "world", "nodespec"):
            (release / directory).mkdir(parents=True)
        shutil.copyfile(server_binary, release / "bin/oteryn-game-server")
        bundle = release / "world/world.otbundle"
        # Refuse an oversized file before it is copied. The copy is what gets checked.
        if os.path.getsize(world_bundle) > MAX_BUNDLE_BYTES:
            raise ValueError("the World bundle is larger than the node reads")
        shutil.copyfile(world_bundle, bundle)
        if bundle_digest(bundle) != pin["digest"]:
            raise ValueError("the World bundle is not the pinned one")
        (release / "nodespec/content.toml").write_text(pins, encoding="utf-8")
        for script, source, target in (
            ("stage_gameplay.py", "content/spells.manifest.json", "gameplay"),
            ("stage_npc_data.py", npc_pin, "npc-data"),
        ):
            subprocess.run(
                [sys.executable, STAGING / script, source, REPOSITORY, release / target],
                check=True,
                stdout=sys.stderr,
            )
        package = seal(release)
        # Fails when the destination already holds this release.
        os.rename(release, destination / package)
    return package


def main():
    parser = argparse.ArgumentParser(description="Assemble one native release for the ADM-03 host.")
    parser.add_argument("--server-binary", type=pathlib.Path, required=True)
    parser.add_argument("--world-bundle", type=pathlib.Path, required=True)
    parser.add_argument("--content-revision", required=True, help="readiness.content_revision")
    parser.add_argument("destination", type=pathlib.Path, help="existing directory for the release")
    arguments = parser.parse_args()
    try:
        package = stage(
            arguments.server_binary,
            arguments.world_bundle,
            arguments.content_revision,
            arguments.destination,
        )
    except (OSError, ValueError, KeyError, TypeError, subprocess.CalledProcessError) as error:
        raise SystemExit(f"stage_release: {error}") from error
    print(package)


if __name__ == "__main__":
    main()
