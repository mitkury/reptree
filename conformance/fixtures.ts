import { readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import type { NodeOperation } from '../js/src/index';
import type { TwinPeer } from './session';
import type { Snapshot } from './snapshot';

/**
 * A recorded session. To replay a peer: create an empty tree with its peer id, merge every input batch
 * in order, and compare with the snapshot. `cargo test` replays these without Node (rust/tests/fixtures.rs).
 */
export type Fixture = {
  name: string;
  peers: { peerId: string; inputs: NodeOperation[][]; snapshot: Snapshot }[];
};

export const FIXTURES_DIR = join(__dirname, 'fixtures');

export async function toFixture(name: string, peers: TwinPeer[]): Promise<Fixture> {
  return {
    name,
    peers: await Promise.all(peers.map(async p => ({ peerId: p.peerId, inputs: p.inputs, snapshot: await p.jsSnapshot() }))),
  };
}

export function writeFixture(fixture: Fixture) {
  writeFileSync(join(FIXTURES_DIR, `${fixture.name}.json`), JSON.stringify(fixture) + '\n');
}

export function readFixtures(): Fixture[] {
  return readdirSync(FIXTURES_DIR)
    .filter(file => file.endsWith('.json'))
    .sort()
    .map(file => JSON.parse(readFileSync(join(FIXTURES_DIR, file), 'utf8')));
}
