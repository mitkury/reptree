import { describe, expect, test } from 'vitest';
import { RepTree, newMoveNodeOp, compareOpId, createOpId, opIdToString, type NodeOperation } from '../dist/index.js';

describe('op order', () => {
  test('an empty string node id participates in ancestor checks and child removal', () => {
    const tree = new RepTree('reader');
    const root = tree.createRoot().id;
    tree.moveNode('a', root);
    tree.moveNode('', 'a');
    tree.moveNode('b', '');
    tree.moveNode('a', 'b');
    expect(tree.getParent('a')?.id).toBe(root);
    tree.moveNode('b', root);
    expect(tree.getNode('')?.children).toEqual([]);
  });

  test('a deep chain can arrive child first', () => {
    const tree = new RepTree('reader');
    const chain = Array.from({ length: 6000 }, (_, i) =>
      newMoveNodeOp(i + 2, 'writer', 'n' + i, i === 0 ? null : 'n' + (i - 1)));
    tree.merge(chain.reverse());
    expect(tree.getParent('n5999')?.id).toBe('n5998');
    expect(tree.getMoveOps()).toHaveLength(6001);
  });

  test('saving before a missing parent arrives preserves the child and its properties', () => {
    const a = new RepTree('a');
    const root = a.createRoot();
    const b = a.replicate('b');
    a.popLocalOps();
    const parent = a.newNode(root.id);
    const parentOps = a.popLocalOps();
    const child = a.newNode(parent.id, { k: 'v' });
    b.merge(a.popLocalOps());
    const restored = b.replicate('reader');
    restored.merge(parentOps);
    expect(restored.getNode(child.id)?.getProperty('k')).toBe('v');
  });

  test('peer ids tie-break by code unit, not by locale', () => {
    // localeCompare puts "_" before "-" and ignores case first; ordinal order does neither.
    expect(compareOpId(createOpId(1, 'peer-x'), createOpId(1, 'peer_y'))).toBe(-1);
    expect(compareOpId(createOpId(1, 'Zeta'), createOpId(1, 'alpha'))).toBe(-1);
    expect(compareOpId(createOpId(1, 'b'), createOpId(1, 'b'))).toBe(0);
  });

  test('a move older than every logged move goes to the front of the log', () => {
    const alice = new RepTree('alice');
    alice.createRoot();
    const bob = new RepTree('bob');

    bob.merge(alice.getAllOps());
    expect(() => bob.createRoot()).toThrow('Root node already exists');
    alice.merge(bob.getAllOps());

    const ids = (tree: RepTree) => tree.getMoveOps().map(op => opIdToString(op.id));
    expect(ids(bob)).toEqual(['1@alice', '1@bob', '2@alice']);
    expect(ids(alice)).toEqual(ids(bob));
  });

  test('pending ops still advance the clock, so a reloaded peer never reuses an op id', () => {
    const a = new RepTree('a');
    const root = a.createRoot();
    a.moveNode('ghost', 'not-here-yet');
    a.setNodeProperty('also-not-here', 'k', 1);
    a.setTransientNodeProperty('not-here-either', 'k', 2);
    const ops = a.popLocalOps();

    const reloaded = new RepTree('a');
    reloaded.popLocalOps(); // its own null-node ops, same ids as the ones in `ops`
    reloaded.merge(ops);
    reloaded.newNode(root.id);
    const [move, prop] = reloaded.popLocalOps();

    // Moves and properties have separate clocks, so an op id is only unique within its stream.
    const key = (op: NodeOperation) => `${'parentId' in op ? 'move' : 'prop'}:${opIdToString(op.id)}`;
    const used = new Set(ops.map(key));
    expect(used.has(key(move))).toBe(false);
    expect(used.has(key(prop))).toBe(false);
  });

  test('creating a node under a missing parent throws without leaving ops behind', () => {
    const tree = new RepTree('a');
    tree.createRoot();
    tree.popLocalOps();
    const nodeCount = tree.getAllNodes().length;

    expect(() => tree.newNode('not-here')).toThrow(/parent node not-here not found/i);
    expect(() => tree.newNamedNode('not-here', 'x')).toThrow(/parent node not-here not found/i);
    expect(tree.popLocalOps()).toEqual([]);
    expect(tree.getAllNodes().length).toBe(nodeCount);
  });
});
