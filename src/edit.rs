//! Semantic operations over schema fields. All changes to one object commit together.
mod decision;
use crate::{
    props::{self, ValueType},
    schema::Object,
    tree::{Body, Ctx, Node, Ty, Value},
};
pub use decision::*;
use std::io::{self, Result};
pub(crate) fn invalid(msg: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.into())
}
#[derive(Debug, Clone, Copy)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Deserialize, serde::Serialize),
    serde(untagged)
)]
pub enum Number {
    Integer(i64),
    Float(f64),
}
impl Number {
    fn float(self) -> Result<f64> {
        let n = match self {
            Self::Integer(n) => n as f64,
            Self::Float(n) => n,
        };
        if n.is_finite() {
            Ok(n)
        } else {
            Err(invalid("non-finite value"))
        }
    }
    fn bits(self, ty: Ty) -> Result<u64> {
        if ty == Ty::F64 {
            return Ok(self.float()?.to_bits());
        }
        if ty == Ty::F32 {
            let v = self.float()? as f32;
            if !v.is_finite() {
                return Err(invalid("f32 overflow"));
            }
            return Ok(v.to_bits().into());
        }
        let Self::Integer(n) = self else {
            return Err(invalid("expected integer"));
        };
        let err = || invalid("integer out of range");
        Ok(match ty {
            Ty::S8 => i8::try_from(n).map_err(|_| err())? as u8 as u64,
            Ty::S16 => i16::try_from(n).map_err(|_| err())? as u16 as u64,
            Ty::S32 => i32::try_from(n).map_err(|_| err())? as u32 as u64,
            Ty::Bytes => return Err(invalid("not numeric")),
            _ => u64::try_from(n).map_err(|_| err())?,
        })
    }
}
#[derive(Debug, Clone)]
#[cfg_attr(
    feature = "serde",
    derive(serde::Deserialize, serde::Serialize),
    serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)
)]
pub enum Edit {
    SetProp {
        prop: String,
        value: Number,
    },
    RemoveProp {
        prop: String,
    },
    SetLoop {
        count: u32,
    },
    SetSource {
        from: u32,
        to: u32,
        memory_size: Option<u32>,
    },
    SetDuration {
        ms: f64,
    },
    SetCues {
        entry: f64,
        exit: f64,
    },
    SetField {
        path: String,
        value: Number,
    },
    SetDecision {
        paths: Vec<DecisionPath>,
    },
}
#[derive(Debug, Clone, Copy)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct Source {
    pub id: u32,
    pub stream: u8,
    pub memory_size: u32,
}

fn source_nodes(n: &Node) -> &[Node] {
    if let Some(s) = n.find("AkBankSourceData") {
        std::slice::from_ref(s)
    } else {
        n.find("pSource").map_or(&[], Node::children)
    }
}
fn source_data(n: &Node) -> Option<Source> {
    let m = n.find("AkMediaInformation")?;
    Some(Source {
        id: m.get("uFileID").or_else(|| m.get("sourceID"))? as u32,
        stream: n.get("StreamType")? as u8,
        memory_size: m.get("uInMemoryMediaSize")? as u32,
    })
}
impl Object {
    pub fn sources(&self) -> Vec<Source> {
        source_nodes(&self.root)
            .iter()
            .filter_map(source_data)
            .collect()
    }
    pub fn child_ids(&self) -> Vec<u32> {
        self.root
            .find("mapChild")
            .into_iter()
            .flat_map(Node::children)
            .filter_map(|item| item.get("ulChildID").map(|x| x as u32))
            .collect()
    }
    pub fn property(&self, ctx: &Ctx, name: &str) -> Option<Number> {
        let id = props::id(ctx.version, name)?;
        let item = self
            .root
            .find("NodeInitialParams")?
            .find("pProps")?
            .children()
            .iter()
            .find(|i| i.get("pID") == Some(id.into()))?;
        let bits = item.get("pValue")? as u32;
        Some(match props::value_type(name) {
            ValueType::Float => Number::Float(f32::from_bits(bits) as f64),
            ValueType::Integer => Number::Integer(bits as i32 as i64),
            ValueType::Id => Number::Integer(bits as i64),
        })
    }
    fn prop(&mut self, ctx: &Ctx, name: &str, value: Option<Number>) -> Result<()> {
        let id = props::id(ctx.version, name)
            .ok_or_else(|| invalid(format!("unknown property {name}")))? as u64;
        let list = self
            .root
            .find_mut("NodeInitialParams")
            .and_then(|n| n.list_mut("pProps"))
            .ok_or_else(|| invalid("no property bundle"))?;
        let existing = list.items.iter().position(|i| i.get("pID") == Some(id));
        if let Some(v) = value {
            let ty = match props::value_type(name) {
                ValueType::Integer => Ty::S32,
                ValueType::Id => Ty::Id,
                ValueType::Float => Ty::F32,
            };
            let bits = v.bits(ty)?;
            if let Some(i) = existing {
                set(&mut list.items[i], "pValue", bits)?;
            } else {
                let i = list.items.partition_point(|n| n.get("pID") < Some(id));
                list.items.insert(
                    i,
                    Node {
                        name: "",
                        body: Body::Object(vec![
                            Node::field("pID", Ty::U8, id),
                            Node::field("pValue", Ty::Union, bits),
                        ]),
                    },
                );
            }
        } else {
            list.items
                .remove(existing.ok_or_else(|| invalid("missing property"))?);
        }
        Ok(())
    }
    pub fn apply(&mut self, ctx: &Ctx, original_len: usize, edits: &[Edit]) -> Result<Vec<u8>> {
        let mut next = self.clone();
        for edit in edits {
            next.change(ctx, edit)?;
        }
        // Encoding derives lengths and counts. Never silently discard an explicit field edit.
        let mut fields = vec![];
        for edit in edits {
            if let Edit::SetField { path, .. } = edit {
                fields.push((path, next.root.at_path_mut(path).and_then(|n| n.bits())));
            }
        }
        let data = next
            .encode(ctx, original_len)
            .map_err(|e| invalid(e.to_string()))?;
        for (path, requested) in fields {
            if requested.is_none()
                || next.root.at_path_mut(path).and_then(|n| n.bits()) != requested
            {
                return Err(invalid(format!("cannot override derived field {path}")));
            }
        }
        *self = next;
        Ok(data)
    }
    fn change(&mut self, ctx: &Ctx, edit: &Edit) -> Result<()> {
        match edit {
            Edit::SetProp { prop, value } => self.prop(ctx, prop, Some(*value)),
            Edit::RemoveProp { prop } => self.prop(ctx, prop, None),
            Edit::SetLoop { count } if self.kind == 2 => {
                self.prop(ctx, "Loop", Some(Number::Integer(*count as i64)))
            }
            Edit::SetLoop { count } if self.kind == 5 => {
                set(&mut self.root, "sLoopCount", *count as u64)
            }
            Edit::SetDuration { ms } if self.kind == 10 && ms.is_finite() && *ms >= 0. => {
                set(&mut self.root, "fDuration", ms.to_bits())
            }
            Edit::SetCues { entry, exit }
                if self.kind == 10
                    && entry.is_finite()
                    && exit.is_finite()
                    && *entry >= 0.
                    && entry <= exit =>
            {
                let markers = self
                    .root
                    .list_mut("pArrayMarkers")
                    .ok_or_else(|| invalid("missing markers"))?;
                for (id, ms) in [(43573010, entry), (1539036744, exit)] {
                    let marker = markers
                        .items
                        .iter_mut()
                        .find(|m| m.get("id") == Some(id))
                        .ok_or_else(|| invalid("missing entry/exit cue"))?;
                    set(marker, "fPosition", ms.to_bits())?
                }
                Ok(())
            }
            Edit::SetSource {
                from,
                to,
                memory_size,
            } if matches!(self.kind, 2 | 11) => {
                self.source(*from, *to, *memory_size, None).map(drop)
            }
            Edit::SetField { path, value } => {
                let n = self
                    .root
                    .at_path_mut(path)
                    .ok_or_else(|| invalid(format!("unknown or ambiguous field {path}")))?;
                if let Body::Field {
                    ty,
                    value: Value::Bits(v),
                } = &mut n.body
                {
                    *v = value.bits(*ty)?;
                    Ok(())
                } else {
                    Err(invalid("expected a numeric field"))
                }
            }
            Edit::SetDecision { paths } if matches!(self.kind, 12 | 15) => {
                decision::replace(self, paths)
            }
            _ => Err(invalid("invalid edit for object or value")),
        }
    }
    fn source(
        &mut self,
        from: u32,
        to: u32,
        size: Option<u32>,
        stream: Option<u8>,
    ) -> Result<usize> {
        let sources = match self.kind {
            2 => self
                .root
                .find_mut("AkBankSourceData")
                .map(std::slice::from_mut),
            11 => self.root.find_mut("pSource").map(Node::children_mut),
            _ => None,
        }
        .ok_or_else(|| invalid("missing sources"))?;
        let mut changed = 0;
        for node in sources {
            let Some(s) = source_data(node) else { continue };
            if s.id != from || stream.is_some_and(|kind| s.stream != kind) {
                continue;
            }
            if from != to && s.stream != 2 && size.is_none() {
                return Err(invalid("embedded and prefetch sources require memory_size"));
            }
            if s.stream == 2 && size.is_some() {
                return Err(invalid("cannot assign memory size to a streamed source"));
            }
            if let Some(n) = size {
                set(node, "uInMemoryMediaSize", n.into())?;
            }
            if from != to {
                if node.get("sourceID") == Some(from.into()) {
                    set(node, "sourceID", to.into())?;
                }
                if node.get("uFileID").is_some() {
                    set(node, "uFileID", to.into())?;
                }
            }
            changed += 1;
        }
        if changed == 0 {
            return Err(invalid("no matching media source"));
        }
        if from != to
            && let Some(l) = self.root.list_mut("pPlaylist")
        {
            for clip in &mut l.items {
                if clip.get("sourceID") == Some(from.into()) {
                    set(clip, "sourceID", to.into())?;
                }
            }
        }
        Ok(changed)
    }
    /// Update only embedded/prefetch references, including complete sources before a decode gap.
    pub(crate) fn sync_sizes(
        &mut self,
        ctx: &Ctx,
        len: usize,
        id: u32,
        sizes: [Option<u32>; 2],
    ) -> Result<Vec<u8>> {
        let mut next = self.clone();
        for (stream, size) in sizes.into_iter().enumerate() {
            if let Some(n) = size {
                next.source(id, id, Some(n), Some(stream as u8))?;
            }
        }
        let data = next.encode(ctx, len).map_err(|e| invalid(e.to_string()))?;
        *self = next;
        Ok(data)
    }
}
fn set(n: &mut Node, name: &str, bits: u64) -> Result<()> {
    if !n.set(name, bits) {
        return Err(invalid(format!("missing {name}")));
    }
    Ok(())
}
