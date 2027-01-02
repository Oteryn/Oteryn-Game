"""Preview changes to an OTUI tree in the running live-ui client."""
import argparse
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import time


def snapshot(root):
    return {f: (f.stat().st_mtime_ns, f.stat().st_size)
            for d in ('modules', 'data/styles') for f in (root/d).rglob('*.otui')}


def publish(path, expected, raw):
    if path.read_bytes() != expected:
        raise RuntimeError(f'{path} edited externally. Stopping without replacing it.')
    with tempfile.NamedTemporaryFile(dir=path.parent, delete=False) as tmp:
        tmp.write(raw)
    temp = Path(tmp.name)
    try:
        temp.replace(path)
    finally:
        temp.unlink(missing_ok=True)
    return raw


def run(root, live, once=False):
    target = live/'widget-styles.json'
    original = previous = target.read_bytes()
    manual = json.loads(original)
    if not isinstance(manual, dict):
        raise ValueError('Expected JSON object')
    last = None
    with tempfile.TemporaryDirectory() as d:
        try:
            while True:
                current = snapshot(root)
                if current != last:
                    last = current
                    try:
                        subprocess.run([sys.executable, str(Path(__file__).with_name('import_otui.py')),
                                        str(root), '--out', d], check=True)
                        if current != snapshot(root):
                            continue
                        generated = json.loads((Path(d)/'widget-styles.json').read_bytes())
                        for key, props in manual.items():
                            generated.setdefault(key, {}).update(props)
                        raw = json.dumps(generated, indent=2).encode()
                        if len(raw) > 65536 or len(generated) > 512:
                            raise ValueError('Sheet exceeds editor limits')
                        catalog = live/'otui-catalog.json'
                        data = (Path(d)/'otui-catalog.json').read_bytes()
                        if len(data)>33554432:
                            raise ValueError('Catalog exceeds editor limits')
                        previous = publish(target, previous, raw)
                        with tempfile.NamedTemporaryFile(dir=live, delete=False) as tmp:
                            tmp.write(data)
                        Path(tmp.name).replace(catalog)
                    except (ValueError, subprocess.CalledProcessError):
                        if once:
                            raise
                        print('Import rejected. Retaining last good preview.', file=sys.stderr)
                if once:
                    return
                time.sleep(.65)
        finally:
            if not once and previous != original and target.read_bytes() == previous:
                publish(target, previous, original)


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('root', type=Path)
    parser.add_argument('live', type=Path)
    parser.add_argument('--once', action='store_true')
    args = parser.parse_args()
    try:
        run(args.root, args.live, args.once)
    except KeyboardInterrupt:
        pass
