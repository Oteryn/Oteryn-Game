#!/usr/bin/env python3
"""Check N4P-4 Game scope configuration against the operator's Platform receipts."""

import argparse
import os
import re
import ssl
import uuid
from ipaddress import ip_address
from pathlib import Path, PurePosixPath
from tempfile import TemporaryDirectory

import tomllib


MAX_PEM_BYTES = 64 * 1024
PEM_CERTIFICATE = re.compile(
    rb"-----BEGIN CERTIFICATE-----\r?\n"
    rb"[A-Za-z0-9+/\r\n]+={0,2}\r?\n"
    rb"-----END CERTIFICATE-----(?=\r?\n|$)"
)


def load(path):
    with path.open("rb") as source:
        return tomllib.load(source)


def require(condition, field):
    if not condition:
        raise ValueError(field)


def canonical_id(value):
    parsed = uuid.UUID(value)
    require(parsed.version == 7 and str(parsed) == value, "canonical UUIDv7 required")
    return value


def valid_dns_name(value):
    return len(value) <= 253 and all(
        re.fullmatch(r"[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?", label)
        for label in value.split(".")
    )


def route_host(value):
    try:
        return str(ip_address(value))
    except ValueError:
        host = value.lower().rstrip(".")
        require(valid_dns_name(host), "invalid route host")
        return host


def parse_listener(value, key):
    field = f"{key}: invalid gameplay listener"
    match = re.fullmatch(
        r"(?:([0-9.]+)|\[([0-9a-fA-F:.]+)(?:%([0-9]+))?\]):([0-9]+)", value
    )
    require(match, field)
    ipv4, ipv6, scope, port = match.groups()
    try:
        address = ip_address(ipv4 or ipv6)
    except ValueError as error:
        raise ValueError(field) from error
    require(address.version == (4 if ipv4 else 6), field)
    if scope is not None:
        scope = scope.lstrip("0") or "0"
        require(len(scope) <= 10 and int(scope) <= 0xFFFFFFFF, field)
    port = port.lstrip("0") or "0"
    require(len(port) <= 5 and int(port) <= 65535, field)
    return address, int(port)


def listeners_overlap(left, right):
    host, port = left
    other_host, other_port = right
    if port != other_port:
        return False
    if host.version == other_host.version:
        return host == other_host or host.is_unspecified or other_host.is_unspecified
    # Linux's IPv6 wildcard also binds IPv4 on the same port.
    ipv6 = host if host.version == 6 else other_host
    return ipv6.is_unspecified


def local_path(value, field):
    path = PurePosixPath(value)
    require(path.is_absolute(), f"{field} must be absolute")
    require(".." not in path.parts, f"{field} must not contain '..'")
    return os.path.realpath(path, strict=False)


def check_node_certificate(path, identity, key):
    path = Path(path)
    require(path.is_absolute(), f"{key}: report certificate path must be absolute")
    field = f"{key}: invalid report certificate PEM chain"
    with path.open("rb") as source:
        pem = source.read(MAX_PEM_BYTES + 1)
    require(len(pem) <= MAX_PEM_BYTES, field)
    pem = pem.lstrip()
    require(pem, field)

    # The OpenSSL decoder reads one certificate per call.
    leaf = None
    with TemporaryDirectory() as directory:
        block_path = Path(directory) / "certificate.pem"
        while pem:
            block = PEM_CERTIFICATE.match(pem)
            require(block, field)
            block_path.write_bytes(block[0] + b"\n")
            try:
                certificate = ssl._ssl._test_decode_cert(str(block_path))
            except (ssl.SSLError, ValueError) as error:
                raise ValueError(field) from error
            if leaf is None:
                leaf = certificate
            pem = pem[block.end():].lstrip()

    dns_names = [name for kind, name in leaf.get("subjectAltName", ()) if kind == "DNS"]
    require(
        dns_names == [identity],
        f"{key}: certificate DNS SAN differs from its node identity",
    )


def check(topology, published, root):
    world = canonical_id(topology["world_id"])
    plan = topology["channel"]
    routes = published["route"]
    planned_keys = {node["key"] for node in plan}
    existing_key = topology["existing_channel_key"]
    require(
        len(plan) == len(planned_keys) == 3
        and set(routes) == planned_keys | {existing_key},
        "expected three staged routes and the existing route",
    )

    channels = {world}
    endpoints = set()
    revisions = set()
    for key, route in routes.items():
        endpoint = (route_host(route["host"]), route["port"])
        route_host(route["tls_server_name"])
        revision = route["route_revision"]
        identifier = canonical_id(route["channel_id"])
        require(
            route["world_id"] == world and identifier not in channels,
            f"{key}: WorldId or ChannelId mismatch",
        )
        require(
            type(route["port"]) is int
            and 1 <= route["port"] <= 65535
            and endpoint not in endpoints,
            f"{key}: invalid or shared public endpoint",
        )
        require(
            re.fullmatch(r"rt\.[1-9][0-9]*\.[0-9a-f]{32}", revision)
            and revision not in revisions,
            f"{key}: invalid or shared route revision",
        )
        channels.add(identifier)
        endpoints.add(endpoint)
        revisions.add(revision)

    require(
        routes[existing_key]["channel_id"] == topology["existing_channel_id"],
        "existing ChannelId changed",
    )
    identities = set()
    listeners = set()
    sockets = set()
    launch_files = set()
    reporting_files = set()
    slots = {0}
    for item in plan:
        key = item["key"]
        route = routes[key]
        node = load(root / item["node_config"])
        report = load(root / item["report_config"])
        scope = {"world_id": world, "channel_id": route["channel_id"]}
        require(
            all(node["scope"][field] == value for field, value in scope.items()),
            f"{key}: node scope differs from its Registry receipt",
        )
        require(
            node["readiness"]["route_revision"] == route["route_revision"],
            f"{key}: readiness route revision differs from its publication receipt",
        )
        listener = parse_listener(node["listener"]["address"], key)
        require(
            not any(listeners_overlap(listener, other) for other in listeners),
            f"{key}: gameplay listener is shared",
        )
        listeners.add(listener)

        slot = item["holder_slot"]
        node_slot = node["database"]["holder_slot"]
        require(
            type(slot) is int
            and type(node_slot) is int
            and node_slot == slot
            and slot not in slots,
            f"{key}: PostgreSQL holder slot is wrong or shared",
        )
        slots.add(slot)
        socket = local_path(
            node["control"]["socket_path"], f"{key}: control socket path"
        )
        launch_file = local_path(
            node["launch"]["authorization_file"], f"{key}: launch authorization path"
        )
        require(
            socket not in sockets and launch_file not in launch_files,
            f"{key}: control socket or launch authorization path is shared",
        )
        sockets.add(socket)
        launch_files.add(launch_file)

        platform = node["platform"]
        status = platform["runtime_status"]
        locator = platform["recovery_locator"]
        epoch = status["assignment_epoch"]
        require(
            type(epoch) is int
            and 1 <= epoch <= (1 << 53) - 1
            and type(report["assignment_epoch"]) is int
            and report["assignment_epoch"] == epoch
            and report["peer_name"] == platform["peer_name"]
            and report["endpoint"] == platform["endpoint"],
            f"{key}: node and assignment reporter disagree",
        )
        require(len(report["scope"]) == 1, f"{key}: expected one assignment scope")
        assignment = report["scope"][0]
        names = assignment["node_identities"]
        require(
            all(assignment[field] == value for field, value in scope.items())
            and len(names) == 1
            and isinstance(names[0], str)
            and "." in names[0]
            and valid_dns_name(names[0])
            and names[0] not in identities
            and set(report["node_certificate_files"]) == {names[0]},
            f"{key}: assignment reporting identity or scope is wrong or shared",
        )
        check_node_certificate(
            report["node_certificate_files"][names[0]], names[0], key
        )
        identities.add(names[0])
        for descriptor in (platform, status, locator):
            for field in ("client_certificate_file", "client_key_file"):
                path = PurePosixPath(descriptor[field])
                require(path.is_absolute() and path not in reporting_files,
                        f"{key}: reporting certificate or key path is relative or shared")
                reporting_files.add(path)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("root", type=Path, help="staging Game config directory on oteryn-vps")
    parser.add_argument("published_routes", type=Path, help="operator inventory from Platform receipts")
    args = parser.parse_args()
    topology = Path(__file__).with_name("staging-topology.toml")
    try:
        check(load(topology), load(args.published_routes), args.root)
    except (OSError, KeyError, TypeError, ValueError) as error:
        parser.exit(1, f"staging topology refused ({error})\n")
    print("Staging topology verified for Antica, Obscura and Pythera")


if __name__ == "__main__":
    main()
