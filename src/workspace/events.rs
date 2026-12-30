use super::*;
use crate::{edit::Number, tree::Node};
use std::collections::HashMap;

#[derive(Debug, Clone)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct Location {
    pub path: PathBuf,
    pub language: Option<u32>,
}
#[derive(Debug)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct EventMedia {
    pub event_id: u32,
    pub event_bank: PathBuf,
    pub sound_id: u32,
    pub sound_bank: PathBuf,
    pub source: Source,
    /// Sound loop count. Zero means infinite, None means absent or MusicTrack.
    pub loops: Option<i64>,
    pub locations: Vec<Location>,
}
struct Target {
    file: usize,
    edges: Vec<u32>,
    sources: Vec<Source>,
    loops: Option<i64>,
}
fn ids(n: &Node, list: &str, field: &str) -> Vec<u32> {
    n.find(list)
        .into_iter()
        .flat_map(Node::children)
        .filter_map(|i| i.get(field).map(|x| x as u32))
        .collect()
}
impl Workspace {
    /// Enumerate possible Play targets, including branches unreachable in a particular game state.
    pub fn events(&mut self) -> Result<Vec<EventMedia>> {
        let mut media = HashMap::<u32, Vec<Location>>::new();
        let mut graph = HashMap::<u32, Vec<Target>>::new();
        let mut parents = HashMap::<u32, Vec<u32>>::new();
        let mut events = vec![];
        for (file, input) in self.inputs.iter_mut().enumerate() {
            let path = &input.path;
            let b = match &mut input.asset {
                Asset::Package(p) => {
                    if !p.header_only() {
                        match p.media() {
                            Ok(rows) => {
                                for row in rows {
                                    media.entry(row.key.id as u32).or_default().push(Location {
                                        path: path.clone(),
                                        language: Some(row.key.language),
                                    })
                                }
                            }
                            Err(e) => self.problems.push(format!("{}: {e}", path.display())),
                        }
                    }
                    continue;
                }
                Asset::Bank(b) => b,
            };
            match b.media() {
                Ok(rows) => {
                    for row in rows {
                        media.entry(row.id).or_default().push(Location {
                            path: path.clone(),
                            language: None,
                        })
                    }
                }
                Err(e) => self.problems.push(format!("{}: {e}", path.display())),
            }
            self.problems.extend(
                b.media_problems()
                    .map(|e| format!("{}: {e}", path.display())),
            );
            let objects = match b.objects() {
                Ok(o) => o.to_vec(),
                Err(e) => {
                    self.problems.push(format!("{}: {e}", path.display()));
                    continue;
                }
            };
            for o in objects
                .into_iter()
                .filter(|o| matches!(o.kind,2..=7|9..=13|15))
            {
                let (ctx, obj, _) = match decode(b, o.index) {
                    Ok(v) => v,
                    Err(e) => {
                        self.problems
                            .push(format!("{} {}: {e}", path.display(), o.id));
                        continue;
                    }
                };
                if let Some(e) = &obj.gap {
                    self.problems.push(format!("{}: {e}", path.display()));
                }
                let root = &obj.root;
                let mut edges = obj.child_ids();
                if let Some(id) = root.get("DirectParentID")
                    && id != 0
                {
                    parents.entry(id as u32).or_default().push(o.id)
                }
                match o.kind {
                    4 => {
                        events.push((file, o.id));
                        edges.extend(ids(root, "actions", "ulActionID"))
                    }
                    3 if matches!(
                        root.get("ulActionType").map(|a| a >> 8),
                        Some(4 | 5 | 0x21 | 0x23)
                    ) =>
                    {
                        if let Some(id) = root.get("idExt") {
                            edges.push(id as u32)
                        }
                    }
                    12 | 15 => edges.extend(ids(root, "pNodes", "audioNodeId")),
                    _ => {}
                }
                graph.entry(o.id).or_default().push(Target {
                    file,
                    edges,
                    sources: obj.sources(),
                    loops: if o.kind == 2
                        && let Some(Number::Integer(count)) = obj.property(&ctx, "Loop")
                    {
                        Some(count)
                    } else {
                        None
                    },
                });
            }
        }
        let mut out = vec![];
        for (file, event_id) in events {
            let mut seen = HashSet::new();
            let mut pending = vec![event_id];
            while let Some(id) = pending.pop() {
                if !seen.insert(id) {
                    continue;
                }
                if let Some(children) = parents.get(&id) {
                    pending.extend(children)
                }
                for target in graph.get(&id).into_iter().flatten() {
                    pending.extend(&target.edges);
                    for &source in &target.sources {
                        let locations = media
                            .get(&source.id)
                            .into_iter()
                            .flatten()
                            .filter(|l| match source.stream {
                                0 => l.language.is_none(),
                                2 => l.language.is_some(),
                                _ => true,
                            })
                            .cloned()
                            .collect();
                        out.push(EventMedia {
                            event_id,
                            event_bank: self.inputs[file].path.clone(),
                            sound_id: id,
                            sound_bank: self.inputs[target.file].path.clone(),
                            source,
                            loops: target.loops,
                            locations,
                        })
                    }
                }
            }
        }
        Ok(out)
    }
}
