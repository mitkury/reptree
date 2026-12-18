mod common;

use common::shared_state;
use reptree::{Op, OpId, RepTree, StateVectors, NULL_NODE_ID};
use serde_json::json;

fn ids(tree: &RepTree) -> Vec<String> {
    tree.move_ops().map(|op| op.id.to_string()).collect()
}

#[test]
fn builds_moves_and_deletes_nodes() {
    let mut tree = RepTree::new("alice");
    let root = tree.create_root().unwrap();
    let docs = tree.new_named_node(&root, "Docs").unwrap();
    let readme = tree
        .new_node_with_props(&docs, [("size", json!(2048))])
        .unwrap();
    let assets = tree.new_named_node(&root, "Assets").unwrap();

    tree.move_node(&readme, &assets);
    assert_eq!(tree.parent_id(&readme), Some(Some(assets.as_str())));
    assert_eq!(tree.property(&readme, "size"), Some(&json!(2048)));
    assert!(tree.property(&readme, "_c").unwrap().is_string());
    assert_eq!(tree.children(&root), vec![docs.as_str(), assets.as_str()]);

    tree.delete_node(&docs);
    assert_eq!(tree.parent_id(&docs), Some(Some(NULL_NODE_ID)));
    assert_eq!(tree.root(), Some(root.as_str()));
    assert!(tree.create_root().is_err());
}

#[test]
fn ops_use_the_js_json_shape() {
    let json = r#"[
        {"id":{"counter":1,"peerId":"a"},"targetId":"0","parentId":null},
        {"id":{"counter":2,"peerId":"a"},"targetId":"r","parentId":null},
        {"id":{"counter":1,"peerId":"a"},"targetId":"r","key":"name","value":"Root","transient":false},
        {"id":{"counter":2,"peerId":"a"},"targetId":"r","key":"gone","transient":false},
        {"id":{"counter":3,"peerId":"a"},"targetId":"r","key":"empty","value":null,"transient":false}
    ]"#;
    let ops: Vec<Op> = serde_json::from_str(json).unwrap();
    assert!(matches!(&ops[0], Op::Move(m) if m.parent_id.is_none()));
    assert!(matches!(&ops[3], Op::SetProperty(p) if p.value.is_none()));
    assert!(matches!(&ops[4], Op::SetProperty(p) if p.value == Some(json!(null))));

    let back: serde_json::Value = serde_json::to_value(&ops).unwrap();
    let original: serde_json::Value = serde_json::from_str(json).unwrap();
    assert_eq!(back, original);

    let tree = RepTree::from_ops("b", ops).unwrap();
    assert_eq!(tree.root(), Some("r"));
    assert_eq!(tree.property("r", "empty"), Some(&json!(null)));
    assert_eq!(tree.property("r", "gone"), None);
}

#[test]
fn rejects_ops_js_could_not_have_written() {
    let neither = r#"{"id":{"counter":1,"peerId":"a"},"targetId":"x"}"#;
    assert!(serde_json::from_str::<Op>(neither).is_err());
    let too_big =
        r#"{"id":{"counter":9007199254740992,"peerId":"a"},"targetId":"x","parentId":null}"#;
    assert!(serde_json::from_str::<Op>(too_big).is_err());
}

#[test]
fn from_ops_needs_a_root() {
    let only_null_node = RepTree::new("a").all_ops();
    assert!(RepTree::from_ops("b", only_null_node).is_err());
}

#[test]
fn peer_ids_tie_break_by_code_unit() {
    assert!(OpId::new(1, "peer-x") < OpId::new(1, "peer_y"));
    assert!(OpId::new(1, "Zeta") < OpId::new(1, "alpha"));
    assert!(OpId::new(1, "zzz") < OpId::new(2, "aaa"));
    // U+FF5E sorts after U+1F600 as UTF-16 (0xFF5E > 0xD83D) but before it as UTF-8.
    assert!(OpId::new(1, "\u{1F600}") < OpId::new(1, "\u{FF5E}"));
}

#[test]
fn a_move_older_than_the_whole_log_goes_first() {
    let mut alice = RepTree::new("alice");
    alice.create_root().unwrap();
    let mut bob = RepTree::new("bob");
    bob.merge(alice.all_ops());
    assert!(bob.create_root().is_err()); // Even before the first root lookup.
    alice.merge(bob.all_ops());
    assert_eq!(ids(&bob), vec!["1@alice", "1@bob", "2@alice"]);
    assert_eq!(ids(&alice), ids(&bob));
}

#[test]
fn last_writer_wins_including_deletes() {
    let mut a = RepTree::new("a");
    let root = a.create_root().unwrap();
    let mut b = a.replicate("b").unwrap();

    a.set_node_property(&root, "title", "from a");
    b.set_node_property(&root, "title", "from b");
    b.set_node_property(&root, "title", "from b again");
    a.merge(b.pop_local_ops());
    b.merge(a.pop_local_ops());
    assert_eq!(a.property(&root, "title"), Some(&json!("from b again")));
    assert_eq!(shared_state(&a), shared_state(&b));

    a.set_node_property(&root, "title", "x");
    a.remove_node_property(&root, "title");
    b.merge(a.pop_local_ops());
    assert_eq!(b.property(&root, "title"), None);
    assert_eq!(shared_state(&a), shared_state(&b));
}

#[test]
fn concurrent_moves_cannot_make_a_cycle() {
    let mut a = RepTree::new("a");
    let root = a.create_root().unwrap();
    let x = a.new_node(&root).unwrap();
    let y = a.new_node(&root).unwrap();
    let mut b = a.replicate("b").unwrap();

    a.move_node(&x, &y);
    b.move_node(&y, &x);
    let (from_a, from_b) = (a.pop_local_ops(), b.pop_local_ops());
    a.merge(from_b);
    b.merge(from_a);

    assert_eq!(shared_state(&a), shared_state(&b));
    let x_under_y = a.parent_id(&x) == Some(Some(y.as_str()));
    let y_under_x = a.parent_id(&y) == Some(Some(x.as_str()));
    assert!(x_under_y ^ y_under_x);
    assert!(a.would_move_create_cycle(&root, Some(&x)));
}

#[test]
fn ops_for_missing_nodes_wait_until_the_node_arrives() {
    let mut a = RepTree::new("a");
    let root = a.create_root().unwrap();
    let parent = a.new_node(&root).unwrap();
    let child = a.new_node_with_props(&parent, [("k", json!("v"))]).unwrap();

    // Deliver everything backwards: children before parents, properties before nodes.
    let mut ops = a.all_ops();
    ops.reverse();
    let mut b = RepTree::new("b");
    for op in ops {
        b.merge([op]);
    }
    assert_eq!(b.property(&child, "k"), Some(&json!("v")));
    assert_eq!(b.pending_move_ops().count(), 0);
    assert_eq!(b.pending_property_ops().count(), 0);

    let mut expected = RepTree::new("b");
    expected.merge(a.all_ops());
    assert_eq!(shared_state(&b), shared_state(&expected));
}

#[test]
fn reload_preserves_edits_waiting_for_a_parent() {
    let mut a = RepTree::new("a");
    let root = a.create_root().unwrap();
    let mut b = a.replicate("b").unwrap();
    a.pop_local_ops();
    let parent = a.new_node(&root).unwrap();
    let parent_ops = a.pop_local_ops();
    let child = a.new_node_with_props(&parent, [("k", json!("v"))]).unwrap();
    b.merge(a.pop_local_ops());
    let mut restored = b.replicate("reader").unwrap();
    restored.merge(parent_ops);
    assert_eq!(restored.property(&child, "k"), Some(&json!("v")));
}

#[test]
fn missing_ops_sends_only_what_the_other_side_lacks() {
    let mut a = RepTree::new("a");
    let root = a.create_root().unwrap();
    let mut b = a.replicate("b").unwrap();
    a.set_node_property(&root, "name", "Project");
    let child = a.new_node(&root).unwrap();
    let grandchild = a.new_node(&child).unwrap();
    a.move_node(&grandchild, &root);

    let missing = a.missing_ops(b.state_vectors());
    let missing_targets: Vec<&str> = missing
        .iter()
        .map(|op| match op {
            Op::Move(m) => m.target_id.as_str(),
            Op::SetProperty(p) => p.target_id.as_str(),
        })
        .collect();
    assert!(missing_targets
        .iter()
        .all(|t| [&root, &child, &grandchild].contains(&&t.to_string())));
    assert_eq!(missing.len(), 6); // 3 moves, 2 _c, the root's name

    // Sorted by op id within each stream: moves first, then properties.
    let moves: Vec<&OpId> = missing
        .iter()
        .filter(|op| matches!(op, Op::Move(_)))
        .map(Op::id)
        .collect();
    let props: Vec<&OpId> = missing
        .iter()
        .filter(|op| matches!(op, Op::SetProperty(_)))
        .map(Op::id)
        .collect();
    assert!(moves.windows(2).all(|w| w[0] < w[1]) && props.windows(2).all(|w| w[0] < w[1]));
    assert!(matches!(missing[0], Op::Move(_)));

    b.merge(missing);
    assert!(a.missing_ops(b.state_vectors()).is_empty());
    assert_eq!(
        a.missing_ops(&StateVectors::default()).len(),
        a.all_ops().len()
    );
}

#[test]
fn transient_properties_overlay_until_committed() {
    let mut a = RepTree::new("a");
    let root = a.create_root().unwrap();
    a.set_node_property(&root, "name", "saved");
    a.set_transient_node_property(&root, "name", "draft");
    assert_eq!(a.property(&root, "name"), Some(&json!("draft")));
    assert_eq!(a.persistent_property(&root, "name"), Some(&json!("saved")));

    a.commit_transients(&root);
    assert_eq!(a.persistent_property(&root, "name"), Some(&json!("draft")));
    assert!(a.transient_properties(&root).is_empty());

    a.set_transient_node_property(&root, "name", "draft 2");
    a.set_node_property(&root, "name", "newer persistent");
    assert_eq!(a.property(&root, "name"), Some(&json!("newer persistent")));
}

#[test]
fn pending_ops_advance_the_clock_so_a_reloaded_peer_never_reuses_an_op_id() {
    let mut a = RepTree::new("a");
    let root = a.create_root().unwrap();
    a.move_node("ghost", "not-here-yet");
    a.set_node_property("also-not-here", "k", 1);
    a.set_transient_node_property("not-here-either", "k", 2);
    let ops = a.pop_local_ops();

    let mut reloaded = RepTree::new("a");
    reloaded.pop_local_ops();
    reloaded.merge(ops.clone());
    reloaded.new_node(&root).unwrap();

    // Moves and properties have separate clocks, so an op id is only unique within its stream.
    let key = |op: &Op| (matches!(op, Op::Move(_)), op.id().clone());
    let used: Vec<_> = ops.iter().map(key).collect();
    for op in reloaded.pop_local_ops() {
        assert!(!used.contains(&key(&op)), "{} reused", op.id());
    }
}

#[test]
fn creating_under_a_missing_parent_fails_without_leaving_ops_behind() {
    let mut tree = RepTree::new("a");
    tree.create_root().unwrap();
    tree.pop_local_ops();
    let nodes = tree.node_ids().count();

    assert_eq!(
        tree.new_node("not-here"),
        Err(reptree::Error::ParentNotFound("not-here".into()))
    );
    assert!(tree.new_named_node("not-here", "x").is_err());
    assert!(tree.pop_local_ops().is_empty());
    assert_eq!(tree.node_ids().count(), nodes);
}

#[test]
fn floats_survive_a_round_trip_exactly() {
    // These need all 17 significant digits. JS writes the shortest form that reads back exactly.
    for text in [
        "1.8448356950295242",
        "-11.530712999999999",
        "0.30000000000000004",
        "-3.5083546492674403e-15",
        "5e-324",
    ] {
        let json = format!(
            r#"{{"id":{{"counter":1,"peerId":"a"}},"targetId":"n","key":"k","value":{text},"transient":false}}"#
        );
        let op: Op = serde_json::from_str(&json).unwrap();
        let Op::SetProperty(set) = &op else {
            panic!("not a property op")
        };
        assert_eq!(
            set.value.as_ref().unwrap().as_f64().unwrap(),
            text.parse::<f64>().unwrap(),
            "{text} parsed inexactly"
        );
        assert_eq!(
            serde_json::to_string(&op).unwrap(),
            json,
            "{text} did not round-trip"
        );
    }
}
