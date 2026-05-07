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

const DATA_ALIGNMENT: usize = 16;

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

    pub fn extract_wem_data(&self) -> Result<Vec<WemData>> {
        extract_wem_data_from_payloads(&self.parse_didx()?, &self.section(b"DATA")?.data)
    }

    pub fn replace_wem_data(&mut self, replacements: &[WemData]) -> Result<()> {
        let current_wems = self.extract_wem_data()?;
        let next_wems = apply_wem_replacements(current_wems, replacements)?;
        let rebuilt = rebuild_audio_sections(&next_wems)?;
        self.section_mut(b"DIDX")?
            .set_data(encode_didx_payload(&rebuilt.entries)?);
        self.section_mut(b"DATA")?.set_data(rebuilt.data);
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

    fn section_mut(&mut self, magic: &[u8; 4]) -> Result<&mut RawSection> {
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
        writer.write_u32::<LE>(self.data.len() as u32)?;
        writer.write_all(&self.data)?;
        Ok(())
    }

    fn set_data(&mut self, data: Vec<u8>) {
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
    if size % size_of::<DidxEntry>() == 0 {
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
    let end = start + entry.length as usize;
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

fn apply_wem_replacements(
    current_wems: Vec<WemData>,
    replacements: &[WemData],
) -> Result<Vec<WemData>> {
    ensure_replacement_ids_exist(&current_wems, replacements)?;
    Ok(current_wems
        .into_iter()
        .map(|wem| replace_wem_entry(wem, replacements))
        .collect())
}

fn ensure_replacement_ids_exist(current_wems: &[WemData], replacements: &[WemData]) -> Result<()> {
    let current_ids = current_wems
        .iter()
        .map(|wem| wem.id)
        .collect::<HashSet<_>>();
    for replacement in replacements {
        if !current_ids.contains(&replacement.id) {
            return Err(BnkError::MissingWem(replacement.id));
        }
    }
    Ok(())
}

fn replace_wem_entry(wem: WemData, replacements: &[WemData]) -> WemData {
    let Some(replacement) = replacements.iter().find(|candidate| candidate.id == wem.id) else {
        return wem;
    };
    WemData {
        id: wem.id,
        data: replacement.data.clone(),
    }
}

fn rebuild_audio_sections(wems: &[WemData]) -> Result<RebuiltAudioSections> {
    let mut entries = Vec::with_capacity(wems.len());
    let mut data = Vec::new();
    for wem in wems {
        pad_to_data_alignment(&mut data);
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

fn pad_to_data_alignment(data: &mut Vec<u8>) {
    let padding_size = padding_size_for(data.len());
    data.extend(std::iter::repeat_n(0, padding_size));
}

fn padding_size_for(size: usize) -> usize {
    (DATA_ALIGNMENT - (size % DATA_ALIGNMENT)) % DATA_ALIGNMENT
}

fn encode_didx_payload(entries: &[DidxEntry]) -> Result<Vec<u8>> {
    let mut data = Vec::with_capacity(entries.len() * size_of::<DidxEntry>());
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
    let mut entries = Vec::with_capacity(count as usize);
    for _ in 0..count {
        entries.push(read_hirc_entry(&mut reader, context)?);
    }
    Ok(entries)
}

fn read_hirc_entry<R>(reader: &mut R, context: HircParseContext) -> Result<HircEntry>
where
    R: io::Read + io::Seek,
{
    let entry_type = reader.read_u8()?;
    let entry_type =
        HircEntryType::from_repr(entry_type).unwrap_or(HircEntryType::Unknown(entry_type));
    HircEntry::from_reader_with_context(reader, entry_type, context)
}
