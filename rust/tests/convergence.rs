mod common;

use common::{shared_state, Rng};
use reptree::{Op, RepTree};
use serde_json::json;

// Peer ids that order differently under localeCompare and ordinal comparison.
const PEER_IDS: [&str; 4] = ["peer-x", "peer_y", "Alice", "alice"];

/// Random edits on several peers, delivered out of order and duplicated, then fully synced.
fn run(seed: u64, steps: usize) {
    let mut rng = Rng::new(seed);
    let mut peers: Vec<RepTree> = PEER_IDS.iter().map(|id| RepTree::new(id)).collect();
    let root = peers[0].create_root().unwrap();
    let mut inboxes: Vec<Vec<Op>> = vec![Vec::new(); peers.len()];
    let first = peers[0].pop_local_ops();
    for inbox in inboxes.iter_mut().skip(1) {
        inbox.extend(first.iter().cloned());
    }

    for _ in 0..steps {
        let p = rng.below(peers.len());
        let nodes: Vec<String> = peers[p]
            .node_ids()
            .filter(|id| *id != "0")
            .map(str::to_string)
            .collect();
        match rng.below(10) {
            0..=2 if !nodes.is_empty() => {
                let parent = rng.pick(&nodes).clone();
                peers[p].new_node(&parent).unwrap();
            }
            3..=4 if nodes.len() > 1 => {
                let node = rng.pick(&nodes).clone();
                let parent = rng.pick(&nodes).clone();
                if node != root {
                    peers[p].move_node(&node, &parent);
                }
            }
            5 if nodes.len() > 1 => {
                let node = rng.pick(&nodes).clone();
                if node != root {
                    peers[p].delete_node(&node);
                }
            }
            6..=7 if !nodes.is_empty() => {
                let node = rng.pick(&nodes).clone();
                let key = format!("k{}", rng.below(4));
                if rng.below(5) == 0 {
                    peers[p].remove_node_property(&node, &key);
                } else {
                    peers[p].set_node_property(
                        &node,
                        &key,
                        json!({ "v": rng.below(100), "f": 0.5 }),
                    );
                }
            }
            _ => {
                // Deliver a random subset of the inbox (the rest is delayed), shuffled and partly duplicated.
                let delay_every = if rng.below(2) == 0 { 2 } else { usize::MAX };
                let (mut batch, delayed): (Vec<Op>, Vec<Op>) = std::mem::take(&mut inboxes[p])
                    .into_iter()
                    .partition(|_| delay_every == usize::MAX || rng.below(delay_every) != 0);
                inboxes[p] = delayed;
                if !batch.is_empty() && rng.below(3) == 0 {
                    let dup = batch[rng.below(batch.len())].clone();
                    batch.push(dup);
                }
                rng.shuffle(&mut batch);
                peers[p].merge(batch);
            }
        }
        let ops = peers[p].pop_local_ops();
        for (i, inbox) in inboxes.iter_mut().enumerate() {
            if i != p {
                inbox.extend(ops.iter().cloned());
            }
        }
    }

    // Full sync with state vectors.
    for _ in 0..2 {
        for a in 0..peers.len() {
            for b in 0..peers.len() {
                if a != b {
                    let missing = peers[a].missing_ops(peers[b].state_vectors());
                    peers[b].merge(missing);
                }
            }
        }
    }

    let expected = shared_state(&peers[0]);
    for peer in &peers[1..] {
        assert_eq!(
            shared_state(peer),
            expected,
            "seed {seed}: {} diverged",
            peer.peer_id()
        );
    }
}

#[test]
fn replicas_converge() {
    for seed in 1..=40 {
        run(seed, 300);
    }
}
