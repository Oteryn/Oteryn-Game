import importlib.util
import json
import os
import subprocess
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory

spec = importlib.util.spec_from_file_location(
    "check_staging_topology", Path(__file__).with_name("check-staging-topology.py")
)
validator = importlib.util.module_from_spec(spec)
spec.loader.exec_module(validator)


class StagingTopologyTest(unittest.TestCase):
    def setUp(self):
        directory = TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        self.platform_ca = self.root / "platform-ca.crt"
        self.create_ca(self.platform_ca, "Platform CA")
        world = "01890f4c-3b2a-7c01-8d11-9a321b7c0000"
        existing = "oteryn-staging-1"
        self.topology = {
            "world_id": world,
            "existing_channel_key": existing,
            "channel": [],
        }
        routes = {}
        self.published = {"route": routes}
        for slot, key in enumerate((existing, "antica", "obscura", "pythera")):
            channel = f"01890f4c-3b2a-7c01-8d11-9a321b7c{slot + 1:04x}"
            revision = f"rt.1.{slot + 1:032x}"
            routes[key] = {
                "world_id": world,
                "channel_id": channel,
                "host": "staging.game.example",
                "port": 7171 + slot,
                "tls_server_name": f"{key}.game.example",
                "route_revision": revision,
            }
            if key == existing:
                self.topology["existing_channel_id"] = channel
            node_dir = self.root / key
            node_dir.mkdir()
            identity = f"{key}.nodes.example"
            certificate = node_dir / "status.crt"
            self.issue_certificate(certificate, f"DNS:{identity}")
            if key != existing:
                self.topology["channel"].append(
                    {
                        "key": key,
                        "node_config": f"{key}/node.toml",
                        "report_config": f"{key}/report.toml",
                        "holder_slot": slot,
                    }
                )
            scope = f'world_id = "{world}"\nchannel_id = "{channel}"'
            platform = 'peer_name = "platform.example"\nendpoint = "127.0.0.1:7443"'
            (node_dir / "node.toml").write_text(
                f"""[listener]
address = "127.0.0.1:{8171 + slot}"
[scope]
{scope}
[readiness]
route_revision = "{revision}"
[database]
holder_slot = {slot}
[control]
socket_path = "/run/oteryn/{key}.sock"
[launch]
authorization_file = "/var/lib/oteryn/{key}.json"
[platform]
{platform}
client_certificate_file = "{node_dir}/evidence.crt"
client_key_file = "{node_dir}/evidence.key"
[platform.runtime_status]
assignment_epoch = 1
client_certificate_file = "{certificate}"
client_key_file = "{certificate.with_suffix(".key")}"
[platform.recovery_locator]
client_certificate_file = "{node_dir}/locator.crt"
client_key_file = "{node_dir}/locator.key"
""",
                encoding="utf-8",
            )
            (node_dir / "report.toml").write_text(
                f"""{platform}
assignment_epoch = 1
[[scope]]
{scope}
node_identities = ["{identity}"]
[node_certificate_files]
"{identity}" = {json.dumps(str(certificate))}
""",
                encoding="utf-8",
            )

    def openssl(self, *args):
        subprocess.run(
            ["openssl", *args],
            check=True,
            capture_output=True,
        )

    def create_ca(self, path, name):
        self.openssl(
            "req",
            "-x509",
            "-newkey",
            "ec",
            "-pkeyopt",
            "ec_paramgen_curve:P-256",
            "-noenc",
            "-days",
            "1",
            "-subj",
            f"/CN={name}",
            "-addext",
            "basicConstraints=critical,CA:TRUE",
            "-keyout",
            path.with_suffix(".key"),
            "-out",
            path,
        )

    def issue_certificate(self, path, san, *, ca=None, expired=False):
        ca = ca or self.platform_ca
        request = path.with_suffix(".csr")
        self.openssl(
            "req",
            "-new",
            "-newkey",
            "ec",
            "-pkeyopt",
            "ec_paramgen_curve:P-256",
            "-noenc",
            "-subj",
            "/CN=staging topology test",
            "-addext",
            f"subjectAltName={san}",
            "-keyout",
            path.with_suffix(".key"),
            "-out",
            request,
        )
        if expired:
            config = self.root / "ca.cnf"
            database = self.root / "index.txt"
            database.touch()
            config.write_text(
                f"[ca]\ndefault_ca = issuer\n[issuer]\ndatabase = {database}\n"
                f"new_certs_dir = {self.root}\nserial = {self.root / 'serial'}\ndefault_md = sha256\n"
                "policy = names\ncopy_extensions = copy\n[names]\ncommonName = supplied\n",
                encoding="utf-8",
            )
            self.openssl(
                "ca",
                "-config",
                config,
                "-batch",
                "-notext",
                "-rand_serial",
                "-startdate",
                "20000101000000Z",
                "-enddate",
                "20000102000000Z",
                "-cert",
                ca,
                "-keyfile",
                ca.with_suffix(".key"),
                "-in",
                request,
                "-out",
                path,
            )
        else:
            self.openssl(
                "x509",
                "-req",
                "-in",
                request,
                "-copy_extensions",
                "copy",
                "-days",
                "1",
                "-CA",
                ca,
                "-CAkey",
                ca.with_suffix(".key"),
                "-out",
                path,
            )

    def replace(self, filename, old, new):
        path = self.root / filename
        document = path.read_text(encoding="utf-8")
        self.assertIn(old, document)
        path.write_text(document.replace(old, new), encoding="utf-8")

    def check(self):
        validator.check(
            self.topology,
            self.published,
            self.root,
            "oteryn-staging-1/node.toml",
            self.platform_ca,
        )

    def test_accepts_valid_topology(self):
        self.check()
        certificate = self.root / "antica/status.crt"
        issuer = self.root / "obscura/status.crt"
        certificate.write_bytes(certificate.read_bytes() + issuer.read_bytes())
        self.check()

    def test_rejects_shared_gameplay_listener(self):
        self.replace("obscura/node.toml", "127.0.0.1:8173", "127.0.0.1:8172")
        with self.assertRaisesRegex(ValueError, "gameplay listener"):
            self.check()

    def test_rejects_resources_shared_with_existing_node(self):
        for field, new, existing in (
            ("gameplay listener", "127.0.0.1:8172", "127.0.0.1:8171"),
            ("control socket", "antica.sock", "oteryn-staging-1.sock"),
        ):
            with self.subTest(field=field):
                self.replace("antica/node.toml", new, existing)
                with self.assertRaisesRegex(ValueError, field):
                    self.check()
                self.replace("antica/node.toml", existing, new)

    def test_rejects_aliased_socket_path(self):
        self.replace(
            "obscura/node.toml",
            "/run/oteryn/obscura.sock",
            "//run/oteryn/../oteryn/antica.sock/",
        )
        with self.assertRaisesRegex(ValueError, "control socket"):
            self.check()

    def test_rejects_overlapping_gameplay_listener(self):
        previous = "127.0.0.1:8173"
        for address in ("0.0.0.0:8172", "[::]:8172"):
            self.replace("obscura/node.toml", previous, address)
            previous = address
            with (
                self.subTest(address=address),
                self.assertRaisesRegex(ValueError, "gameplay listener"),
            ):
                self.check()

    def test_rejects_unsafe_local_paths(self):
        real = self.root / "run"
        real.mkdir()
        alias = self.root / "alias"
        alias.symlink_to(real, target_is_directory=True)
        for field, antica, obscura in (
            ("control socket", "/run/oteryn/antica.sock", "/run/oteryn/obscura.sock"),
            (
                "launch authorization",
                "/var/lib/oteryn/antica.json",
                "/var/lib/oteryn/obscura.json",
            ),
        ):
            filename = Path(antica).name
            self.replace("antica/node.toml", antica, str(real / filename))
            self.replace("obscura/node.toml", obscura, str(alias / filename))
            with (
                self.subTest(field=field, path="symlink"),
                self.assertRaisesRegex(ValueError, "path is shared"),
            ):
                self.check()
            parent_path = f"{real}/../{filename}"
            self.replace("obscura/node.toml", str(alias / filename), parent_path)
            with (
                self.subTest(field=field, path="parent"),
                self.assertRaisesRegex(ValueError, field),
            ):
                self.check()
            self.replace("obscura/node.toml", parent_path, obscura)

    def test_rejects_invalid_gameplay_listener_syntax(self):
        previous = "127.0.0.1:8172"
        for address in (
            "127.0.0.1:70000",
            "::1:8172",
            "[::1:8172",
            "::1]:8172",
            "[127.0.0.1]:8172",
            "127.0.0.1:+8172",
            "127.0.0.1: 8172",
        ):
            self.replace("antica/node.toml", previous, address)
            previous = address
            with (
                self.subTest(address=address),
                self.assertRaisesRegex(ValueError, "gameplay listener"),
            ):
                self.check()

    def test_rejects_invalid_report_certificate_file(self):
        certificate = self.root / "antica/status.crt"
        relative = os.path.relpath(certificate)
        self.replace("antica/report.toml", str(certificate), relative)
        with (
            self.subTest(path="relative"),
            self.assertRaisesRegex(ValueError, "certificate.*absolute"),
        ):
            self.check()
        self.replace("antica/report.toml", relative, str(certificate))

        leaf = certificate.read_bytes()
        for trailing in (
            b"unexpected text\n",
            b"-----BEGIN CERTIFICATE-----\n!!!!\n-----END CERTIFICATE-----\n",
            b"-----BEGIN CERTIFICATE-----\nYWJj\n-----END CERTIFICATE-----\n",
            b" " * (64 * 1024),
        ):
            with self.subTest(trailing=trailing[:80]):
                certificate.write_bytes(leaf + trailing)
                with self.assertRaisesRegex(ValueError, "certificate.*PEM"):
                    self.check()

    def test_rejects_boolean_holder_slot(self):
        with self.subTest(config="node"):
            self.replace("antica/node.toml", "holder_slot = 1", "holder_slot = true")
            with self.assertRaisesRegex(ValueError, "holder slot"):
                self.check()
        self.replace("antica/node.toml", "holder_slot = true", "holder_slot = 1")
        with self.subTest(config="plan"):
            self.topology["channel"][0]["holder_slot"] = True
            with self.assertRaisesRegex(ValueError, "holder slot"):
                self.check()

    def test_rejects_boolean_assignment_epoch(self):
        with self.subTest(config="report"):
            self.replace(
                "antica/report.toml", "assignment_epoch = 1", "assignment_epoch = true"
            )
            with self.assertRaisesRegex(ValueError, "assignment reporter"):
                self.check()
        self.replace(
            "antica/report.toml", "assignment_epoch = true", "assignment_epoch = 1"
        )
        with self.subTest(config="node"):
            self.replace(
                "antica/node.toml", "assignment_epoch = 1", "assignment_epoch = true"
            )
            with self.assertRaisesRegex(ValueError, "assignment reporter"):
                self.check()

    def test_rejects_invalid_dns_identity(self):
        self.replace(
            "antica/report.toml", "antica.nodes.example", "Antica.nodes.example"
        )
        self.issue_certificate(
            self.root / "antica/status.crt", "DNS:Antica.nodes.example"
        )
        with self.assertRaisesRegex(ValueError, "assignment reporting identity"):
            self.check()

    def test_rejects_wrong_certificate_mapping(self):
        self.replace(
            "antica/report.toml",
            str(self.root / "antica/status.crt"),
            str(self.root / "obscura/status.crt"),
        )
        with self.assertRaisesRegex(ValueError, "certificate DNS SAN"):
            self.check()

    def test_rejects_expired_certificate(self):
        self.issue_certificate(
            self.root / "antica/status.crt", "DNS:antica.nodes.example", expired=True
        )
        with self.assertRaisesRegex(ValueError, "certificate.*expired"):
            self.check()

    def test_rejects_wrong_ca_certificate(self):
        wrong_ca = self.root / "wrong-ca.crt"
        self.create_ca(wrong_ca, "Different CA")
        self.issue_certificate(
            self.root / "antica/status.crt", "DNS:antica.nodes.example", ca=wrong_ca
        )
        with self.assertRaisesRegex(ValueError, "certificate.*issuer"):
            self.check()


if __name__ == "__main__":
    unittest.main()
