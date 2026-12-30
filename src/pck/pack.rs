use super::{Pck, PckError, PckHeader, PckWemEntry, Result};
use byteorder::{LE, ReadBytesExt, WriteBytesExt};
use std::{
    collections::HashSet,
    io::{self, Read, Seek, SeekFrom, Write},
    path::Path,
};

#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[derive(Debug, PartialEq, Eq)]
pub enum PackageState {
    HeaderOnly,
    Complete,
}

#[derive(Clone, Copy)]
pub enum Media<'a> {
    Bytes(&'a [u8]),
    File(&'a Path),
}
impl Media<'_> {
    fn len(self) -> Result<u32> {
        let size = match self {
            Self::Bytes(b) => b.len() as u64,
            Self::File(path) => path.metadata()?.len(),
        };
        checked(size)
    }
    fn write(self, w: &mut impl Write, size: u32) -> Result<()> {
        match self {
            Self::Bytes(b) => w.write_all(b)?,
            Self::File(p) => copy_exact(&mut std::fs::File::open(p)?, w, size.into())?,
        }
        Ok(())
    }
}

pub enum PckEdit<'a> {
    Replace {
        id: u32,
        language: u32,
        data: Media<'a>,
    },
    Add {
        id: u32,
        language: u32,
        data: Media<'a>,
    },
    Remove {
        id: u32,
        language: u32,
    },
}

fn invalid(reason: &str) -> PckError {
    PckError::Assertion(reason.into())
}
fn checked(n: u64) -> Result<u32> {
    n.try_into().map_err(|_| invalid("AKPK field overflow"))
}
fn copy_exact(r: &mut impl Read, w: &mut impl Write, size: u64) -> Result<()> {
    if io::copy(&mut r.take(size), w)? != size {
        return Err(io::Error::from(io::ErrorKind::UnexpectedEof).into());
    }
    Ok(())
}
impl PckWemEntry {
    pub fn byte_offset(&self) -> u64 {
        u64::from(self.offset) * u64::from(self.one)
    }
    pub(super) fn write_to(&self, w: &mut impl Write) -> io::Result<()> {
        for v in [
            self.id,
            self.one,
            self.length,
            self.offset,
            self.language_id,
        ] {
            w.write_u32::<LE>(v)?
        }
        Ok(())
    }
}

impl<R: Read + Seek> Pck<R> {
    /// Validate the WEM index. A separate header is a valid metadata file.
    pub fn validate(&mut self) -> Result<PackageState> {
        let size = self.reader.seek(SeekFrom::End(0))?;
        let start = 8 + u64::from(self.header.header_length);
        let mut keys = HashSet::new();
        let mut ranges = vec![];
        for e in &self.header.wem_entries {
            let offset = e.byte_offset();
            let end = offset + u64::from(e.length);
            if e.one == 0 || offset < start || (size != start && end > size) {
                return Err(invalid("WEM outside package"));
            }
            if !keys.insert((e.id, e.language_id)) {
                return Err(invalid("duplicate WEM and language"));
            }
            ranges.push((offset, end));
        }
        ranges.sort_unstable();
        if ranges.windows(2).any(|p| p[0].1 > p[1].0 && p[0] != p[1]) {
            return Err(invalid("overlapping WEM ranges"));
        }
        Ok(if size == start && ranges.iter().any(|r| r.1 > size) {
            PackageState::HeaderOnly
        } else {
            PackageState::Complete
        })
    }

    /// Copy a companion index with exactly the on-disk string table and offsets.
    pub fn write_index(&mut self, w: &mut impl Write) -> Result<()> {
        self.check_original()?;
        self.reader.rewind()?;
        copy_exact(
            &mut self.reader,
            w,
            8 + u64::from(self.header.header_length),
        )
    }

    /// Stream the original package verbatim, including padding and unknown tables.
    pub fn write_to(&mut self, w: &mut impl Write) -> Result<()> {
        self.check_original()?;
        self.reader.rewind()?;
        io::copy(&mut self.reader, w)?;
        Ok(())
    }

    fn check_original(&mut self) -> Result<()> {
        self.reader.rewind()?;
        if PckHeader::from_reader(&mut self.reader)? != self.header {
            return Err(invalid("header_mut changes require PckHeader::write_to"));
        }
        Ok(())
    }

    /// Stream a rebuilt WEM package. The original package and its header stay usable.
    /// The returned header can also be written as a companion index.
    pub fn repack(&mut self, w: &mut impl Write, edits: &[PckEdit<'_>]) -> Result<PckHeader> {
        if edits.is_empty() {
            self.write_to(w)?;
            return Ok(self.header.clone());
        }
        self.check_original()?;
        let state = self.validate()?;
        let mut header = self.header.clone();
        if !matches!(header.bnk_table_data.as_slice(), [] | [0])
            || !matches!(header.unk_struct_data.as_slice(), [] | [0])
        {
            return Err(invalid("cannot relocate unparsed bank or external tables"));
        }
        let mut rows: Vec<_> = header
            .wem_entries
            .drain(..)
            .map(|e| {
                let start = e.byte_offset();
                (e, Some(start), None)
            })
            .collect();
        let mut seen = HashSet::new();
        for edit in edits {
            let (id, language) = match *edit {
                PckEdit::Replace { id, language, .. }
                | PckEdit::Add { id, language, .. }
                | PckEdit::Remove { id, language } => (id, language),
            };
            if !seen.insert((id, language)) {
                return Err(invalid("multiple edits for one WEM"));
            }
            let index = rows
                .iter()
                .position(|(e, _, _)| e.id == id && e.language_id == language);
            match (edit, index) {
                (PckEdit::Remove { .. }, Some(i)) => {
                    rows.remove(i);
                }
                (PckEdit::Replace { data, .. }, Some(i)) => {
                    rows[i].2 = Some(*data);
                }
                (PckEdit::Add { data, .. }, None) => {
                    if !header.string_table.iter().any(|s| s.index == language) {
                        return Err(invalid("unknown language"));
                    }
                    let one = self.header.wem_entries.first().map_or(1, |e| e.one);
                    rows.push((
                        PckWemEntry {
                            id,
                            one,
                            length: 0,
                            offset: 0,
                            language_id: language,
                        },
                        None,
                        Some(*data),
                    ));
                }
                _ => return Err(invalid("missing or duplicate WEM key")),
            }
        }
        rows.sort_by_key(|(e, _, _)| (e.id, e.language_id));
        let table_size = checked(4 + 20 * rows.len() as u64)?;
        let original_size = 4 + 20 * self.header.wem_entries.len() as u64;
        header.header_length =
            checked(u64::from(header.header_length) - original_size + u64::from(table_size))?;
        let mut pos = 8 + u64::from(header.header_length);
        for (entry, _, media) in &mut rows {
            if let Some(data) = media {
                entry.length = data.len()?
            } else if state == PackageState::HeaderOnly {
                return Err(invalid("missing WEM payload in header-only package"));
            }
            entry.offset = checked(pos.div_ceil(entry.one as u64))?;
            pos = entry.byte_offset() + entry.length as u64;
            header.wem_entries.push(entry.clone());
        }
        // Splice just the WEM table so language strings and any padding survive.
        self.reader.seek(SeekFrom::Start(12))?;
        let lang = self.reader.read_u32::<LE>()?;
        w.write_all(b"AKPK")?;
        w.write_u32::<LE>(header.header_length)?;
        self.reader.seek(SeekFrom::Start(8))?;
        copy_exact(&mut self.reader, w, 12)?;
        w.write_u32::<LE>(table_size)?;
        self.reader.seek(SeekFrom::Start(24))?;
        copy_exact(
            &mut self.reader,
            w,
            4 + u64::from(lang) + header.bnk_table_size() as u64,
        )?;
        w.write_u32::<LE>(rows.len() as u32)?;
        for entry in &header.wem_entries {
            entry.write_to(w)?
        }
        self.reader.seek(SeekFrom::Current(original_size as i64))?;
        copy_exact(&mut self.reader, w, header.unk_struct_size() as u64)?;
        pos = 8 + u64::from(header.header_length);
        for (entry, old, media) in rows {
            copy_exact(&mut io::repeat(0), w, entry.byte_offset() - pos)?;
            if let Some(data) = media {
                data.write(w, entry.length)?
            } else {
                self.reader.seek(SeekFrom::Start(old.unwrap()))?;
                copy_exact(&mut self.reader, w, entry.length.into())?;
            }
            pos = entry.byte_offset() + u64::from(entry.length);
        }
        Ok(header)
    }
}
