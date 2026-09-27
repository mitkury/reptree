import { afterAll, beforeAll, describe, expect, test } from 'vitest';
import { RepTree } from '../js/src/index';
import { readFixtures } from './fixtures';
import { JsPeer, RustPeer, RustProcess } from './peers';
import { SCENARIOS } from './scenarios';
import { fullSync, runSession } from './session';
import { sharedState, snapshotJs } from './snapshot';

// CONFORMANCE_SEEDS=500 npm run test:conformance for a longer run; CONFORMANCE_SEED=123 to replay one.
const SEEDS = process.env.CONFORMANCE_SEED
  ? [Number(process.env.CONFORMANCE_SEED)]
  : Array.from({ length: Number(process.env.CONFORMANCE_SEEDS ?? 16) }, (_, i) => i + 1);

let rust: RustProcess;
beforeAll(() => {
  rust = new RustProcess();
});
afterAll(() => rust?.close());

describe('mixed JS and Rust peers', () => {
  test.each(SEEDS)('random session, seed %i', async seed => {
    const peers = await runSession(rust, { seed, steps: 250 });

    // A saved tree (all ops) loads the same in both implementations and matches the replica it came from.
    for (const peer of peers) {
      const ops = await peer.primary.allOps();
      const fromJs = await JsPeer.fromOps('reader', ops).snapshot();
      const rustReader = await RustPeer.fromOps(rust, 'reader', ops);
      expect(await rustReader.snapshot()).toEqual(fromJs);
      expect(sharedState(fromJs)).toEqual(sharedState(await peer.primary.snapshot()));
      await rustReader.close();
    }
    for (const peer of peers) await peer.close();
  });

  test('every twin pair checked after every step', async () => {
    const peers = await runSession(rust, { seed: 9001, steps: 150, peers: 5, checkAllEveryStep: true });
    for (const peer of peers) await peer.close();
  });
});

describe('scenarios', () => {
  test.each(SCENARIOS.map(s => [s.name, s] as const))('%s', async (_, scenario) => {
    const peers = await scenario.run(rust);
    for (const p of peers) await p.expectTwinsEqual(scenario.name);
    await fullSync(peers);
    for (const p of peers) await p.expectTwinsEqual(`${scenario.name} after full sync`);

    const shared = async (i: number) => {
      const s = sharedState(await peers[i].primary.snapshot());
      return scenario.rootMayDiffer ? { ...s, root: null } : s;
    };
    for (let i = 1; i < peers.length; i++) expect(await shared(i)).toEqual(await shared(0));
    for (const p of peers) await p.close();
  });
});

describe('recorded fixtures', () => {
  const fixtures = readFixtures();

  test('fixtures exist', () => {
    expect(fixtures.length, 'run npm run conformance:record').toBeGreaterThan(0);
  });

  // Rust replays the same files in rust/tests/fixtures.rs. If JS behavior changes on purpose,
  // re-record with npm run conformance:record and review the diff.
  test.each(fixtures.map(f => [f.name, f] as const))('JS still produces %s', (_, fixture) => {
    for (const peer of fixture.peers) {
      const tree = new RepTree(peer.peerId);
      for (const batch of peer.inputs) tree.merge(batch);
      expect(snapshotJs(tree), `${fixture.name} / ${peer.peerId}`).toEqual(peer.snapshot);
      tree.dispose();
    }
  });
});
