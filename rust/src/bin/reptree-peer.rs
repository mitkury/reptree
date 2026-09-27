//! Drives Rust trees over stdin/stdout for the JS conformance harness (`conformance/`).
//!
//! One JSON request per line: `{ "cmd": "...", "tree": "<handle>", ... }`.
//! One JSON response per line: `{ "ok": true, "result": ... }` or `{ "ok": false, "error": "..." }`.
//! Handles are chosen by the caller, so two trees can share a peer id.

use std::collections::HashMap;
use std::io::{self, BufRead, Write};

use reptree::{snapshot, Op, RepTree, StateVectors};
use serde_json::{json, Map, Value};

fn main() {
    let mut trees: HashMap<String, RepTree> = HashMap::new();
    let stdin = io::stdin();
    let mut stdout = io::BufWriter::new(io::stdout().lock());

    for line in stdin.lock().lines() {
        let line = line.expect("stdin is readable");
        if line.trim().is_empty() {
            continue;
        }
        let response = match serde_json::from_str::<Value>(&line) {
            Ok(request) => match handle(&mut trees, &request) {
                Ok(result) => json!({ "ok": true, "result": result }),
                Err(error) => json!({ "ok": false, "error": error }),
            },
            Err(error) => json!({ "ok": false, "error": format!("bad request: {error}") }),
        };
        serde_json::to_writer(&mut stdout, &response).expect("stdout is writable");
        stdout.write_all(b"\n").expect("stdout is writable");
        stdout.flush().expect("stdout is writable");
    }
}

fn handle(trees: &mut HashMap<String, RepTree>, req: &Value) -> Result<Value, String> {
    let cmd = str_field(req, "cmd")?;
    let handle = str_field(req, "tree")?.to_string();

    match cmd {
        "new" => {
            trees.insert(handle, RepTree::new(str_field(req, "peerId")?));
            return Ok(Value::Null);
        }
        "fromOps" => {
            let tree = RepTree::from_ops(str_field(req, "peerId")?, ops_field(req)?)
                .map_err(|e| e.to_string())?;
            trees.insert(handle, tree);
            return Ok(Value::Null);
        }
        "drop" => {
            trees.remove(&handle);
            return Ok(Value::Null);
        }
        _ => {}
    }

    let tree = trees
        .get_mut(&handle)
        .ok_or_else(|| format!("unknown tree {handle}"))?;
    let result = match cmd {
        "createRoot" => json!(tree.create_root().map_err(|e| e.to_string())?),
        "newNode" => {
            let parent_id = str_field(req, "parentId")?;
            let props: Map<String, Value> = match req.get("props") {
                Some(Value::Object(props)) => props.clone(),
                _ => Map::new(),
            };
            json!(tree
                .new_node_with_props(parent_id, props)
                .map_err(|e| e.to_string())?)
        }
        "moveNode" => {
            tree.move_node(str_field(req, "nodeId")?, str_field(req, "parentId")?);
            Value::Null
        }
        "deleteNode" => {
            tree.delete_node(str_field(req, "nodeId")?);
            Value::Null
        }
        "setProperty" => {
            let (node_id, key) = (str_field(req, "nodeId")?, str_field(req, "key")?);
            match req.get("value") {
                Some(value) => tree.set_node_property(node_id, key, value.clone()),
                None => tree.remove_node_property(node_id, key),
            }
            Value::Null
        }
        "setTransientProperty" => {
            let value = req
                .get("value")
                .ok_or("setTransientProperty needs a value")?
                .clone();
            tree.set_transient_node_property(
                str_field(req, "nodeId")?,
                str_field(req, "key")?,
                value,
            );
            Value::Null
        }
        "commitTransients" => {
            tree.commit_transients(str_field(req, "nodeId")?);
            Value::Null
        }
        "popLocalOps" => json!(tree.pop_local_ops()),
        "merge" => {
            tree.merge(ops_field(req)?);
            Value::Null
        }
        "allOps" => json!(tree.all_ops()),
        "stateVectors" => json!(tree.state_vectors()),
        "missingOps" => {
            let theirs: StateVectors =
                serde_json::from_value(req.get("stateVectors").cloned().unwrap_or(Value::Null))
                    .map_err(|e| format!("bad stateVectors: {e}"))?;
            json!(tree.missing_ops(&theirs))
        }
        "snapshot" => snapshot(tree),
        other => return Err(format!("unknown cmd {other}")),
    };
    Ok(result)
}

fn str_field<'a>(req: &'a Value, name: &str) -> Result<&'a str, String> {
    req.get(name)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("missing string field {name}"))
}

fn ops_field(req: &Value) -> Result<Vec<Op>, String> {
    serde_json::from_value(req.get("ops").cloned().unwrap_or(Value::Null))
        .map_err(|e| format!("bad ops: {e}"))
}
