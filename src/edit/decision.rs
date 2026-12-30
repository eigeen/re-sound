use super::{Body, Node, Object, Result, Ty, invalid};
use crate::tree::Ctx;
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct DecisionPath {
    pub values: Vec<u32>,
    pub audio_node_id: u32,
    pub weight: u16,
    pub probability: u16,
}
#[derive(Debug, Clone)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct Argument {
    pub group_id: u32,
    pub group_type: u8,
}
#[derive(Debug)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct Analysis {
    pub bank_version: u32,
    pub child_ids: Vec<u32>,
    pub continue_playback: bool,
    pub tree_depth: u32,
    pub arguments: Vec<Argument>,
    pub tree_data_size: u32,
    pub mode: u8,
    pub paths: Vec<DecisionPath>,
}
fn field(n: &Node, name: &str) -> Result<u32> {
    n.get(name)
        .map(|v| v as u32)
        .ok_or_else(|| invalid(format!("missing {name}")))
}
impl Object {
    pub fn analysis(&self, ctx: &Ctx) -> Result<Analysis> {
        let root = &self.root;
        let nodes = root
            .find("pNodes")
            .ok_or_else(|| invalid("missing decision nodes"))?
            .children();
        let depth = field(root, "uTreeDepth")?;
        if depth > 64 {
            return Err(invalid("decision depth limit"));
        }
        let (paths, _) = walk(nodes, depth)?;
        let arguments = root
            .find("pArguments")
            .ok_or_else(|| invalid("missing arguments"))?
            .children()
            .iter()
            .map(|n| {
                Ok(Argument {
                    group_id: field(n, "ulGroup")?,
                    group_type: field(n, "eGroupType")? as u8,
                })
            })
            .collect::<Result<_>>()?;
        Ok(Analysis {
            bank_version: ctx.version,
            child_ids: self.child_ids(),
            continue_playback: root.get("bIsContinuePlayback") == Some(1),
            tree_depth: depth,
            arguments,
            tree_data_size: field(root, "uTreeDataSize")?,
            mode: field(root, "uMode")? as u8,
            paths,
        })
    }
}

type Branches = std::collections::BTreeMap<Vec<u32>, (u16, u16)>;

fn walk(nodes: &[Node], depth: u32) -> Result<(Vec<DecisionPath>, Branches)> {
    let mut paths = vec![];
    let mut branches = std::collections::BTreeMap::new();
    let mut seen = vec![false; nodes.len()];
    let mut pending = vec![(0, vec![])];
    while let Some((i, mut values)) = pending.pop() {
        let n = nodes
            .get(i)
            .ok_or_else(|| invalid("invalid decision index"))?;
        if seen[i] {
            return Err(invalid("decision cycle or shared node"));
        }
        seen[i] = true;
        if i != 0 {
            values.push(field(n, "key")?);
        }
        if let Some(id) = n.get("audioNodeId") {
            paths.push(DecisionPath {
                values,
                audio_node_id: id as u32,
                weight: field(n, "uWeight")? as u16,
                probability: field(n, "uProbability")? as u16,
            });
        } else {
            if branches
                .insert(
                    values.clone(),
                    (
                        field(n, "uWeight")? as u16,
                        field(n, "uProbability")? as u16,
                    ),
                )
                .is_some()
            {
                return Err(invalid("duplicate decision branch"));
            }
            let start = field(n, "children.uIdx")? as usize;
            let count = field(n, "children.uCount")? as usize;
            if start + count > nodes.len()
                || values.len() >= depth as usize
                || pending.len() + count > nodes.len()
            {
                return Err(invalid("decision children outside tree"));
            }
            for child in (start..start + count).rev() {
                pending.push((child, values.clone()));
            }
        }
    }
    Ok((paths, branches))
}

/// Rebuild sibling groups contiguously and assign all child indices afresh.
pub(super) fn replace(o: &mut Object, paths: &[DecisionPath]) -> Result<()> {
    let depth = field(&o.root, "uTreeDepth")? as usize;
    if depth > 64 || paths.is_empty() || paths.iter().any(|p| p.values.len() != depth) {
        return Err(invalid("decision paths must match argument depth"));
    }
    let list = o
        .root
        .list_mut("pNodes")
        .ok_or_else(|| invalid("missing decision nodes"))?;
    let (old, metadata) = walk(&list.items, depth as u32)?;
    if old == paths {
        return Ok(());
    }
    let root_key = field(&list.items[0], "key")?;
    let mut items = vec![Node {
        name: "",
        body: Body::Object(vec![]),
    }];
    let mut pending = vec![(0, root_key, 0, paths.iter().collect::<Vec<_>>())];
    while let Some((index, key, level, group)) = pending.pop() {
        let mut fields = vec![Node::field("key", Ty::Id, key as u64)];
        let (weight, probability) = if level == depth {
            if group.len() != 1 {
                return Err(invalid("duplicate decision path"));
            }
            let p = group[0];
            fields.push(Node::field("audioNodeId", Ty::Id, p.audio_node_id.into()));
            (p.weight, p.probability)
        } else {
            let preserved = metadata.get(&group[0].values[..level]).copied();
            let mut branches = std::collections::BTreeMap::<u32, Vec<_>>::new();
            for p in group {
                branches.entry(p.values[level]).or_default().push(p)
            }
            fields.push(Node::field("children.uIdx", Ty::U16, items.len() as u64));
            fields.push(Node::field(
                "children.uCount",
                Ty::U16,
                branches.len() as u64,
            ));
            let start = items.len();
            items.resize(
                start + branches.len(),
                Node {
                    name: "",
                    body: Body::Object(vec![]),
                },
            );
            for (i, (key, g)) in branches.into_iter().enumerate().rev() {
                pending.push((start + i, key, level + 1, g));
            }
            preserved.unwrap_or((50, 100))
        };
        fields.push(Node::field("uWeight", Ty::U16, weight.into()));
        fields.push(Node::field("uProbability", Ty::U16, probability.into()));
        items[index].body = Body::Object(fields)
    }
    list.items = items;
    Ok(())
}
