import { test } from 'vitest';
import assert from 'node:assert/strict';
import { COMMANDS, INFO, groupErrors, running, startUrl, statusLine, summary } from '../src/maintenance/maintenance.js';
import { VIEWS } from '../src/screen/index.js';
import type { CommandStatus, MaintenanceState } from '../src/generated/api.js';

const idle: CommandStatus = { state: 'idle', progress: null, ended: null, error: null, result: null };
const state = (over: Partial<MaintenanceState>): MaintenanceState => ({ check: idle, rebuild: idle, vectors: idle, templates: idle, ...over });

test('the view has the four commands, and the agent can switch to it', () => {
  assert.deepEqual([...COMMANDS], ['check', 'rebuild', 'vectors', 'templates']);
  assert.ok((VIEWS as readonly string[]).includes('Maintenance'));
  assert.equal(startUrl('vectors'), '/api/maintenance/vectors');
});

// scenario: dashboard/Vectors and templates ask first
test('only the vectors and the templates ask first, and say what is at stake', () => {
  assert.equal(INFO.check.ask, null);
  assert.equal(INFO.rebuild.ask, null);
  assert.match(INFO.vectors.ask ?? '', /several minutes.*downloaded/);
  assert.match(INFO.templates.ask ?? '', /overwritten/);
});

// scenario: dashboard/Run goes on while the user works elsewhere
test('a running command is found in the state, so the view polls and shows it on return', () => {
  assert.equal(running(null), null);
  assert.equal(running(state({})), null);
  const s = state({ vectors: { ...idle, state: 'running', progress: '3 of 9 texts embedded' } });
  assert.equal(running(s), 'vectors');
  assert.equal(statusLine(s.vectors), 'Running: 3 of 9 texts embedded');
});

test('the status line gives the time of the end, or the reason of a failure', () => {
  assert.equal(statusLine({ ...idle, state: 'done', ended: '2026-12-15T10:20:30' }), 'Done at 2026-12-15 10:20:30.');
  assert.equal(statusLine({ ...idle, state: 'failed', ended: '2026-12-15T10:20:30', error: 'boom' }), 'Failed at 2026-12-15 10:20:30: boom');
});

test('the summaries count what each command found or did', () => {
  assert.equal(summary({ kind: 'check', papers: 4, errors: [], warnings: ['w'] }), '4 paper(s): 0 error(s), 1 warning(s).');
  assert.equal(summary({ kind: 'rebuild', files: [{ file: 'a', error: null }, { file: 'b', error: 'x' }] }), '1 of 2 file(s) built.');
  assert.equal(summary({ kind: 'vectors', embedded: 2, total: 5 }), '2 of 5 text(s) embedded.');
  assert.equal(summary({ kind: 'templates', lines: [] }), 'No template file changed.');
});

// scenario: dashboard/Check lists its problems
test('the errors of a check are grouped by paper, the errors of no paper last', () => {
  const e = (message: string, paper: string | null) => ({ message, paper, kind: 'k' });
  const groups = groupErrors([e('a', null), e('b', '2020_A'), e('c', '2021_B'), e('d', '2020_A')]);
  assert.deepEqual(
    groups.map((g) => [g.paper, g.errors.map((x) => x.message)]),
    [['2020_A', ['b', 'd']], ['2021_B', ['c']], [null, ['a']]],
  );
  assert.deepEqual(groupErrors([]), []);
});
