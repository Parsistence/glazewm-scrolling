// Unit tests for `self-healing-provider.js`. Run with `node --test` from
// this folder.
import assert from 'node:assert/strict';
import test from 'node:test';

import { createSelfHealingProvider } from './self-healing-provider.js';

/** Creates a self-healing provider with fake providers and timer. */
function setup({ stop = async () => {} } = {}) {
  const providers = [];
  const changes = [];
  const timers = [];

  createSelfHealingProvider(
    () => {
      const provider = {
        stopCount: 0,
        onOutput: callback => (provider.output = callback),
        onError: callback => (provider.error = callback),
        stop: () => {
          provider.stopCount += 1;
          return stop();
        },
      };
      providers.push(provider);
      return provider;
    },
    output => changes.push(output),
    callback => timers.push(callback),
  );

  return { providers, changes, timers };
}

test('passes on outputs without replacing the provider', () => {
  const { providers, changes, timers } = setup();
  providers[0].output(90);
  providers[0].output(89);

  assert.deepEqual(changes, [90, 89]);
  assert.equal(providers.length, 1);
  assert.equal(timers.length, 0);
});

test('replaces the provider once after repeated errors', async () => {
  const { providers, changes, timers } = setup();
  providers[0].output(90);
  providers[0].error('stale');
  providers[0].error('stale');
  assert.equal(timers.length, 1);

  await timers[0]();
  assert.equal(providers[0].stopCount, 1);
  assert.equal(providers.length, 2);

  providers[1].output(88);
  assert.deepEqual(changes, [90, null, 88]);
});

test('replaces the provider if stopping it fails', async t => {
  t.mock.method(console, 'warn', () => {});
  const { providers, changes, timers } = setup({
    stop: async () => {
      throw new Error('Failed to send shutdown signal to provider.');
    },
  });
  providers[0].error('No battery found.');
  await timers[0]();

  providers[1].output(88);
  assert.deepEqual(changes, [null, 88]);
});

test('keeps retrying while new providers fail', async () => {
  const { providers, timers } = setup();
  providers[0].error('stale');
  await timers[0]();
  providers[1].error('stale');
  await timers[1]();

  assert.equal(providers.length, 3);
});
