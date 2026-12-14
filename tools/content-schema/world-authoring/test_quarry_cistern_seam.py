"""Synthetic Quarry admission fixture and bounded two-region seam checks."""

import base64
import io
import json
import subprocess
import sys
import unittest
from contextlib import redirect_stderr, redirect_stdout
from copy import deepcopy
from pathlib import Path
from tempfile import TemporaryDirectory

import quarry_cistern as cistern
from test_quarry_cistern import PlacementFixture


class QuarryCisternSeam(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.document = cistern.read_json(cistern.DESCRIPTOR)
        cls.staging = PlacementFixture(cls.document)
        palette = cls.staging.placements
        indexes = {
            entry["source_item_id"]: i for i, entry in enumerate(palette["palette"])
        }
        ground, wall = indexes[351], indexes[230]
        cls.apertures = {(32514, 31026, 10), (32514, 31031, 10)}
        cls.admission = {
            (x, y, 10): (
                x,
                y,
                0,
                0,
                (),
                [(ground, 0, None)]
                + ([(wall, 0, None)] if (x, y, 10) in cls.apertures else []),
            )
            for y in range(31020, 31040)
            for x in range(
                32514, 32538 if y in {31026, 31028, 31030, 31031, 31032} else 32526
            )
        }
        cls.address = (10, 127, 121)

    def project_seam(self, candidate, *, admission=None, read_region=None):
        return cistern.project_seam(
            self.document,
            self.admission if admission is None else admission,
            candidate,
            placements=self.staging.placements,
            read_region=self.staging.region if read_region is None else read_region,
        )

    def test_round_trips_preserve_staging_and_other_quarry_cells(self):
        candidate = deepcopy(self.admission)
        result = self.project_seam(candidate)
        self.assertEqual(candidate, self.admission)
        z10 = cistern.cells(result["quarry"])[1]
        z11 = cistern.cells(result["cistern"])[1]
        placements = self.staging.placements
        base = cistern.build(
            self.document, placements=placements, read_region=self.staging.region
        )
        _, _, original = self.staging.region(placements, self.address)
        self.assertEqual(original, {pos: z10[pos] for pos in original})
        self.assertEqual(
            {p for p, tile in candidate.items() if z10[p] != tile}, self.apertures
        )
        for p in self.apertures:
            self.assertEqual(z10[p], (*candidate[p][:5], candidate[p][5][:1]))
        self.assertEqual(len(z10) - len(original) - len(candidate), 6)
        old_cistern = cistern.cells(base["merged"])[1]
        self.assertEqual(z11.keys(), old_cistern.keys())
        self.assertEqual(
            {p for p, tile in old_cistern.items() if z11[p] != tile}, {base["pads"][1]}
        )
        for source, target in [
            ((32513, 31025, 10), base["pads"][0]),
            (base["pads"][1], (32513, 31034, 10)),
        ]:
            floors = {10: z10, 11: z11}
            index, depth, attrs = floors[source[2]][source][5][-1]
            self.assertEqual(placements["palette"][index]["source_item_id"], 1949)
            self.assertEqual((depth, attrs), (0, {"teleport": target}))
            self.assertEqual(len(floors[target[2]][target][5]), 1)
        transitions = result["transitions"]
        self.assertEqual(len(transitions), 2)
        for record, (source, target) in zip(
            transitions,
            [
                ((32513, 31025, 10), base["pads"][0]),
                (base["pads"][1], (32513, 31034, 10)),
            ],
            strict=True,
        ):
            self.assertEqual(record["object"]["key"], "oteryn:item.tibia.i1949")
            self.assertEqual(record["transition_kind"], "teleport")
            for field, position in (("from", source), ("to", target)):
                self.assertEqual(
                    tuple(record[field][key] for key in ("x", "y", "floor")), position
                )
        self.assertTrue(
            all(
                tile[5][-1][2] is None
                for p, tile in z10.items()
                if p
                in {
                    tuple(point)
                    for point in self.document["quarry"]["reserved"].values()
                }
            )
        )
        self.assertEqual(self.project_seam(candidate), result)

    def test_rejects_edited_or_already_open_aperture_without_mutation(self):
        for aperture in sorted(self.apertures):
            for opened in (True, False):
                edited = deepcopy(self.admission)
                tile = edited[aperture]
                if opened:
                    edited[aperture] = (*tile[:5], tile[5][:1])
                else:
                    tile[5].append(tile[5][-1])
                before = deepcopy(edited)
                with self.subTest(aperture=aperture, opened=opened):
                    with self.assertRaisesRegex(ValueError, "prior Quarry admission"):
                        self.project_seam(edited)
                    self.assertEqual(edited, before)

    def test_rejects_malformed_admission_even_when_candidate_matches(self):
        malformed = deepcopy(self.admission)
        tile = malformed[min(self.apertures)]
        tile[5].append(tile[5][-1])
        with self.assertRaisesRegex(ValueError, "aperture"):
            self.project_seam(deepcopy(malformed), admission=malformed)

    def test_rejects_occupied_seam_and_staging_overlap(self):
        inherited = self.staging.region
        for occupied in ((32513, 31033, 10), (32514, 31026, 10)):
            with self.subTest(occupied=occupied):

                def region_with_collision(placements, address, occupied=occupied):
                    path, raw, tiles = inherited(placements, address)
                    if address == self.address:
                        tiles[occupied] = (*occupied[:2], 0, 0, (), [])
                    return path, raw, tiles

                with self.assertRaisesRegex(ValueError, "overlap"):
                    self.project_seam(self.admission, read_region=region_with_collision)

    def staging_inputs(self):
        index = json.loads(self.staging.raw[cistern.INDEX])
        capture = json.loads(self.staging.raw[cistern.CAPTURE])
        z10, z11, _, _ = cistern.placement_paths(self.document)
        base = self.staging.raw[z10]
        _, inherited = cistern.cells(base)
        admission = deepcopy(self.admission)
        egress = tuple(self.document["quarry"]["reserved"]["egress"])
        tile = admission[egress]
        portal = next(
            i for i, row in enumerate(index["palette"]) if row["source_item_id"] == 1949
        )
        tile[5].append((portal, 0, {"teleport": (32516, 31030, 9)}))
        admitted = cistern.encode_overlay(self.address, inherited | admission)
        peer = (32512, 31026, 10)
        before = cistern.encode_overlay(
            self.address,
            inherited | admission | {peer: (*peer[:2], *tile[2:5], tile[5][:1])},
        )
        _, old_counts, _, _, _ = cistern.region_facts(base, index["palette"])
        _, counts, _, _, _ = cistern.region_facts(before, index["palette"])
        row = next(row for row in index["regions"] if row["path"] == z10)
        row.update(
            sha256=cistern.digest(before), items=counts["items"], tiles=counts["tiles"]
        )
        for key in index["totals"]:
            index["totals"][key] += counts[key] - old_counts[key]
        capture["totals"] = index["totals"].copy()
        capture["bytes_on_disk"] += len(before) - len(base)
        capture["tiles_by_floor"]["10"] += counts["tiles"] - old_counts["tiles"]
        capture["palette"]["families"]["item"]["occurrences"] += (
            counts["items"] - old_counts["items"]
        )
        capture["item_attributes"]["teleport"] += 1
        previous = {
            z10: before,
            z11: self.staging.raw[z11],
            cistern.INDEX: cistern.metadata.canonical(index),
            cistern.CAPTURE: cistern.metadata.canonical(capture),
        }
        options = {
            "quarry_base": base,
            "quarry_admission": admitted,
            "rat_spawns": [
                (32532, 31026, 10),
                (32533, 31032, 10),
                (32514, 31022, 8),
                (32518, 31022, 9),
            ],
            "descriptor_bytes": cistern.DESCRIPTOR.read_bytes(),
        }
        return previous, options, z10, z11, peer

    def test_stage_overlay_accounts_for_decoded_deltas_and_keeps_peer_and_return(self):
        previous, options, z10, z11, peer = self.staging_inputs()
        before = previous.copy()
        result = cistern.stage_overlay(previous, **options)
        files, transitions = result
        self.assertEqual(previous, before)
        self.assertEqual(set(files), set(previous))
        index, new_index = (
            json.loads(data[cistern.INDEX]) for data in (previous, files)
        )
        old_capture, capture = (
            json.loads(data[cistern.CAPTURE]) for data in (previous, files)
        )
        self.assertEqual(new_index["palette"], index["palette"])
        self.assertEqual(new_index["shards"], index["shards"])
        self.assertEqual(new_index["source"], capture["source"])
        self.assertEqual(new_index["totals"], capture["totals"])
        for key, delta in (("tiles", 428), ("items", 428), ("regions", 0)):
            self.assertEqual(new_index["totals"][key] - index["totals"][key], delta)
        self.assertEqual(
            capture["tiles_by_floor"]["10"] - old_capture["tiles_by_floor"]["10"], 6
        )
        self.assertEqual(
            capture["tiles_by_floor"]["11"] - old_capture["tiles_by_floor"]["11"], 422
        )
        self.assertEqual(
            capture["item_attributes"]["teleport"]
            - old_capture["item_attributes"]["teleport"],
            2,
        )
        self.assertEqual(
            capture["palette"]["families"]["item"]["occurrences"]
            - old_capture["palette"]["families"]["item"]["occurrences"],
            428,
        )
        self.assertEqual(
            capture["bytes_on_disk"] - old_capture["bytes_on_disk"],
            sum(len(files[path]) - len(previous[path]) for path in (z10, z11)),
        )
        self.assertEqual(
            new_index["totals"]["sectors"] - index["totals"]["sectors"],
            sum(
                len(cistern.codec.parse_region(files[path])[3])
                - len(cistern.codec.parse_region(previous[path])[3])
                for path in (z10, z11)
            ),
        )
        old_cells, new_cells = (
            cistern.cells(data[z10])[1] for data in (previous, files)
        )
        for at in (
            peer,
            tuple(self.document["quarry"]["reserved"]["egress"]),
            *options["rat_spawns"][:2],
        ):
            self.assertEqual(old_cells[at], new_cells[at])
        self.assertEqual(cistern.donor_delta(capture), {"items": 428, "tiles": 428})
        self.assertEqual(len(transitions), 2)
        for record in transitions:
            (binding,) = record["source_bindings"]
            self.assertEqual(
                binding["source_revision"], cistern.digest(options["descriptor_bytes"])
            )
            self.assertEqual(binding["source_key"], "oteryn:source.siltglass_cistern")
            self.assertEqual(
                binding["target"]["key"], record["declaration"]["identity"]["key"]
            )
        self.assertEqual(
            cistern.stage_overlay(previous, **options, published=result), result
        )

    def test_stage_refuses_fingerprint_drift_and_protected_rat_collision(self):
        previous, options, z10, _, _ = self.staging_inputs()
        files, transitions = cistern.stage_overlay(previous, **options)
        with self.assertRaisesRegex(ValueError, "fingerprint"):
            cistern.stage_overlay(
                previous, **options, published=(files | {z10: b"wrong"}, transitions)
            )
        with self.assertRaisesRegex(ValueError, "fingerprint"):
            cistern.stage_overlay(files, **options)
        bad_index = json.loads(previous[cistern.INDEX])
        next(row for row in bad_index["regions"] if row["path"] == z10)["sha256"] = (
            "0" * 64
        )
        with self.assertRaisesRegex(ValueError, "fingerprint"):
            cistern.stage_overlay(
                previous | {cistern.INDEX: cistern.metadata.canonical(bad_index)},
                **options,
            )
        protected = options | {
            "rat_spawns": options["rat_spawns"][:3] + [(32513, 31033, 10)]
        }
        with self.assertRaisesRegex(ValueError, "overlap"):
            cistern.stage_overlay(previous, **protected)

        with self.assertRaisesRegex(ValueError, "Immutable Quarry admission"):
            cistern.stage_overlay(
                previous,
                **(
                    options
                    | {
                        "quarry_admission": previous[
                            next(path for path in previous if "-z11-" in path)
                        ]
                    }
                ),
            )

    def test_source_cli_builds_and_checks_exact_published_bytes(self):
        with TemporaryDirectory() as temp:
            root = Path(temp)
            before, options, _, _, _ = self.staging_inputs()
            operands = self.write_cli_operands(root, before, options)
            expected, transitions = cistern.stage_overlay(before, **options)
            output = root / "candidate"
            commands = [*operands, "--output", str(output)]
            with redirect_stdout(io.StringIO()):
                self.assertEqual(cistern.main(["project", *commands]), 0)
                self.assertEqual(cistern.main(["check", *commands]), 0)
            for path, data in expected.items():
                self.assertEqual((output / path).read_bytes(), data)
            self.assertEqual(
                (output / cistern.TRANSITION_EXPORT).read_bytes(),
                cistern.metadata.canonical(transitions),
            )
            with redirect_stderr(io.StringIO()) as errors:
                self.assertEqual(cistern.main(["project", *commands]), 1)
            self.assertIn("already exists", errors.getvalue())
            transition_path = output / cistern.TRANSITION_EXPORT
            altered = b" " + transition_path.read_bytes()
            transition_path.write_bytes(altered)
            with redirect_stderr(io.StringIO()) as errors:
                self.assertEqual(cistern.main(["check", *commands]), 1)
            self.assertIn(cistern.TRANSITION_EXPORT, errors.getvalue())
            self.assertEqual(transition_path.read_bytes(), altered)

    def test_source_cli_checks_changed_unmanaged_terrain_without_rewriting(self):
        with TemporaryDirectory() as temp:
            root = Path(temp)
            before, options, z10, _, peer = self.staging_inputs()
            operands = self.write_cli_operands(root, before, options)
            output = root / "candidate"
            commands = [*operands, "--output", str(output)]
            with redirect_stdout(io.StringIO()):
                self.assertEqual(cistern.main(["project", *commands]), 0)
            original = (output / z10).read_bytes()
            _, tiles = cistern.cells(before[z10])
            x, y, _, house, zones, items = tiles[peer]
            tiles[peer] = (x, y, 1, house, zones, items)
            revised = cistern.encode_overlay(self.address, tiles)
            index = json.loads(before[cistern.INDEX])
            capture = json.loads(before[cistern.CAPTURE])
            next(row for row in index["regions"] if row["path"] == z10)["sha256"] = (
                cistern.digest(revised)
            )
            capture["bytes_on_disk"] += len(revised) - len(before[z10])
            before.update(
                {
                    z10: revised,
                    cistern.INDEX: cistern.metadata.canonical(index),
                    cistern.CAPTURE: cistern.metadata.canonical(capture),
                }
            )
            self.write_cli_operands(root, before, options)
            with redirect_stderr(io.StringIO()) as errors:
                self.assertEqual(cistern.main(["check", *commands]), 1)
            self.assertIn(z10, errors.getvalue())
            self.assertEqual((output / z10).read_bytes(), original)
            refreshed = root / "refreshed"
            with redirect_stdout(io.StringIO()):
                self.assertEqual(
                    cistern.main(["project", *operands, "--output", str(refreshed)]), 0
                )
            self.assertEqual(
                cistern.cells((refreshed / z10).read_bytes())[1][peer], tiles[peer]
            )

    def test_source_cli_rejects_missing_and_nonmatching_operands_before_output(self):
        with TemporaryDirectory() as temp:
            root = Path(temp)
            before, options, z10, z11, _ = self.staging_inputs()
            operands = self.write_cli_operands(root, before, options)
            destination = root / "missing-output"
            commands = [*operands, "--output", str(destination)]
            (root / "previous" / z10).unlink()
            with redirect_stderr(io.StringIO()) as errors:
                self.assertEqual(cistern.main(["project", *commands]), 1)
            self.assertIn("Missing pre-Cistern operand", errors.getvalue())
            self.assertFalse(destination.exists())
            self.write_cli_operands(root, before, options)
            with redirect_stdout(io.StringIO()):
                self.assertEqual(cistern.main(["project", *commands]), 0)
            original = (destination / z10).read_bytes()
            (root / "admission.b3").write_bytes(before[z11])
            with redirect_stderr(io.StringIO()) as errors:
                self.assertEqual(cistern.main(["check", *commands]), 1)
            self.assertIn(
                "Immutable Quarry admission differs from its base bytes",
                errors.getvalue(),
            )
            self.assertEqual((destination / z10).read_bytes(), original)

    @staticmethod
    def write_cli_operands(root, before, options):
        previous = root / "previous"
        for name, raw in before.items():
            path = previous / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_bytes(raw)
        (root / "base.b3").write_bytes(options["quarry_base"])
        (root / "admission.b3").write_bytes(options["quarry_admission"])
        (root / "rats.json").write_text(json.dumps(options["rat_spawns"]))
        return [
            "--pre-cistern",
            str(previous),
            "--quarry-base",
            str(root / "base.b3"),
            "--quarry-admission",
            str(root / "admission.b3"),
            "--rat-spawns",
            str(root / "rats.json"),
        ]

    def test_resident_verifier_checks_regenerated_regions_proof_and_transition_shards(
        self,
    ):
        with TemporaryDirectory() as temp:
            root = Path(temp)
            before, options, qpath, _, _ = self.staging_inputs()
            operands = self.write_cli_operands(root, before, options)
            expected, transitions = cistern.stage_overlay(before, **options)
            published = root / "resident"
            transition_files = cistern.metadata.shard_files(
                "Transition.Teleport", transitions
            )
            descriptor = cistern.DESCRIPTOR.relative_to(cistern.ROOT).as_posix()
            for path, raw in (
                expected | transition_files | {descriptor: options["descriptor_bytes"]}
            ).items():
                target = published / path
                target.parent.mkdir(parents=True, exist_ok=True)
                target.write_bytes(raw)

            command = ["verify", *operands, "--output", str(published)]
            with redirect_stdout(io.StringIO()):
                self.assertEqual(cistern.main(command), 0)

            qaddr, tiles = cistern.cells(expected[qpath])
            aperture = min(self.apertures)
            tile = tiles[aperture]
            ground = next(
                i
                for i, row in enumerate(json.loads(expected[cistern.INDEX])["palette"])
                if row["source_item_id"] == 231
            )
            tiles[aperture] = (*tile[:5], [(ground, 0, None)])
            edited = cistern.encode_overlay(qaddr, tiles)
            index = json.loads(expected[cistern.INDEX])
            capture = json.loads(expected[cistern.CAPTURE])
            for doc in (index, capture):
                doc["source"][cistern.SOURCE]["regions"][qpath]["after"] = (
                    cistern.digest(edited)
                )
            next(row for row in index["regions"] if row["path"] == qpath)["sha256"] = (
                cistern.digest(edited)
            )
            capture["bytes_on_disk"] += len(edited) - len(expected[qpath])
            for path, raw in {
                qpath: edited,
                cistern.INDEX: cistern.metadata.canonical(index),
                cistern.CAPTURE: cistern.metadata.canonical(capture),
            }.items():
                (published / path).write_bytes(raw)
            with redirect_stderr(io.StringIO()) as errors:
                self.assertEqual(cistern.main(command), 1)
            self.assertIn(qpath, errors.getvalue())
            self.assertEqual((published / qpath).read_bytes(), edited)

            for path, raw in expected.items():
                (published / path).write_bytes(raw)
            capture = json.loads(expected[cistern.CAPTURE])
            capture["source"][cistern.SOURCE]["sha256"] = "0" * 64
            capture_path = published / cistern.CAPTURE
            capture_path.write_bytes(cistern.metadata.canonical(capture))
            with redirect_stderr(io.StringIO()) as errors:
                self.assertEqual(cistern.main(command), 1)
            self.assertIn(cistern.CAPTURE, errors.getvalue())
            capture_path.write_bytes(expected[cistern.CAPTURE])

            descriptor_path = published / descriptor
            descriptor_path.write_bytes(options["descriptor_bytes"] + b" ")
            with redirect_stderr(io.StringIO()) as errors:
                self.assertEqual(cistern.main(command), 1)
            self.assertIn(descriptor, errors.getvalue())
            descriptor_path.write_bytes(options["descriptor_bytes"])

            shard = next(path for path in transition_files if "/teleports-" in path)
            records = json.loads(transition_files[shard])
            records["records"][0]["source_bindings"][0]["source_revision"] = "0" * 64
            (published / shard).write_bytes(cistern.metadata.canonical(records))
            with redirect_stderr(io.StringIO()) as errors:
                self.assertEqual(cistern.main(command), 1)
            self.assertIn("Cistern Transition records differ", errors.getvalue())

    def test_authenticated_quarry_mount_replays_resident_without_writing(self):
        import drift_watch_quarry as quarry
        from quarry_cistern_mount import rat_sites
        from quarry_cistern_transitions import overlay_outputs as transition_outputs

        root = cistern.ROOT
        outputs = self.staging.raw.copy()
        rats = rat_sites(lambda path: (root / path).read_bytes())
        index, capture = (
            json.loads(outputs[path]) for path in (cistern.INDEX, cistern.CAPTURE)
        )
        (ground,) = (
            i for i, row in enumerate(index["palette"]) if row["source_item_id"] == 351
        )
        for x, y, z in rats:
            if z not in self.document["warrens"]["floors"]:
                continue
            address = z, x // 256, y // 256
            path = (cistern.PLACEMENTS / cistern.codec.region_name(*address)).as_posix()
            raw = cistern.encode_overlay(
                address, {(x, y, z): (x, y, 0, 0, (), [(ground, 0, None)])}
            )
            outputs[path] = raw
            index["regions"].append(
                {"path": path, "sha256": cistern.digest(raw), "tiles": 1, "items": 1}
            )
            index["shards"].append(path)
            for key in index["totals"]:
                index["totals"][key] += 1
            capture["tiles_by_floor"][str(z)] = 1
            capture["bytes_on_disk"] += len(raw)
            capture["palette"]["families"]["item"]["occurrences"] += 1
        capture["totals"] = index["totals"].copy()
        outputs[cistern.INDEX] = cistern.metadata.canonical(index)
        outputs[cistern.CAPTURE] = cistern.metadata.canonical(capture)
        original = outputs.copy()

        transitions = quarry.overlay_outputs(outputs, root)
        snapshot = outputs.copy()
        self.assertEqual(len(transitions), 2)
        self.assertEqual(quarry.overlay_outputs(outputs, root), transitions)
        self.assertEqual(outputs, snapshot)
        expected = transition_outputs(root, transitions)
        self.assertEqual(transition_outputs(root, transitions, expected), expected)
        for path in original.keys() - set(cistern.placement_paths(self.document)):
            self.assertEqual(original[path], outputs[path])
        self.check_legacy_quarry_recovery(original, snapshot)

        qregion = outputs[quarry.REGION]
        qaddr, tiles = cistern.cells(qregion)
        # Rehash an edited untouched peer. The reconstructed predecessor must still differ.
        peer = next(iter(cistern.cells(original[quarry.REGION])[1]))
        x, y, flags, house, zones, items = tiles[peer]
        tiles[peer] = (x, y, flags ^ 1, house, zones, items)
        changed = cistern.encode_overlay(qaddr, tiles)
        resident_index = json.loads(outputs[cistern.INDEX])
        (entry,) = (
            row for row in resident_index["regions"] if row["path"] == quarry.REGION
        )
        entry["sha256"] = cistern.digest(changed)
        corrupted = outputs | {
            cistern.INDEX: cistern.metadata.canonical(resident_index),
            quarry.REGION: changed,
        }
        damaged = corrupted.copy()
        with self.assertRaisesRegex(ValueError, "pre-projection fingerprint"):
            quarry.overlay_outputs(corrupted, root)
        self.assertEqual(corrupted, damaged)

    @staticmethod
    def link_target_catalogues(root):
        for directory in (
            "content/items/definitions",
            "content/world/objects",
            "content/world/terrain",
            "content/world/worlds",
        ):
            (root / directory).mkdir(parents=True, exist_ok=True)
            for path in (cistern.ROOT / directory).glob("*.json"):
                (root / directory / path.name).symlink_to(path)

    def test_quarry_check_uses_target_stock_catalogue(self):
        import drift_watch_quarry as quarry
        from quarry_cistern_mount import rat_sites

        with TemporaryDirectory() as work:
            root = Path(work)
            self.link_target_catalogues(root)
            paths = set(quarry.OUTPUTS) | set(quarry.RECOVERY_INPUTS)
            for x, y, z in rat_sites(lambda path: (quarry.ROOT / path).read_bytes()):
                if z in self.document["warrens"]["floors"]:
                    name = cistern.codec.region_name(z, x // 256, y // 256)
                    paths.add((cistern.PLACEMENTS / name).as_posix())
            for path in paths:
                target = root / path
                target.parent.mkdir(parents=True, exist_ok=True)
                target.symlink_to(quarry.ROOT / path)

            quarry.publish(root, check=True, recover_only=False)

            pad = self.document["terrain"]["pad"]
            start = pad["terrain_shard"]
            shard = (
                root / f"content/world/terrain/terrain-{start:05}-{start + 499:05}.json"
            )
            terrain = cistern.read_json(shard)
            record = next(
                row
                for row in terrain["records"]
                if row["identity"]["key"] == f"oteryn:terrain.tibia.i{pad['item']}"
            )
            record["walkable"]["value"] = False
            shard.unlink()
            shard.write_bytes(cistern.metadata.canonical(terrain))
            with self.assertRaisesRegex(ValueError, "not admitted stock Terrain"):
                quarry.publish(root, check=True, recover_only=False)

    def test_default_report_reads_resident_cistern(self):
        with redirect_stdout(io.StringIO()) as output:
            self.assertEqual(cistern.main([]), 0)
        stats = json.loads(output.getvalue())
        self.assertEqual(stats["new_tiles"], 422)
        self.assertEqual(stats["loop_steps"], {"full": 62, "short": 24})

    def check_legacy_quarry_recovery(self, original, resident_outputs):
        import drift_watch_quarry as quarry

        inputs = {
            path: (quarry.ROOT / path).read_bytes() for path in quarry.RECOVERY_INPUTS
        }
        quarry_only = original.copy()
        quarry.quarry_outputs(quarry_only, quarry.ROOT)
        cases = (
            (False, False, True),
            (True, False, True),
            (True, True, True),
            (False, False, False),
        )
        for resident, mismatch, recover_only in cases:
            with (
                self.subTest(
                    resident=resident, mismatch=mismatch, recover_only=recover_only
                ),
                TemporaryDirectory() as work,
            ):
                root = Path(work)
                self.link_target_catalogues(root)
                files = (
                    resident_outputs
                    if resident
                    else original | {quarry.REGION: quarry_only[quarry.REGION]}
                )
                for path, data in (files | inputs).items():
                    target = root / path
                    target.parent.mkdir(parents=True, exist_ok=True)
                    target.write_bytes(data)
                after = {path: quarry_only[path] for path in quarry.QUARRY_OUTPUTS}
                if mismatch:
                    after[quarry.SUMMARY] += b"\n"
                raw = quarry.canonical(
                    {
                        "inputs": {
                            quarry.DESCRIPTOR: quarry.digest(inputs[quarry.DESCRIPTOR])
                        },
                        "before": {
                            path: quarry.digest(original[path])
                            for path in quarry.QUARRY_OUTPUTS
                        },
                        "after": {
                            path: base64.b64encode(data).decode("ascii")
                            for path, data in after.items()
                        },
                    }
                )
                receipt = root / quarry.RECOVERY
                receipt.parent.mkdir()
                recorded = quarry.digest(raw).encode("ascii") + b"\n" + raw
                receipt.write_bytes(recorded)
                if mismatch:
                    with self.assertRaisesRegex(ValueError, "predecessor differs"):
                        quarry.publish(root, check=False, recover_only=True)
                    self.assertEqual(receipt.read_bytes(), recorded)
                elif recover_only:
                    quarry.publish(root, check=False, recover_only=True)
                    self.assertFalse(receipt.exists())
                else:
                    cli = [sys.executable, quarry.__file__, "--root", str(root)]
                    pending = subprocess.run(
                        [*cli, "--check"], check=False, capture_output=True
                    )
                    self.assertEqual(pending.returncode, 1)
                    self.assertIn(b"publication is pending", pending.stderr)
                    self.assertEqual(receipt.read_bytes(), recorded)
                    self.assertEqual(
                        {path: (root / path).read_bytes() for path in quarry.OUTPUTS},
                        {path: files[path] for path in quarry.OUTPUTS},
                    )
                    subprocess.run(cli, check=True, capture_output=True)
                    self.assertFalse(receipt.exists())
                    capture = cistern.read_json(root / quarry.SUMMARY)
                    self.assertIn(cistern.SOURCE, capture["source"])
                    subprocess.run([*cli, "--check"], check=True, capture_output=True)
                expected = (
                    resident_outputs if resident or not recover_only else quarry_only
                )
                self.assertEqual(
                    {path: (root / path).read_bytes() for path in quarry.OUTPUTS},
                    {path: expected[path] for path in quarry.OUTPUTS},
                )
