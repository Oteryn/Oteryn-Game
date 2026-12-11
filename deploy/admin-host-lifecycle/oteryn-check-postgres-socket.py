"""Validate the PostgreSQL Unix socket during deployment qualification."""

import os
from pathlib import Path
import re
import socket
import stat
import sys
import tomllib


def load_socket_directory(path):
    # Deployment qualification runs as root against the installed inventory.
    directory_fd = os.open(path.parent, os.O_DIRECTORY | os.O_NOFOLLOW)
    try:
        metadata = os.fstat(directory_fd)
        if metadata.st_uid != os.geteuid() or metadata.st_mode & 0o022:
            raise ValueError("unsafe host supervisor configuration directory")
        config_fd = os.open(path.name, os.O_NOFOLLOW | os.O_NONBLOCK, dir_fd=directory_fd)
        with os.fdopen(config_fd, "rb") as config:
            metadata = os.fstat(config.fileno())
            if (
                not stat.S_ISREG(metadata.st_mode)
                or metadata.st_nlink != 1
                or metadata.st_uid != os.geteuid()
                or metadata.st_mode & 0o022
            ):
                raise ValueError("unsafe host supervisor configuration file")
            limit = 32 * 1024
            contents = config.read(limit + 1)
    finally:
        os.close(directory_fd)
    if len(contents) > limit:
        raise ValueError("host supervisor configuration exceeds bounds")
    try:
        directory = tomllib.loads(contents.decode("utf-8")).get("postgres_socket")
    except (UnicodeDecodeError, tomllib.TOMLDecodeError):
        raise ValueError("invalid host supervisor TOML") from None
    if not isinstance(directory, str) or not os.path.isabs(directory) or "\0" in directory:
        raise ValueError("postgres_socket must be an absolute Unix socket directory")
    return directory


def check_socket(directory):
    # Match SQLx PgConnectOptions::new(), which defaults to 5432 on parse failure.
    port_digits = re.fullmatch(r"\+?0*([0-9]{1,5})", os.environ.get("PGPORT", ""))
    port = int(port_digits[1]) if port_digits else 5432
    if port > 65535:
        port = 5432
    endpoint = f"{directory}/.s.PGSQL.{port}"
    try:
        with socket.socket(socket.AF_UNIX, socket.SOCK_STREAM) as connection:
            connection.settimeout(3)
            connection.connect(endpoint)
    except OSError as error:
        raise ValueError(
            f"postgres_socket endpoint {endpoint!r} is not reachable from the supervisor service "
            f"({error.strerror or str(error)}). Configure PostgreSQL and postgres_socket "
            "to use /run/postgresql, and check that PostgreSQL is listening there. "
            "PrivateTmp=yes hides host sockets in /tmp and /var/tmp."
        ) from None


if __name__ == "__main__":
    try:
        check_socket(load_socket_directory(Path(sys.argv[1])))
    except (OSError, ValueError) as error:
        sys.exit(f"host supervisor PostgreSQL preflight: {error}")
