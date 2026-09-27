import { describe, expect, test } from 'vitest';
import { RepTree } from '../dist/index.js';

const nextBatch = () => new Promise(resolve => setTimeout(resolve, 50));

describe('change events', () => {
  test('a children event lists the children the way node.children does, as of delivery', async () => {
    const tree = new RepTree('a');
    const root = tree.createRoot();
    const parent = tree.newNode(root.id);
    // Distinct creation times; nodes created in the same millisecond would tie.
    const first = tree.newNode(parent.id, { _c: '2020-01-01T00:00:00.000Z' });
    const second = tree.newNode(parent.id, { _c: '2020-01-02T00:00:00.000Z' });

    const payloads: string[][] = [];
    const unobserve = tree.observe(parent.id, events => {
      for (const event of events) if (event.type === 'children') payloads.push((event as any).children.map((c: any) => c.id));
    });

    // Out and back in: arrival order is now [second, first], creation order is [first, second].
    first.moveTo(root);
    first.moveTo(parent);
    await nextBatch();

    expect(payloads.at(-1)).toEqual(parent.children.map(c => c.id));
    expect(payloads.at(-1)).toEqual([first.id, second.id]);
    unobserve();
  });

  test('a tree nobody observes queues no events', () => {
    const source = new RepTree('a');
    const root = source.createRoot();
    for (let i = 0; i < 20; i++) source.newNode(root.id, { i });

    const replica = new RepTree('b');
    replica.merge(source.getAllOps());

    expect((replica as any).state.batchedEvents.size).toBe(0);
    replica.dispose();
    source.dispose();
  });

  test('listeners still get events for their node', async () => {
    const tree = new RepTree('a');
    const root = tree.createRoot();
    const node = tree.newNode(root.id);
    const seen: string[] = [];
    const unobserve = tree.observe(node.id, events => seen.push(...events.map(e => e.type)));

    node.setProperty('name', 'x');
    tree.newNode(node.id);
    await nextBatch();

    expect(seen).toContain('property');
    expect(seen).toContain('children');
    unobserve();
  });
});
