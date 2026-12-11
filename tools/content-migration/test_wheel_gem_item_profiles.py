"""Source-backed Atelier admission and refusal boundaries of the native overlay."""
import copy
import hashlib
import json
import shutil
import tempfile
import unittest
from pathlib import Path

import wheel_gem_item_profiles as wheel
from import_cyclopedia_global import load_weights

ROOT = Path(__file__).resolve().parents[2]
PROFILES = 'content/items/definitions/spell-native-profiles.json'
MANIFEST = 'content/spells.manifest.json'
CYCLOPEDIA = 'docs/reference/content-prep/item-cyclopedia-capture-1'


def encoded(value):
    return (json.dumps(value, indent=2, ensure_ascii=False) + '\n').encode()


def order(record):
    key = record['production_definition']['production_key']
    number = int(key.rsplit('i', 1)[1])
    return number == 40450, number


class WheelGemProfilesTests(unittest.TestCase):
    def packet(self):
        return json.loads((ROOT / wheel.PATH).read_bytes())

    def base(self):
        document = json.loads((ROOT / PROFILES).read_bytes())
        document['records'] = [record for record in document['records']
                               if record['production_definition']['production_key'] not in wheel.KEYS]
        return {PROFILES: encoded(document), MANIFEST: (ROOT / MANIFEST).read_bytes()}

    def test_all_seventeen_inputs_keep_source_weights_and_existing_profiles(self):
        generated = self.base()
        before = json.loads(generated[PROFILES])['records']
        wheel.admit(ROOT, generated, PROFILES, MANIFEST, order, encoded)
        after = json.loads(generated[PROFILES])['records']
        retained = [record for record in after
                    if record['production_definition']['production_key'] not in wheel.KEYS]
        self.assertEqual(retained, before)
        added = [record for record in after
                 if record['production_definition']['production_key'] in wheel.KEYS]
        self.assertEqual(len(added), 17)
        self.assertEqual({row['production_definition']['production_key'] for row in added}, wheel.KEYS)
        client = load_weights(ROOT)
        for record in added:
            item = int(record['production_definition']['production_key'].rsplit('i', 1)[1])
            # The donor weights stay in WEIGHTS for the capture proof; the overlay carries the client weight.
            self.assertEqual(record['semantics']['physical']['value']['weight']['value'], client[item])
            self.assertEqual(record['semantics']['stack'], wheel.STACK)
            self.assertEqual(record['admission'], wheel.ADMISSION)
            self.assertEqual(record['semantics']['trade_restrictions'], wheel.MARKETABILITY)
        self.assertEqual(json.loads(generated[MANIFEST])['item_profiles']['sha256'],
                         hashlib.sha256(generated[PROFILES]).hexdigest())
        before_retry = copy.deepcopy(generated)
        with self.assertRaisesRegex(ValueError, 'WHEEL_GEM_PROFILE_DUPLICATE'):
            wheel.admit(ROOT, generated, PROFILES, MANIFEST, order, encoded)
        self.assertEqual(generated, before_retry)

    def test_client_weight_override_evidence_retains_the_raw_donor(self):
        evidence = self.packet()['client_weight_override']
        self.assertEqual((evidence['item_id'], evidence['primary_weight'], evidence['client_weight']),
                         (46626, 500, 10))

    def test_client_weight_override_is_closed_to_greater_fragment(self):
        self.assertEqual(wheel.client_weight(46626, 500), 10)
        self.assertEqual(wheel.client_weight(46625, 500), 500)

    def test_client_weight_override_rejects_drifted_primary(self):
        with self.assertRaisesRegex(ValueError, 'WHEEL_GEM_CLIENT_WEIGHT_PRIMARY:46626'):
            wheel.client_weight(46626, 10)

    def test_wrong_source_identity_stack_weight_and_admission_refuse_before_outputs(self):
        for mutation in ('source', 'identity', 'stack', 'weight', 'admission',
                         'market_unknown', 'market_false', 'tradeable'):
            with self.subTest(mutation=mutation), tempfile.TemporaryDirectory() as temporary:
                root = Path(temporary)
                packet = self.packet()
                first = packet['records'][0]
                if mutation == 'source':
                    primary = next(row for row in packet['sources'] if row['path'] == 'data/items/items.xml')
                    primary['revision'] = '0' * 40
                elif mutation == 'identity':
                    first['production_definition']['production_key'] = 'oteryn:item.tibia.i46627'
                elif mutation == 'stack':
                    first['semantics']['stack']['value']['stack_max']['value'] = 101
                elif mutation == 'weight':
                    greater = next(row for row in packet['records']
                                   if row['production_definition']['production_key'] == 'oteryn:item.tibia.i46626')
                    # Neither the donor weight (500) nor the client weight (10) is this value.
                    greater['semantics']['physical']['value']['weight']['value'] = 11
                elif mutation == 'admission':
                    first['admission']['legal_destinations'].append('Other')
                elif mutation == 'market_unknown':
                    first['semantics']['trade_restrictions'] = {'state': 'UNKNOWN'}
                elif mutation == 'market_false':
                    first['semantics']['trade_restrictions']['value']['marketable']['value'] = False
                else:
                    first['semantics']['trade_restrictions']['value']['tradeable'] = wheel.KNOWN(True)
                target = root / wheel.PATH
                target.parent.mkdir(parents=True)
                target.write_bytes(encoded(packet))
                shutil.copytree(ROOT / CYCLOPEDIA, root / CYCLOPEDIA)
                generated = self.base()
                before = copy.deepcopy(generated)
                error = (self.assertRaisesRegex(ValueError, '^WHEEL_GEM_SOURCE_PIN$')
                         if mutation == 'source' else self.assertRaises(ValueError))
                with error:
                    wheel.admit(root, generated, PROFILES, MANIFEST, order, encoded)
                self.assertEqual(generated, before)

    def test_marketability_requires_explicit_primary_market_metadata(self):
        for item, category in ((44608, 15), (46625, 9)):
            flags = {'flags.market': True, 'market.category': category,
                     'market.trade_as_object_id': item, 'market.show_as_object_id': item}
            trade = wheel.source_marketability(item, flags)
            self.assertEqual(trade['state'], 'KNOWN')
            self.assertEqual(trade['value']['marketable'], {'state': 'KNOWN', 'value': True})
            self.assertEqual({key: value for key, value in trade['value'].items()
                              if key != 'marketable'}, {
                'tradeable': {'state': 'UNKNOWN'}, 'vocations': {'state': 'UNKNOWN'},
                'account_binding_policy': {'state': 'UNKNOWN'},
                'character_binding_policy': {'state': 'UNKNOWN'},
            })
            # Neither an absent flag nor another item's market alias proves this
            # exact definition. No broad trade/binding facts may be manufactured.
            for key in flags:
                for replacement in (None, False if key == 'flags.market' else 0):
                    with self.subTest(item=item, key=key, replacement=replacement):
                        wrong = dict(flags)
                        if replacement is None:
                            del wrong[key]
                        else:
                            wrong[key] = replacement
                        with self.assertRaisesRegex(ValueError, 'WHEEL_GEM_MARKET_SOURCE'):
                            wheel.source_marketability(item, wrong)
            trade['value']['tradeable'] = wheel.KNOWN(True)
            self.assertEqual(wheel.source_marketability(item, flags)['value']['tradeable'],
                             {'state': 'UNKNOWN'})

    def test_source_capture_rejects_substituted_bytes_before_parsing(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            path = root / 'data/items/items.xml'
            path.parent.mkdir(parents=True)
            path.write_bytes(b'<items/>')
            with self.assertRaisesRegex(ValueError, 'WHEEL_GEM_SOURCE_BLOB:data/items/items.xml'):
                wheel.capture(root)


if __name__ == '__main__':
    unittest.main()
