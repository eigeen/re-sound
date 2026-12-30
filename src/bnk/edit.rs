//! Fixed-width edits on validated object slices. Unparsed tails are never regenerated.
use super::{
    BnkError, BnkRaw, Result,
    hirc::{MusicNodeParams, common::NodeBaseParams},
    layout::Layout,
};
use binrw::BinRead;
use std::{collections::HashMap, io::Cursor, ops::Range};

#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stream {
    Embedded,
    Prefetch,
    Streamed,
}

#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[derive(Debug, Clone, Copy)]
pub struct Source {
    pub id: u32,
    pub stream: Stream,
    pub memory_size: u32,
}

#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[derive(Debug)]
pub struct Object {
    pub parent_id: Option<u32>,
    pub targets: Vec<u32>,
    pub cues: Vec<Cue>,
    pub kind: u8,
    pub id: u32,
    pub sources: Vec<Source>,
    pub volume_db: Option<f32>,
    pub loops: Option<u32>,
    pub duration_ms: Option<f64>,
}

#[derive(Debug)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct Cue {
    pub id: u32,
    pub position_ms: f64,
}

pub enum Edit {
    /// Positions of the existing entry and exit cues in milliseconds.
    Cues {
        entry: f64,
        exit: f64,
    },
    VolumeDb(f32),
    Loops(u32),
    DurationMs(f64),
    /// Change matching sources and their music clips. Supply the new embedded or prefetch byte count.
    Source {
        from: u32,
        to: u32,
        memory_size: u32,
    },
}

struct Record {
    kind: u8,
    id: u32,
    body: Range<usize>,
}
fn word(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}
fn records(data: &[u8]) -> Result<Vec<Record>> {
    let invalid = BnkError::Invalid("invalid HIRC framing");
    let count = word(data, 0).ok_or(invalid)?;
    let mut pos = 4;
    let mut result = Vec::new();
    for _ in 0..count {
        let len = word(data, pos + 1).ok_or(BnkError::Invalid("short HIRC record"))? as usize;
        let end = pos + 5 + len;
        if len < 4 || end > data.len() {
            return Err(BnkError::Invalid("bad HIRC record length"));
        }
        result.push(Record {
            kind: data[pos],
            id: word(data, pos + 5).unwrap(),
            body: pos + 9..end,
        });
        pos = end;
    }
    if pos != data.len() {
        return Err(BnkError::Invalid("trailing HIRC bytes"));
    }
    Ok(result)
}

// Offsets within one object, excluding its ID.
#[derive(Default)]
struct Fields {
    parent_id: Option<u32>,
    targets: Vec<u32>,
    markers: Vec<(u32, usize)>,
    sources: Vec<(usize, Source)>,
    clips: Vec<usize>,
    volume: Option<usize>,
    loops: Option<usize>,
    duration: Option<usize>,
}
fn sources(kind: u8, b: &[u8]) -> Option<Fields> {
    let (mut offset, n) = match kind {
        2 => (0, 1),
        11 => (5, word(b, 1)?),
        _ => return None,
    };
    let mut fields = Fields::default();
    for _ in 0..n {
        // Only codec sources. Plug-in parameter blocks have variable size.
        if word(b, offset)? & 15 != 1 {
            return None;
        }
        let stream = match b.get(offset + 4)? {
            0 => Stream::Embedded,
            1 => Stream::Prefetch,
            2 => Stream::Streamed,
            _ => return None,
        };
        let id = word(b, offset + 5)?;
        let memory_size = word(b, offset + 9)?;
        b.get(offset + 13)?;
        fields.sources.push((
            offset + 5,
            Source {
                id,
                stream,
                memory_size,
            },
        ));
        offset += 14;
    }
    if kind == 11 {
        let clips = word(b, offset)? as usize;
        offset += 4;
        if clips > (b.len() - offset) / 44 {
            return None;
        }
        fields.clips = (0..clips).map(|i| offset + i * 44 + 4).collect();
    }
    Some(fields)
}
fn fields(layout: &Layout, kind: u8, b: &[u8]) -> Fields {
    let mut f = sources(kind, b).unwrap_or_default();
    // Event action IDs, and Play / PlayAndContinue / PlayEvent targets.
    if kind == 4
        && let Some(&n) = b.first()
        && n < 128
        && b.len() == 1 + n as usize * 4
    {
        f.targets = (0..n as usize).filter_map(|i| word(b, 1 + i * 4)).collect();
    }
    if kind == 3
        && matches!(b.get(..2), Some([3, 4 | 5 | 0x21]))
        && let Some(id) = word(b, 2)
    {
        f.targets.push(id)
    }
    let start = match kind {
        2 if !f.sources.is_empty() => 14,
        5..=7 => 0,
        10 | 12 | 13 => 1,
        _ => return f,
    };
    let Some(node) = b.get(start..) else { return f };
    // FX and metadata arrays precede the property bundles. Only accept the empty layout.
    if node.get(1) != Some(&0) || node.get(3) != Some(&0) || node.len() < 15 {
        return f;
    }
    f.parent_id = word(node, 9).filter(|&v| v != 0);
    let count = node[14] as usize;
    let Some(bundle) = node.get(15..15 + 5 * count) else {
        return f;
    };
    let property = |id| {
        bundle[..count]
            .iter()
            .position(|&p| p == id)
            .map(|i| start + 15 + count + 4 * i)
    };
    f.volume = property(0);
    if kind == 2 {
        f.loops = property(layout.loop_property)
    }
    if kind == 5 && node.get(15 + 5 * count) == Some(&0) {
        let mut r = Cursor::new(node);
        if NodeBaseParams::read_le(&mut r).is_ok() && r.position() as usize + 22 <= b.len() {
            f.loops = Some(r.position() as usize);
        }
    }
    if matches!(kind, 10 | 12 | 13) && node.get(15 + 5 * count) == Some(&0) {
        let mut r = Cursor::new(b);
        if let Ok(music) = MusicNodeParams::read_le(&mut r) {
            f.targets.extend_from_slice(music.child_ids());
            let pos = r.position() as usize;
            if kind == 10
                && let Some(markers) = markers(b, pos)
            {
                f.duration = Some(pos);
                f.markers = markers;
            }
        }
    }
    f
}

fn markers(b: &[u8], duration: usize) -> Option<Vec<(u32, usize)>> {
    let n = word(b, duration + 8)?;
    let mut pos = duration + 12;
    let mut result = Vec::new();
    for _ in 0..n {
        result.push((word(b, pos)?, pos + 4));
        pos += 12;
        pos += b.get(pos..)?.iter().position(|&x| x == 0)? + 1;
    }
    (pos == b.len()).then_some(result)
}

impl BnkRaw {
    /// List object IDs even when a payload has no known layout.
    pub fn objects(&self) -> Result<Vec<Object>> {
        let layout = Layout::for_version(self.parse_bkhd()?.version);
        let data = &self.section(b"HIRC")?.data;
        Ok(records(data)?
            .into_iter()
            .map(|record| {
                let b = &data[record.body];
                let kind = record.kind;
                let f = layout
                    .as_ref()
                    .map(|l| fields(l, kind, b))
                    .unwrap_or_default();
                Object {
                    parent_id: f.parent_id,
                    targets: f.targets,
                    cues: f
                        .markers
                        .into_iter()
                        .map(|(id, i)| Cue {
                            id,
                            position_ms: f64::from_le_bytes(b[i..i + 8].try_into().unwrap()),
                        })
                        .collect(),
                    kind,
                    id: record.id,
                    sources: f.sources.into_iter().map(|(_, s)| s).collect(),
                    volume_db: f.volume.map(|i| f32::from_bits(word(b, i).unwrap())),
                    loops: f.loops.map(|i| {
                        if kind == 5 {
                            u16::from_le_bytes([b[i], b[i + 1]]) as u32
                        } else {
                            word(b, i).unwrap()
                        }
                    }),
                    duration_ms: f
                        .duration
                        .map(|i| f64::from_le_bytes(b[i..i + 8].try_into().unwrap())),
                }
            })
            .collect())
    }

    pub fn edit_object(&mut self, id: u32, edit: Edit) -> Result<()> {
        let layout = Layout::for_version(self.parse_bkhd()?.version)
            .ok_or(BnkError::Invalid("unsupported bank version"))?;
        let data = &mut self.section_mut(b"HIRC")?.data;
        let mut matches = records(data)?.into_iter().filter(|r| r.id == id);
        let r = matches
            .next()
            .ok_or(BnkError::Invalid("object not found"))?;
        if matches.next().is_some() {
            return Err(BnkError::Invalid("ambiguous object ID"));
        }
        let b = &mut data[r.body];
        let f = fields(&layout, r.kind, b);
        let unsupported = BnkError::Invalid("field absent, invalid value or unsupported layout");
        match edit {
            Edit::Cues { entry, exit }
                if entry.is_finite() && exit.is_finite() && entry >= 0.0 && entry <= exit =>
            {
                let pos = |id| {
                    f.markers
                        .iter()
                        .find(|(key, _)| *key == id)
                        .map(|(_, i)| *i)
                };
                let (Some(start), Some(end)) = (pos(43573010), pos(1539036744)) else {
                    return Err(unsupported);
                };
                b[start..start + 8].copy_from_slice(&entry.to_le_bytes());
                b[end..end + 8].copy_from_slice(&exit.to_le_bytes());
            }
            Edit::VolumeDb(v) if v.is_finite() => {
                let i = f.volume.ok_or(unsupported)?;
                b[i..i + 4].copy_from_slice(&v.to_le_bytes())
            }
            Edit::Loops(n) => {
                let i = f.loops.ok_or(unsupported)?;
                if r.kind == 5 {
                    b[i..i + 2].copy_from_slice(
                        &u16::try_from(n)
                            .map_err(|_| BnkError::Invalid("loop count overflow"))?
                            .to_le_bytes(),
                    )
                } else {
                    b[i..i + 4].copy_from_slice(&n.to_le_bytes())
                }
            }
            Edit::DurationMs(v) if v.is_finite() && v >= 0.0 => {
                let i = f.duration.ok_or(unsupported)?;
                b[i..i + 8].copy_from_slice(&v.to_le_bytes())
            }
            Edit::Source {
                from,
                to,
                memory_size,
            } => {
                if !f.sources.iter().any(|(_, s)| s.id == from) {
                    return Err(unsupported);
                }
                for (i, s) in f.sources {
                    if s.id == from {
                        b[i..i + 4].copy_from_slice(&to.to_le_bytes());
                        if s.stream != Stream::Streamed {
                            b[i + 4..i + 8].copy_from_slice(&memory_size.to_le_bytes())
                        }
                    }
                }
                for i in f.clips {
                    if word(b, i) == Some(from) {
                        b[i..i + 4].copy_from_slice(&to.to_le_bytes())
                    }
                }
            }
            _ => return Err(unsupported),
        }
        Ok(())
    }
}

/// Patch only references to media whose length actually changed.
pub(super) fn sync_media_sizes(data: &mut [u8], sizes: &HashMap<u32, u32>) -> Result<()> {
    if sizes.is_empty() {
        return Ok(());
    }
    for r in records(data)? {
        let b = &mut data[r.body];
        if let Some(f) = sources(r.kind, b) {
            for (i, s) in f.sources {
                if s.stream != Stream::Streamed
                    && let Some(len) = sizes.get(&s.id)
                {
                    b[i + 4..i + 8].copy_from_slice(&len.to_le_bytes());
                }
            }
        }
    }
    Ok(())
}
