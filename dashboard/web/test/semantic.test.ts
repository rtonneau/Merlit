import { test } from 'vitest';
import assert from 'node:assert/strict';
import { failureText, groupResults, relatedRows, relatedUrl, semanticUrl } from '../src/semantic/semantic.js';
import { VIEWS } from '../src/screen/index.js';
import type { SemanticResult } from '../src/generated/api.js';

// scenario: dashboard/Word matching and reranking can be turned off
test('the requests carry the query, the mode and the limit, encoded', () => {
  assert.equal(semanticUrl(' e-aq decay & O2 ', true), '/api/semantic?q=e-aq%20decay%20%26%20O2&hybrid=1&rerank=1&limit=10');
  assert.equal(semanticUrl('x', false, 5), '/api/semantic?q=x&hybrid=0&rerank=1&limit=5');
  assert.equal(semanticUrl('x', true, 5, false), '/api/semantic?q=x&hybrid=1&rerank=0&limit=5');
  assert.equal(relatedUrl(' Chappuis_2024 '), '/api/related?key=Chappuis_2024&limit=10');
});

const result: SemanticResult = {
  query: 'q',
  hybrid: true,
  reranked: false,
  papers: [
    {
      key: 'A_2020',
      folder: '2020_A_x',
      title: 'Paper A',
      score: 0.032787,
      card_similarity: 0.5123,
      passages: [1, 2, 3, 4].map((n) => ({ source: n === 2 ? ('si' as const) : ('main' as const), page: n, similarity: 0.7 - n / 100, text: `t${String(n)}` })),
    },
    { key: 'B_2021', folder: '2021_B_y', title: 'Paper B', score: 0.01, card_similarity: null, passages: [] },
  ],
};

// scenario: dashboard/Papers are shown with their passages
test('results are grouped by paper with at most 3 passages, page, source and similarity', () => {
  const rows = groupResults(result);
  assert.equal(rows.length, 2);
  assert.deepEqual(rows[0], {
    key: 'A_2020',
    folder: '2020_A_x',
    title: 'Paper A',
    score: '0.0328',
    card: '0.51',
    passages: [
      { where: 'p. 1', page: 1, si: false, similarity: '0.69', text: 't1' },
      { where: 'SI p. 2', page: 2, si: true, similarity: '0.68', text: 't2' },
      { where: 'p. 3', page: 3, si: false, similarity: '0.67', text: 't3' },
    ],
  });
  assert.equal(rows[1]?.card, null);
  assert.deepEqual(rows[1]?.passages, []);
  assert.deepEqual(groupResults({ query: 'q', hybrid: false, reranked: false, papers: [] }), []);
});

// scenario: dashboard/Related papers are listed
test('related papers show the similarity to 2 decimals', () => {
  assert.deepEqual(relatedRows({ key: 'A', papers: [{ key: 'B', folder: 'fb', title: 'T', similarity: 0.8349 }] }), [
    { key: 'B', folder: 'fb', title: 'T', similarity: '0.83' },
  ]);
});

test('a failed request shows the server text, else the status', async () => {
  assert.equal(await failureText({ status: 503, json: () => Promise.resolve({ error: 'run `merlit embed`' }) }), 'run `merlit embed`');
  assert.equal(await failureText({ status: 502, json: () => Promise.reject(new Error('x')) }), 'HTTP 502');
});

test('Semantic is a registered view', () => {
  assert.ok((VIEWS as readonly string[]).includes('Semantic'));
});
