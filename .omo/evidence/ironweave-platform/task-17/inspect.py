"""Inspect JSON produced by the acceptance run independently of the Rust reader."""
import json
from pathlib import Path

here = Path(__file__).resolve().parent
policies = here.parents[3] / 'fixtures/orders/policies'
records = {}
for path in sorted((here / 'archive').rglob('*.json')):
    raw = path.read_bytes()
    assert b'SENSITIVE_' not in raw, path
    envelope = json.loads(raw)
    assert envelope['format_version'] == 1, path
    document = envelope['data']
    if 'results' in document:
        records[document['id']] = document
    for example in document.get('dataset', document)['examples']:
        expected = example['reference']
        citation = expected['citation']
        source = (policies / (citation['source_id'] + '.txt')).read_bytes()
        _, start, end = citation['chunk_id'].split('-')
        assert source[int(start):int(end)].decode() == expected['quote']
    print(f'{path.relative_to(here)} verified source bytes and redaction')

assert set(records) == {'baseline', 'candidate', 'expanded'}
old, changed, expanded = [records[k] for k in ('baseline', 'candidate', 'expanded')]
assert old['dataset'] == changed['dataset']
assert old['dataset']['revision'] == 1 and expanded['dataset']['revision'] == 2
assert old['target']['settings'] == {'delivery': True}
assert changed['target']['settings'] == {'delivery': False}
assert all(r['evaluator'] == {'name': 'exact-match', 'version': '1'} for r in records.values())
assert {key for key in old['results'] if old['results'][key] != changed['results'][key]} == {'order-delivery'}
assert expanded['results']['production-delivery']['assessment'] == {'status': 'scored', 'score': 0}
assert expanded['dataset']['examples'][:-1] == old['dataset']['examples']
print('3 experiments, 2 dataset revisions, one regression (order-delivery), replay score 0')
