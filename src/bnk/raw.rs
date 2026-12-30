use std::{
    collections::HashSet,
    io::{self, Cursor},
};

use byteorder::{LE, ReadBytesExt, WriteBytesExt};

use super::{
    BnkError, DidxEntry, Result,
    hirc::{HircEntry, HircEntryType, HircParseContext},
};
use crate::rwext::ReadVecExt;

#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

use super::layout::Layout;

#[derive(Debug, Clone)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct BnkRaw {
    pub sections: Vec<RawSection>,
}

impl BnkRaw {
    pub fn read_from<R>(reader: &mut R) -> Result<Self>
    where
        R: io::Read + io::Seek,
    {
        let mut sections = Vec::new();
        while let Some(section) = RawSection::read_from(reader)? {
            sections.push(section);
        }
        Ok(BnkRaw { sections })
    }

    pub fn write_to<W>(&self, writer: &mut W) -> Result<()>
    where
        W: io::Write + io::Seek,
    {
        for section in &self.sections {
            section.write_to(writer)?;
        }
        Ok(())
    }

    pub fn parse_bkhd(&self) -> Result<Bkhd> {
        Bkhd::from_payload(&self.section(b"BKHD")?.data)
    }

    pub fn parse_didx(&self) -> Result<Vec<DidxEntry>> {
        parse_didx_payload(&self.section(b"DIDX")?.data)
    }

    /// Validate section framing, HIRC boundaries and the embedded index, without decoding WEMs.
    pub fn validate(&self) -> Result<()> {
        let header = self.parse_bkhd()?;
        for magic in [b"BKHD", b"DIDX", b"DATA", b"HIRC"] {
            if self.sections.iter().filter(|s| s.magic == *magic).count() > 1 {
                return Err(BnkError::Invalid("duplicate section"));
            }
        }
        if self.sections.iter().any(|s| s.magic == *b"HIRC")
            && Layout::for_version(header.version).is_some()
        {
            self.objects()?;
        }
        if !self
            .sections
            .iter()
            .any(|s| matches!(&s.magic, b"DIDX" | b"DATA"))
        {
            return Ok(());
        }
        let alignment = Layout::for_version(header.version)
            .map(|_| Layout::alignment(&header))
            .transpose()?;
        let start = 8 + self
            .sections
            .iter()
            .take_while(|s| s.magic != *b"DATA")
            .map(|s| s.data.len() + 8)
            .sum::<usize>();
        if alignment.is_some_and(|a| !start.is_multiple_of(a)) {
            return Err(BnkError::Invalid("misaligned DATA"));
        }
        let size = self.section(b"DATA")?.data.len();
        let mut ranges = vec![];
        let mut ids = HashSet::new();
        for e in self.parse_didx()? {
            if !ids.insert(e.id) {
                return Err(BnkError::Invalid("duplicate WEM ID"));
            }
            if alignment.is_some_and(|a| !(e.offset as usize).is_multiple_of(a)) {
                return Err(BnkError::Invalid("misaligned WEM"));
            }
            let end = u64::from(e.offset) + u64::from(e.length);
            if end > size as u64 {
                return Err(BnkError::Invalid("WEM outside DATA"));
            }
            ranges.push((u64::from(e.offset), end));
        }
        ranges.sort_unstable();
        if ranges.windows(2).any(|p| p[0].1 > p[1].0 && p[0] != p[1]) {
            return Err(BnkError::Invalid("overlapping WEMs"));
        }
        Ok(())
    }

    pub fn extract_wem_data(&self) -> Result<Vec<WemData>> {
        extract_wem_data_from_payloads(&self.parse_didx()?, &self.section(b"DATA")?.data)
    }

    pub fn replace_wem_data(&mut self, replacements: &[WemData]) -> Result<()> {
        if replacements.is_empty() {
            return Ok(());
        }
        let mut current = self.extract_wem_data()?;
        check_ids(replacements)?;
        check_ids(&current)?;
        for replacement in replacements {
            let item = current
                .iter_mut()
                .find(|w| w.id == replacement.id)
                .ok_or(BnkError::MissingWem(replacement.id))?;
            item.clone_from(replacement);
        }
        self.set_wems(&current)
    }

    /// Refresh only the prefetch prefix. The full WEM belongs in the matching PCK.
    /// The caller chooses a valid prefix length for the encoded replacement.
    pub fn replace_prefetch(&mut self, id: u32, full_wem: &[u8], prefix_len: usize) -> Result<()> {
        let prefix = full_wem
            .get(..prefix_len)
            .filter(|p| !p.is_empty())
            .ok_or(BnkError::Invalid("invalid prefetch length"))?;
        if !self
            .objects()?
            .iter()
            .flat_map(|o| &o.sources)
            .any(|s| s.id == id && s.stream == super::Stream::Prefetch)
        {
            return Err(BnkError::Invalid("no matching prefetch source"));
        }
        self.replace_wem_data(&[WemData {
            id,
            data: prefix.to_vec(),
        }])
    }

    pub fn add_wem(&mut self, wem: WemData) -> Result<()> {
        let mut wems = if self.sections.iter().any(|s| s.magic == *b"DIDX") {
            self.extract_wem_data()?
        } else {
            Vec::new()
        };
        wems.push(wem);
        wems.sort_by_key(|w| w.id);
        self.set_wems(&wems)
    }

    /// Removes media only. Retarget any dependent objects separately.
    pub fn remove_wem(&mut self, id: u32) -> Result<()> {
        let mut wems = self.extract_wem_data()?;
        check_ids(&wems)?;
        let i = wems
            .iter()
            .position(|w| w.id == id)
            .ok_or(BnkError::MissingWem(id))?;
        wems.remove(i);
        self.set_wems(&wems)
    }

    /// Replace the complete media table. The caller supplies the desired index order.
    pub fn set_wems(&mut self, wems: &[WemData]) -> Result<()> {
        let header = self.parse_bkhd()?;
        let alignment = Layout::alignment(&header)?;
        self.set_wems_aligned(wems, alignment)
    }

    pub fn set_wems_aligned(&mut self, wems: &[WemData], alignment: usize) -> Result<()> {
        if !alignment.is_power_of_two() || alignment > 65536 {
            return Err(BnkError::Invalid("invalid media alignment"));
        }
        check_ids(wems)?;
        let rebuilt = rebuild_audio_sections(wems, alignment)?;
        let index = encode_didx_payload(&rebuilt.entries)?;
        usize_to_u32(index.len(), "DIDX")?;
        usize_to_u32(rebuilt.data.len(), "DATA")?;
        let header = self.parse_bkhd()?;
        let mut next = self.clone();
        let count = |magic| self.sections.iter().filter(|s| s.magic == magic).count();
        match (count(*b"DIDX"), count(*b"DATA")) {
            (0, 0) => {
                let pos = next
                    .sections
                    .iter()
                    .position(|s| s.magic == *b"BKHD")
                    .unwrap()
                    + 1;
                next.sections.splice(
                    pos..pos,
                    [*b"DIDX", *b"DATA"].map(|magic| RawSection {
                        magic,
                        section_length: 0,
                        data: vec![],
                    }),
                );
            }
            (1, 1) => {}
            _ => return Err(BnkError::Invalid("ambiguous media sections")),
        }
        next.section_mut(b"DIDX")?.set_data(index);
        next.section_mut(b"DATA")?.set_data(rebuilt.data);
        if let Some(layout) = Layout::for_version(header.version) {
            if alignment != Layout::alignment(&header)? {
                return Err(BnkError::Invalid("alignment differs from BKHD"));
            }
            let before = next.sections.iter().take_while(|s| s.magic != *b"DATA");
            let start = before.map(|s| 8 + s.data.len()).sum::<usize>() + 8;
            let bkhd = next.section_mut(b"BKHD")?;
            if start % alignment != 0 {
                let mut bytes = bkhd.data.clone();
                if bytes
                    .get(layout.header_size..)
                    .is_some_and(|pad| pad.iter().all(|&b| b == 0))
                {
                    bytes.truncate(layout.header_size);
                }
                let base = start - bkhd.data.len() + bytes.len();
                bytes.resize(bytes.len() + base.next_multiple_of(alignment) - base, 0);
                bkhd.set_data(bytes);
            }
            let mut changed: std::collections::HashMap<_, _> =
                rebuilt.entries.iter().map(|e| (e.id, e.length)).collect();
            if count(*b"DIDX") == 1 {
                for e in self.parse_didx()? {
                    if changed.get(&e.id) == Some(&e.length) {
                        changed.remove(&e.id);
                    }
                }
            }
            for section in next.sections.iter_mut().filter(|s| s.magic == *b"HIRC") {
                super::edit::sync_media_sizes(&mut section.data, &changed)?;
            }
        }
        *self = next;
        Ok(())
    }

    pub fn parse_hirc(&self) -> Result<Vec<HircEntry>> {
        let bank_version = self.parse_bkhd()?.version;
        parse_hirc_payload(&self.section(b"HIRC")?.data, bank_version)
    }

    pub(super) fn section(&self, magic: &[u8; 4]) -> Result<&RawSection> {
        self.sections
            .iter()
            .find(|section| &section.magic == magic)
            .ok_or(BnkError::MissingSection(*magic))
    }

    pub(super) fn section_mut(&mut self, magic: &[u8; 4]) -> Result<&mut RawSection> {
        self.sections
            .iter_mut()
            .find(|section| &section.magic == magic)
            .ok_or(BnkError::MissingSection(*magic))
    }
}

#[derive(Debug, Clone)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct RawSection {
    pub magic: [u8; 4],
    pub section_length: u32,
    pub data: Vec<u8>,
}

impl RawSection {
    fn read_from<R>(reader: &mut R) -> Result<Option<Self>>
    where
        R: io::Read + io::Seek,
    {
        let Some(magic) = read_section_magic(reader)? else {
            return Ok(None);
        };
        let section_length = reader.read_u32::<LE>()?;
        let data = reader.read_vec_u8(section_length as usize)?;
        Ok(Some(RawSection {
            magic,
            section_length,
            data,
        }))
    }

    fn write_to<W>(&self, writer: &mut W) -> Result<()>
    where
        W: io::Write + io::Seek,
    {
        writer.write_all(&self.magic)?;
        writer.write_u32::<LE>(usize_to_u32(self.data.len(), "section")?)?;
        writer.write_all(&self.data)?;
        Ok(())
    }

    pub(super) fn set_data(&mut self, data: Vec<u8>) {
        self.section_length = data.len() as u32;
        self.data = data;
    }
}

#[derive(Debug, Clone)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct Bkhd {
    pub version: u32,
    pub id: u32,
    pub unknown: Vec<u8>,
}

impl Bkhd {
    fn from_payload(data: &[u8]) -> Result<Self> {
        ensure_minimum_size("BKHD", data.len(), 8)?;
        let mut reader = Cursor::new(data);
        Ok(Bkhd {
            version: reader.read_u32::<LE>()?,
            id: reader.read_u32::<LE>()?,
            unknown: data[8..].to_vec(),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct WemData {
    pub id: u32,
    pub data: Vec<u8>,
}

struct RebuiltAudioSections {
    entries: Vec<DidxEntry>,
    data: Vec<u8>,
}

pub(super) fn parse_didx_payload(data: &[u8]) -> Result<Vec<DidxEntry>> {
    ensure_didx_size(data.len())?;
    let mut reader = Cursor::new(data);
    let entry_count = data.len() / size_of::<DidxEntry>();
    let mut entries = Vec::with_capacity(entry_count);
    for _ in 0..entry_count {
        entries.push(read_didx_entry(&mut reader)?);
    }
    Ok(entries)
}

pub(super) fn extract_wem_data_from_payloads(
    entries: &[DidxEntry],
    data: &[u8],
) -> Result<Vec<WemData>> {
    entries
        .iter()
        .map(|entry| extract_wem_data_entry(entry, data))
        .collect()
}

fn read_section_magic<R>(reader: &mut R) -> Result<Option<[u8; 4]>>
where
    R: io::Read,
{
    let mut magic = [0u8; 4];
    let read_size = reader.read(&mut magic)?;
    if read_size == 0 {
        return Ok(None);
    }
    reader.read_exact(&mut magic[read_size..])?;
    Ok(Some(magic))
}

fn ensure_minimum_size(name: &str, got: usize, expected: usize) -> Result<()> {
    if got >= expected {
        return Ok(());
    }
    Err(BnkError::BadDataSize {
        name: name.to_string(),
        expected: expected as u64,
        got: got as u64,
        start: 0,
    })
}

fn ensure_didx_size(size: usize) -> Result<()> {
    if size.is_multiple_of(size_of::<DidxEntry>()) {
        return Ok(());
    }
    Err(BnkError::InvalidSectionSize {
        name: "DIDX".to_string(),
        size,
    })
}

fn read_didx_entry<R>(reader: &mut R) -> Result<DidxEntry>
where
    R: io::Read,
{
    Ok(DidxEntry {
        id: reader.read_u32::<LE>()?,
        offset: reader.read_u32::<LE>()?,
        length: reader.read_u32::<LE>()?,
    })
}

fn extract_wem_data_entry(entry: &DidxEntry, data: &[u8]) -> Result<WemData> {
    let start = entry.offset as usize;
    let end = start
        .checked_add(entry.length as usize)
        .ok_or(BnkError::Invalid("WEM range overflow"))?;
    ensure_wem_data_range(entry, data.len(), end)?;
    Ok(WemData {
        id: entry.id,
        data: data[start..end].to_vec(),
    })
}

fn ensure_wem_data_range(entry: &DidxEntry, data_size: usize, end: usize) -> Result<()> {
    if end <= data_size {
        return Ok(());
    }
    Err(BnkError::BadDataSize {
        name: format!("WEM {}", entry.id),
        expected: end as u64,
        got: data_size as u64,
        start: entry.offset as u64,
    })
}

fn check_ids(wems: &[WemData]) -> Result<()> {
    let mut seen = HashSet::new();
    if wems.iter().any(|w| !seen.insert(w.id)) {
        return Err(BnkError::Invalid("duplicate WEM ID"));
    }
    Ok(())
}

fn rebuild_audio_sections(wems: &[WemData], alignment: usize) -> Result<RebuiltAudioSections> {
    let mut entries = Vec::with_capacity(wems.len());
    let mut data = Vec::new();
    for wem in wems {
        data.resize(data.len().next_multiple_of(alignment), 0);
        entries.push(didx_entry_for_wem(wem, data.len())?);
        data.extend_from_slice(&wem.data);
    }
    Ok(RebuiltAudioSections { entries, data })
}

fn didx_entry_for_wem(wem: &WemData, offset: usize) -> Result<DidxEntry> {
    Ok(DidxEntry {
        id: wem.id,
        offset: usize_to_u32(offset, "WEM offset")?,
        length: usize_to_u32(wem.data.len(), "WEM length")?,
    })
}

fn usize_to_u32(value: usize, name: &str) -> Result<u32> {
    u32::try_from(value).map_err(|_| BnkError::NumberTooLarge {
        name: name.to_string(),
        value,
    })
}

fn encode_didx_payload(entries: &[DidxEntry]) -> Result<Vec<u8>> {
    let mut data = Vec::with_capacity(size_of_val(entries));
    for entry in entries {
        data.write_u32::<LE>(entry.id)?;
        data.write_u32::<LE>(entry.offset)?;
        data.write_u32::<LE>(entry.length)?;
    }
    Ok(data)
}

pub(super) fn parse_hirc_payload(data: &[u8], bank_version: u32) -> Result<Vec<HircEntry>> {
    let mut reader = Cursor::new(data);
    let count = reader.read_u32::<LE>()?;
    let context = HircParseContext { bank_version };
    let mut entries = Vec::new();
    for _ in 0..count {
        entries.push(read_hirc_entry(&mut reader, context)?);
    }
    if reader.position() != data.len() as u64 {
        return Err(BnkError::Invalid("trailing HIRC bytes"));
    }
    Ok(entries)
}

fn read_hirc_entry<R>(reader: &mut R, context: HircParseContext) -> Result<HircEntry>
where
    R: io::Read + io::Seek,
{
    let entry_type = reader.read_u8()?;
    let entry_type = HircEntryType::from_repr(entry_type)
        // FromRepr constructs Unknown(0) at the enum's implicit discriminant.
        .filter(|kind| !matches!(kind, HircEntryType::Unknown(_)))
        .unwrap_or(HircEntryType::Unknown(entry_type));
    HircEntry::from_reader_with_context(reader, entry_type, context)
}
