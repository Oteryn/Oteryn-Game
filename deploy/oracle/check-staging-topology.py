#!/usr/bin/env python3
"""Check N4P-4 Game scope configuration against the operator's Platform receipts."""

import argparse
import posixpath
import re
import ssl
import uuid
from ipaddress import ip_address
from pathlib import Path, PurePosixPath

import tomllib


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


def local_path(value, field):
    path = PurePosixPath(value)
    require(path.is_absolute(), f"{field} must be absolute")
    # Linux treats a double leading slash as the same root.
    return posixpath.normpath("/" + str(path).lstrip("/"))


def check_node_certificate(path, identity, key):
    # CPython's OpenSSL decoder reads the first PEM certificate in the chain.
    leaf = ssl._ssl._test_decode_cert(path)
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
        host, _, port = node["listener"]["address"].rpartition(":")
        listener = (ip_address(host.removeprefix("[").removesuffix("]")), int(port))
        require(listener not in listeners, f"{key}: gameplay listener is shared")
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
