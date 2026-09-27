import { afterAll, beforeAll, describe, test } from 'vitest';
import { toFixture, writeFixture } from './fixtures';
import { RustProcess } from './peers';
import { SCENARIOS } from './scenarios';
import { fullSync, runSession } from './session';

// Writes conformance/fixtures/*.json. Run with npm run conformance:record.
const RECORD_SEEDS = [101, 202, 303, 404];

describe.runIf(process.env.RECORD_FIXTURES)('record fixtures', () => {
  let rust: RustProcess;
  beforeAll(() => {
    rust = new RustProcess();
  });
  afterAll(() => rust?.close());

  test.each(SCENARIOS.map(s => [s.name, s] as const))('scenario %s', async (name, scenario) => {
    const peers = await scenario.run(rust);
    await fullSync(peers);
    writeFixture(await toFixture(name, peers));
  });

  test.each(RECORD_SEEDS)('random session %i', async seed => {
    const peers = await runSession(rust, { seed, steps: 120 });
    writeFixture(await toFixture(`random-${seed}`, peers));
  });
});
