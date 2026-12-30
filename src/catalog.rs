//! Candidate media for Play events. No runtime decisions (switches, states, probabilities).
use crate::{
    bnk::{BnkError, BnkRaw, Object, Source, Stream},
    pck::{PackageState, Pck, PckError},
};
use std::{
    collections::{HashMap, HashSet},
    io::{Read, Seek},
    path::{Path, PathBuf},
};

#[derive(Debug, Clone)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct Location {
    pub file: PathBuf,
    /// None for embedded or prefetched media.
    pub language: Option<u32>,
}
#[derive(Debug)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct EventMedia<'a> {
    pub event_id: u32,
    pub event_bank: &'a Path,
    pub sound_id: u32,
    pub sound_bank: &'a Path,
    pub source: Source,
    pub locations: Vec<&'a Location>,
}

#[derive(Default)]
pub struct Catalog {
    objects: Vec<(PathBuf, Object)>,
    media: HashMap<u32, Vec<Location>>,
}
impl Catalog {
    pub fn add_bank(&mut self, path: &Path, b: &BnkRaw) -> Result<(), BnkError> {
        let objects = if b.sections.iter().any(|s| s.magic == *b"HIRC") {
            b.objects()?
        } else {
            vec![]
        };
        if b.sections.iter().any(|s| s.magic == *b"DIDX") {
            for e in b.parse_didx()? {
                self.media.entry(e.id).or_default().push(Location {
                    file: path.into(),
                    language: None,
                })
            }
        }
        self.objects
            .extend(objects.into_iter().map(|o| (path.into(), o)));
        Ok(())
    }
    pub fn add_package<R: Read + Seek>(
        &mut self,
        path: &Path,
        p: &mut Pck<R>,
    ) -> Result<(), PckError> {
        if p.validate()? == PackageState::Complete {
            for e in &p.header().wem_entries {
                self.media.entry(e.id).or_default().push(Location {
                    file: path.into(),
                    language: Some(e.language_id),
                });
            }
        }
        Ok(())
    }
    /// Follow child relationships and Play actions, retaining all candidate files for ambiguous IDs.
    pub fn event_media(&self) -> Vec<EventMedia<'_>> {
        let mut nodes = HashMap::<u32, Vec<_>>::new();
        let mut children = HashMap::<u32, Vec<_>>::new();
        for (file, o) in &self.objects {
            nodes.entry(o.id).or_default().push((file, o));
            if let Some(parent) = o.parent_id {
                children.entry(parent).or_default().push(o.id)
            }
        }
        let mut result = vec![];
        for (file, event) in self.objects.iter().filter(|(_, o)| o.kind == 4) {
            let mut seen = HashSet::new();
            let mut pending = event.targets.clone();
            while let Some(id) = pending.pop() {
                if !seen.insert(id) {
                    continue;
                }
                if let Some(ids) = children.get(&id) {
                    pending.extend(ids)
                }
                for &(sound_bank, obj) in nodes.get(&id).into_iter().flatten() {
                    pending.extend(&obj.targets);
                    for &source in &obj.sources {
                        let locations = self
                            .media
                            .get(&source.id)
                            .into_iter()
                            .flatten()
                            .filter(|loc| match source.stream {
                                Stream::Prefetch => true,
                                Stream::Embedded => loc.language.is_none(),
                                Stream::Streamed => loc.language.is_some(),
                            })
                            .collect();
                        result.push(EventMedia {
                            event_id: event.id,
                            event_bank: file,
                            sound_id: id,
                            sound_bank,
                            source,
                            locations,
                        });
                    }
                }
            }
        }
        result
    }
}
