import { describe, expect, test } from 'vitest';
import { StateVector, newSetNodePropertyOp } from '../src';

describe('StateVector', () => {
  test('remove deletes a single-value range and removes the peer entry', () => {
    const vector = new StateVector({ peer1: [[3, 3]] });

    expect(vector.remove('peer1', 3)).toBe(true);

    expect(vector.getState()).toEqual({});
  });

  test('remove shrinks a range from the start or end', () => {
    const vector = new StateVector({ peer1: [[1, 5]] });

    expect(vector.remove('peer1', 1)).toBe(true);
    expect(vector.getState()).toEqual({ peer1: [[2, 5]] });

    expect(vector.remove('peer1', 5)).toBe(true);
    expect(vector.getState()).toEqual({ peer1: [[2, 4]] });
  });

  test('remove splits a range from the middle', () => {
    const vector = new StateVector({ peer1: [[1, 5]] });

    expect(vector.remove('peer1', 3)).toBe(true);

    expect(vector.getState()).toEqual({ peer1: [[1, 2], [4, 5]] });
  });

  test('remove for an absent counter is a no-op', () => {
    const vector = new StateVector({ peer1: [[1, 2], [4, 5]] });

    expect(vector.remove('peer1', 3)).toBe(false);
    expect(vector.remove('peer2', 1)).toBe(false);

    expect(vector.getState()).toEqual({ peer1: [[1, 2], [4, 5]] });
  });

  test('removeFromOp removes the operation id from the vector', () => {
    const op = newSetNodePropertyOp(2, 'peer1', 'node1', 'name', 'Desk');
    const vector = StateVector.fromOperations([
      newSetNodePropertyOp(1, 'peer1', 'node1', 'kind', 'object'),
      op,
      newSetNodePropertyOp(3, 'peer1', 'node1', 'color', 'red'),
    ]);

    expect(vector.removeFromOp(op)).toBe(true);

    expect(vector.getState()).toEqual({ peer1: [[1, 1], [3, 3]] });
  });

  test('getState returns a copy of internal ranges', () => {
    const vector = new StateVector({ peer1: [[1, 2]] });
    const state = vector.getState();

    state.peer1[0][0] = 99;
    state.peer1.push([100, 100]);

    expect(vector.getState()).toEqual({ peer1: [[1, 2]] });
  });

  test('matches a plain set under random adds and removes', () => {
    let seed = 7;
    const random = (n: number) => {
      seed = (seed * 1103515245 + 12345) & 0x7fffffff;
      return seed % n;
    };
    const toRanges = (counters: Set<number>) => {
      const sorted = [...counters].sort((a, b) => a - b);
      const ranges: number[][] = [];
      for (const c of sorted) {
        const last = ranges[ranges.length - 1];
        if (last && last[1] + 1 === c) last[1] = c;
        else ranges.push([c, c]);
      }
      return ranges;
    };

    const vector = new StateVector();
    const model = new Set<number>();
    for (let i = 0; i < 5000; i++) {
      const counter = 1 + random(400);
      if (random(3) === 0) {
        expect(vector.remove('p', counter)).toBe(model.delete(counter));
      } else {
        vector.update('p', counter);
        model.add(counter);
      }
      if (i % 50 === 0) {
        expect(vector.getState().p ?? []).toEqual(toRanges(model));
        const probe = 1 + random(400);
        expect(vector.contains({ counter: probe, peerId: 'p' })).toBe(model.has(probe));
      }
    }
  });
});

test('peer IDs can match object property names across sync and JSON roundtrips', () => {
  const vector = new StateVector();
  for (const peerId of ['__proto__', 'constructor', 'toString']) {
    vector.update(peerId, 7);
    const copy = new StateVector(JSON.parse(JSON.stringify(vector.getState())));
    expect(copy.contains({ peerId, counter: 7 })).toBe(true);
    expect(copy.diff(new StateVector())).toContainEqual({ peerId, start: 7, end: 7 });
  }
});
