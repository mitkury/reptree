use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::op_id::{OpId, MAX_COUNTER};

/// Moves `target_id` under `parent_id`. Creating a node is a move of a fresh id.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MoveOp {
    pub id: OpId,
    pub target_id: String,
    pub parent_id: Option<String>,
}

/// Sets a property. `value: None` deletes it and is omitted from JSON, like `undefined` in JS.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SetPropertyOp {
    pub id: OpId,
    pub target_id: String,
    pub key: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
    pub transient: bool,
}

/// An operation in the same JSON shape the JS package produces with `JSON.stringify`.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(untagged)]
pub enum Op {
    Move(MoveOp),
    SetProperty(SetPropertyOp),
}

impl Op {
    pub fn id(&self) -> &OpId {
        match self {
            Op::Move(op) => &op.id,
            Op::SetProperty(op) => &op.id,
        }
    }
}

// JS tells ops apart by which keys are present ('parentId' in op), so decoding has to
// distinguish a missing field from a null one.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireOp {
    id: OpId,
    target_id: String,
    #[serde(default, deserialize_with = "present")]
    parent_id: Option<Option<String>>,
    key: Option<String>,
    #[serde(default, deserialize_with = "present")]
    value: Option<Value>,
    #[serde(default)]
    transient: bool,
}

fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(d: D) -> Result<Option<T>, D::Error> {
    T::deserialize(d).map(Some)
}

impl<'de> Deserialize<'de> for Op {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let wire = WireOp::deserialize(d)?;
        if wire.id.counter > MAX_COUNTER {
            return Err(D::Error::custom(format!(
                "op counter {} exceeds Number.MAX_SAFE_INTEGER",
                wire.id.counter
            )));
        }
        if let Some(parent_id) = wire.parent_id {
            return Ok(Op::Move(MoveOp {
                id: wire.id,
                target_id: wire.target_id,
                parent_id,
            }));
        }
        match wire.key {
            Some(key) => Ok(Op::SetProperty(SetPropertyOp {
                id: wire.id,
                target_id: wire.target_id,
                key,
                value: wire.value,
                transient: wire.transient,
            })),
            None => Err(D::Error::custom("op has neither parentId nor key")),
        }
    }
}
