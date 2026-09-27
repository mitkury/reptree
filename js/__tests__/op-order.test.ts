import { describe, expect, test } from 'vitest';
import { RepTree, compareOpId, createOpId, opIdToString, type NodeOperation } from '../dist/index.js';

describe('op order', () => {
  test('peer ids tie-break by code unit, not by locale', () => {
    // localeCompare puts "_" before "-" and ignores case first; ordinal order does neither.
    expect(compareOpId(createOpId(1, 'peer-x'), createOpId(1, 'peer_y'))).toBe(-1);
    expect(compareOpId(createOpId(1, 'Zeta'), createOpId(1, 'alpha'))).toBe(-1);
    expect(compareOpId(createOpId(1, 'b'), createOpId(1, 'b'))).toBe(0);
  });
});
