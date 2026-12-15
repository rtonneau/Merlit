import { test } from 'vitest';
import assert from 'node:assert/strict';
import { toggleTag, makePrimary } from '../src/primaryTag.js';

// scenario: dashboard/Primary tag comes first
test('a ticked tag goes among the sorted others, the primary stays first', () => {
  assert.deepEqual(toggleTag(['radiolysis', 'kinetics', 'proton'], 'flash', true), ['radiolysis', 'flash', 'kinetics', 'proton']);
  assert.deepEqual(toggleTag([], 'pfas', true), ['pfas']);
  assert.deepEqual(toggleTag(['pfas'], 'pfas', true), ['pfas']);
});

// scenario: dashboard/Primary tag comes first
test('unticking the primary promotes the first of the sorted others', () => {
  assert.deepEqual(toggleTag(['radiolysis', 'proton', 'kinetics'], 'radiolysis', false), ['kinetics', 'proton']);
  assert.deepEqual(toggleTag(['radiolysis', 'proton', 'kinetics'], 'proton', false), ['radiolysis', 'kinetics']);
  assert.deepEqual(toggleTag(['pfas'], 'pfas', false), []);
});

// scenario: dashboard/Primary tag comes first
test('the star moves a tag to the front, the others sorted', () => {
  assert.deepEqual(makePrimary(['flash', 'radiolysis', 'geant4-dna'], 'geant4-dna'), ['geant4-dna', 'flash', 'radiolysis']);
  assert.deepEqual(makePrimary(['flash', 'kinetics'], 'nope'), ['flash', 'kinetics']);
});
