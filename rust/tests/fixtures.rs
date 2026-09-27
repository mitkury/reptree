//! Replays the sessions recorded by the JS implementation (conformance/fixtures, written by
//! `npm run conformance:record`) and checks Rust ends up in exactly the same state. No Node needed.

use std::fs;
use std::path::Path;

use reptree::{snapshot, Op, RepTree, Value};
use serde::Deserialize;

#[derive(Deserialize)]
struct Fixture {
    name: String,
    peers: Vec<FixturePeer>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FixturePeer {
    peer_id: String,
    inputs: Vec<Vec<Op>>,
    snapshot: Value,
}

/// Same as `normalize` in conformance/snapshot.ts.
fn normalize(mut snapshot: Value) -> Value {
    if let Some(created) = snapshot.pointer_mut("/nodes/0/props/_c") {
        *created = Value::String("<null node>".into());
    }
    snapshot
}

/// JSON equality with numbers compared as f64, like JS: 1 and 1.0 are the same value.
fn json_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(x, y)| json_eq(x, y))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, v)| y.get(k).is_some_and(|w| json_eq(v, w)))
        }
        _ => a == b,
    }
}

#[test]
fn rust_replays_every_js_fixture_identically() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../conformance/fixtures");
    let mut files: Vec<_> = fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .collect();
    files.sort();
    assert!(
        !files.is_empty(),
        "no fixtures in {}; run npm run conformance:record",
        dir.display()
    );

    for file in files {
        let fixture: Fixture = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
        for peer in fixture.peers {
            let mut tree = RepTree::new(&peer.peer_id);
            for batch in peer.inputs {
                tree.merge(batch);
            }
            let actual = normalize(snapshot(&tree));
            assert!(
                json_eq(&actual, &peer.snapshot),
                "{} / {}\nexpected: {}\nactual:   {}",
                fixture.name,
                peer.peer_id,
                peer.snapshot,
                actual
            );
        }
    }
}
