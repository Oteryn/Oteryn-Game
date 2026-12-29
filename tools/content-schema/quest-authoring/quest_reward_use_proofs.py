"""Import real-dispatch PostgreSQL completion markers for reward-only quests.

Proofs qualify the existing bundle USE / durable once-claim mint owner. They do
not assert source fidelity, map coverage, or full quest walkthrough playability.
"""
from __future__ import annotations

import argparse
import hashlib
import json
from pathlib import Path
import re
import subprocess

PROOFS = 'tools/content-schema/quest-authoring/samples/completion-matrix/reward-use-proofs'


def digest(value):
    return hashlib.sha256(json.dumps(value, sort_keys=True, separators=(',', ':')).encode()).hexdigest()


def load(root, claims):
    qualified = set()
    for path in sorted((root / PROOFS).glob('*.json')):
        proof = json.loads(path.read_text())
        if proof['schema'] != 'OTERYN_QUEST_REWARD_USE_PROOF/v1':
            raise ValueError('Unknown reward USE proof: ' + str(path))
        test = root / proof['test_file']
        if hashlib.sha256(test.read_bytes()).hexdigest() != proof['test_sha256']:
            raise ValueError('Reward USE test changed; rerun PostgreSQL: ' + str(test))
        source = test.read_text()
        for case in proof['cases']:
            key = case['claim_key']
            if (case['duration_seconds'] < 0.01 or
                    case['claim_sha256'] != digest(claims[key]) or
                    'fn ' + case['test'] + '()' not in source or
                    case['marker'] not in source):
                raise ValueError('Stale or skipped reward USE proof: ' + key)
            qualified.add(key)
    return qualified


NEXTEST_RECORD = re.compile(
    r'^(?:\S+Z\s+)?\s*(?P<status>\S.*?)\s+\[\s*(?P<duration>[0-9]+\.[0-9]+)s\]\s+'
    r'(?:\(\s*\d+/\s*\d+\)\s+)?oteryn-gameplay-dispatch\s+(?P<path>\S+)\s*$')
PG_ENV = re.compile(r'^(?:\S+Z\s+)?\s*OTERYN_TEST_POSTGRES_ADMIN_URL: \S+', re.MULTILINE)
NEXTEST_SUMMARY = re.compile(
    r'^(?:\S+Z\s+)?\s*Summary \[\s*[0-9.]+s\] \d+ tests? run: \d+ passed', re.MULTILINE)


CHECKOUT = re.compile(r'^(?:\S+Z\s+)?\S*git checkout --progress --force (?P<sha>[0-9a-f]{40})\s*$', re.MULTILINE)


def nextest_passes(logs, module, names, run_sha):
    """One exact PASS record per owned case from CI nextest PostgreSQL harness logs.

    nextest prints a status record with the case duration instead of the case's
    stdout marker. Every record of an owned case counts: its status field must be
    exactly PASS (not TIMEOUT-PASS, TRY n PASS, FLAKY, XFAIL, LEAK or a failure),
    it must be the case's only record, and the log that holds it must show the
    PostgreSQL admin URL configured for the run, nextest's completion summary and
    a single checkout of run_sha, the commit the job executed.
    """
    suffix = '::postgres_tests::' + module + '::'
    records = {}
    for index, text in enumerate(logs):
        for line in text.splitlines():
            match = NEXTEST_RECORD.match(line)
            if match is None or suffix not in match['path']:
                continue
            name = match['path'].rsplit('::', 1)[-1]
            if name in names and match['path'].endswith(suffix + name):
                records.setdefault(name, []).append((match['status'], float(match['duration']), index))
    passed = {}
    for name in sorted(names):
        found = records.get(name, [])
        if len(found) != 1 or found[0][0] != 'PASS' or found[0][1] < 0.01:
            raise ValueError('Missing, failed, duplicated or skipped PostgreSQL case: ' + name)
        text = logs[found[0][2]]
        if PG_ENV.search(text) is None or NEXTEST_SUMMARY.search(text) is None:
            raise ValueError('PostgreSQL case is not from a completed PostgreSQL harness run: ' + name)
        if {match['sha'] for match in CHECKOUT.finditer(text)} != {run_sha}:
            raise ValueError(f'PostgreSQL case log was not checked out at the run commit {run_sha}: ' + name)
        passed[name] = found[0][1]
    return passed


def assert_run_source(root, path, run_sha):
    """The checkout's test source must be the exact bytes the CI run executed."""
    shown = subprocess.run(['git', '-C', str(root), 'show', f'{run_sha}:{path}'],
                           capture_output=True, check=False)
    if shown.returncode != 0:
        raise ValueError(f'Cannot read {path} at run commit {run_sha}')
    if shown.stdout != (Path(root) / path).read_bytes():
        raise ValueError(f'{path} differs from the run commit {run_sha}; rerun PostgreSQL')


def import_log(root, packet, log, batch=None, nextest=False, run_sha=None):
    import qready1_reward_use_proofs as qready1
    from quest_completion_matrix import load_reward_claims

    # QREADY1 derives its cases from the Rust tests and checks the full binding set.
    if packet == {'test_file': qready1.TEST} and batch is None:
        if isinstance(log, Path):
            log = log.read_text()
        return qready1.generate(root, log, nextest=nextest, run_sha=run_sha)

    claims = load_reward_claims(root)
    source = root / packet['test_file']
    count = len(packet['cases'])
    passed = None
    if nextest:
        if not run_sha or re.fullmatch(r'[0-9a-f]{40}', run_sha) is None:
            raise ValueError('CI nextest evidence requires the full 40-hex run commit')
        assert_run_source(root, packet['test_file'], run_sha)
        logs = [log] if isinstance(log, str) else list(log)
        passed = nextest_passes(logs, source.stem, {case['test'] for case in packet['cases']}, run_sha)
    else:
        text = log if isinstance(log, str) else log.read_text()
        if not re.search(rf'test result: ok\. {count} passed; 0 failed;', text):
            raise ValueError(f'Expected all {count} QREADY2 PostgreSQL cases to pass')
    cases = []
    titles = list(dict.fromkeys(case['wiki_title'] for case in packet['cases']))
    selected = titles if batch is None else titles[([0, 6, 12][batch-1]):([6, 12, 17][batch-1])]
    for case in packet['cases']:
        if case['wiki_title'] not in selected:
            continue
        marker = 'QREADY2_' + case['test'].removeprefix('qready2_').upper()
        if passed is not None:
            if marker not in source.read_text():
                raise ValueError('PostgreSQL case has no completion marker: ' + marker)
            matches = [str(passed[case['test']])]
        else:
            matches = re.findall(r'POSTGRES_CASE_COMPLETED ' + re.escape(marker) + r' duration=([0-9.]+)s', text)
        if len(matches) != 1 or float(matches[0]) < 0.01:
            raise ValueError('Missing, duplicated or skipped PostgreSQL case: ' + marker)
        cases.append({**case, 'marker': marker, 'duration_seconds': float(matches[0]),
                      'claim_sha256': digest(claims[case['claim_key']])})
    proof = {'schema': 'OTERYN_QUEST_REWARD_USE_PROOF/v1',
             'runtime_path': 'bundle_chest::use_bundle_chest -> reward_claim_mint',
             'test_file': packet['test_file'],
             'test_sha256': hashlib.sha256(source.read_bytes()).hexdigest(), 'cases': cases}
    if nextest:
        proof['run_sha'] = run_sha
    return proof


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--root', type=Path, default=Path(__file__).resolve().parents[3])
    parser.add_argument('--packet', type=Path, required=True)
    parser.add_argument('--log', type=Path, required=True, action='append',
                        help='PG run log; repeat with --nextest for CI partition logs')
    parser.add_argument('--nextest', action='store_true',
                        help='Read nextest PASS lines from the CI PostgreSQL harness partition logs')
    parser.add_argument('--run-sha', help='CI head commit whose PostgreSQL harness produced the --nextest logs')
    parser.add_argument('--output', type=Path, required=True)
    parser.add_argument('--batch', type=int, choices=(1, 2, 3))
    args = parser.parse_args()
    if len(args.log) > 1 and not args.nextest:
        parser.error('Several logs are accepted only with --nextest')
    if args.nextest:
        logs = [log.read_text() for log in args.log]
    else:
        logs = args.log[0].read_text()
    proof = import_log(args.root, json.loads(args.packet.read_text()), logs, args.batch,
                       args.nextest, args.run_sha)
    args.output.parent.mkdir(parents=True, exist_ok=True)
    args.output.write_text(json.dumps(proof, indent=2) + '\n')
    print(f"Qualified {len(proof['cases'])} real-dispatch PostgreSQL reward USE cases")


if __name__ == '__main__':
    main()
