mod edit;
pub mod hirc;
mod layout;
pub mod raw;
pub use edit::*;

use std::{collections::HashMap, io};

use byteorder::{LE, ReadBytesExt, WriteBytesExt};

use hirc::*;
pub use raw::{Bkhd, BnkRaw, RawSection, WemData};

#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

type Result<T> = std::result::Result<T, BnkError>;

#[derive(Debug, thiserror::Error)]
pub enum BnkError {
    #[error("{0}")]
    Invalid(&'static str),
    #[error("IO error: {0}")]
    IO(#[from] std::io::Error),
    #[error("Binrw error: {0}")]
    Binrw(#[from] binrw::Error),

    #[error("Accessing DATA section before DIDX section.")]
    MissingDidx,
    #[error("Missing section: {0:?}")]
    MissingSection([u8; 4]),
    #[error("Invalid {name} section size: {size}")]
    InvalidSectionSize { name: String, size: usize },
    #[error("Missing WEM entry: {0}")]
    MissingWem(u32),
    #[error("{name} is too large to fit in u32: {value}")]
    NumberTooLarge { name: String, value: usize },
    #[error("Unknown HIRC entry type at offset {0}: {1}")]
    UnknownHircEntryType(u64, u8),
    #[error("Unknown SoundType at offset {0}: {1}")]
    UnknownSoundType(u64, u8),
    #[error("Unknown EventActionScope at offset {0}: {1}")]
    UnknownEventActionScope(u64, u8),
    #[error(
        "Incorrect data size for {name}: expected {expected}, got {got}. Section start: {start}"
    )]
    BadDataSize {
        name: String,
        expected: u64,
        got: u64,
        start: u64,
    },
}

#[derive(Debug, Clone)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct BnkDeep {
    pub sections: Vec<Section>,
}

#[deprecated(note = "Use BnkDeep for full parsing or BnkRaw for shallow audio operations.")]
pub type Bnk = BnkDeep;

impl BnkDeep {
    pub fn parse_from_raw(raw: &BnkRaw) -> Result<Self> {
        let header = raw.parse_bkhd()?;
        let bank_version = header.version;
        let alignment = layout::Layout::alignment(&header).unwrap_or(16);
        let mut sections = Vec::with_capacity(raw.sections.len());
        let mut didx_entries: Option<Vec<DidxEntry>> = None;
        for raw_section in &raw.sections {
            let section = Section::from_raw(
                raw_section,
                didx_entries.as_deref(),
                bank_version,
                alignment,
            )?;
            if let SectionPayload::Didx { entries } = &section.payload {
                didx_entries = Some(entries.clone());
            }
            sections.push(section);
        }
        Ok(BnkDeep { sections })
    }

    #[deprecated(note = "Use BnkRaw::read_from plus BnkDeep::parse_from_raw.")]
    pub fn from_reader<R>(reader: &mut R) -> Result<Self>
    where
        R: io::Read + io::Seek,
    {
        let raw = BnkRaw::read_from(reader)?;
        Self::parse_from_raw(&raw)
    }

    pub fn write_to<W>(&mut self, writer: &mut W) -> Result<()>
    where
        W: io::Write + io::Seek,
    {
        // fix values
        self.fix_values()?;

        let mut didx_entries: Option<&[DidxEntry]> = None;

        for section in &mut self.sections {
            writer.write_all(&section.magic)?;
            // fix section length
            writer.write_u32::<LE>(0)?;
            let start_pos = writer.stream_position()?;

            match &mut section.payload {
                SectionPayload::Bkhd {
                    version,
                    id,
                    unknown,
                } => {
                    writer.write_u32::<LE>(*version)?;
                    writer.write_u32::<LE>(*id)?;
                    writer.write_all(unknown)?;
                }
                SectionPayload::Didx { entries } => {
                    didx_entries.replace(entries);
                    for entry in entries.iter() {
                        writer.write_u32::<LE>(entry.id)?;
                        writer.write_u32::<LE>(entry.offset)?;
                        writer.write_u32::<LE>(entry.length)?;
                    }
                }
                SectionPayload::Hirc { entries } => {
                    writer.write_u32::<LE>(entries.len() as u32)?;
                    for entry in entries.iter_mut() {
                        entry.write_to(writer)?;
                    }
                }
                SectionPayload::Data { data_list } => {
                    let Some(didx_entries) = didx_entries else {
                        return Err(BnkError::MissingDidx);
                    };
                    let mut pos = 0;
                    for (entry, data) in didx_entries.iter().zip(data_list.iter()) {
                        io::copy(
                            &mut io::Read::take(io::repeat(0), u64::from(entry.offset - pos)),
                            writer,
                        )?;
                        writer.write_all(data)?;
                        pos = entry.offset + entry.length;
                    }
                }
                SectionPayload::Unk { data } => {
                    writer.write_all(data)?;
                }
            }

            let end_pos = writer.stream_position()?;
            // write section length
            let length = u32::try_from(end_pos - start_pos)
                .map_err(|_| BnkError::Invalid("section too large"))?;
            section.section_length = length;
            writer.seek(io::SeekFrom::Start(start_pos - 4))?;
            writer.write_u32::<LE>(length)?;
            writer.seek(io::SeekFrom::Start(end_pos))?;
        }
        Ok(())
    }

    fn fix_values(&mut self) -> Result<()> {
        let header = self.sections.iter().find_map(|s| match &s.payload {
            SectionPayload::Bkhd {
                version,
                id,
                unknown,
            } => Some(Bkhd {
                version: *version,
                id: *id,
                unknown: unknown.clone(),
            }),
            _ => None,
        });
        let alignment = header
            .as_ref()
            .and_then(|h| layout::Layout::alignment(h).ok())
            .unwrap_or(16);

        let mut didx_section = None;
        let mut data_section = None;

        for section in &mut self.sections {
            match &mut section.payload {
                SectionPayload::Didx { entries } => {
                    didx_section = Some(entries);
                }
                SectionPayload::Data { data_list } => {
                    data_section = Some(data_list);
                }
                _ => {}
            }
        }

        // 确保找到了 DIDX 和 DATA 部分
        let (didx_entries, data_list) = match (didx_section, data_section) {
            (Some(didx), Some(data)) => (didx, data),
            _ => return Ok(()), // 如果没有 DIDX 或 DATA 部分，直接返回
        };

        // 检查 DIDX 条目数量是否与 DATA 列表数量匹配
        if didx_entries.len() != data_list.len() {
            return Err(BnkError::BadDataSize {
                name: "DIDX entries".to_string(),
                expected: data_list.len() as u64,
                got: didx_entries.len() as u64,
                start: 0,
            });
        }

        let mut changed = HashMap::new();
        let mut pos = 0usize;
        for (entry, data) in didx_entries.iter_mut().zip(data_list.iter()) {
            pos = pos.next_multiple_of(alignment);
            entry.offset = u32::try_from(pos).map_err(|_| BnkError::Invalid("DATA too large"))?;
            pos += data.len();
            if pos > u32::MAX as usize {
                return Err(BnkError::Invalid("DATA too large"));
            }
            if entry.length != data.len() as u32 {
                entry.length = data.len() as u32;
                changed.insert(entry.id, entry.length);
            }
        }
        // The legacy editor changes data_list directly. Use the same wire-level
        // size patch as BnkRaw without reinterpreting its historical field names.
        if !changed.is_empty()
            && let Some(h) = header
            && layout::Layout::for_version(h.version).is_some()
        {
            for s in &mut self.sections {
                if let SectionPayload::Hirc { entries } = &mut s.payload {
                    let mut out = io::Cursor::new(Vec::new());
                    out.write_u32::<LE>(entries.len() as u32)?;
                    for e in entries.iter_mut() {
                        e.write_to(&mut out)?
                    }
                    edit::sync_media_sizes(out.get_mut(), &changed)?;
                    *entries = raw::parse_hirc_payload(out.get_ref(), h.version)?;
                }
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct Section {
    pub magic: [u8; 4],
    pub section_length: u32,
    #[cfg_attr(feature = "serde", serde(flatten))]
    pub payload: SectionPayload,
}

fn parse_bkhd_payload(data: &[u8]) -> Result<SectionPayload> {
    if data.len() < 8 {
        return Err(BnkError::BadDataSize {
            name: "BKHD".to_string(),
            expected: 8,
            got: data.len() as u64,
            start: 0,
        });
    }
    let mut reader = io::Cursor::new(data);
    Ok(SectionPayload::Bkhd {
        version: reader.read_u32::<LE>()?,
        id: reader.read_u32::<LE>()?,
        unknown: data[8..].to_vec(),
    })
}

fn parse_data_payload(
    didx_entries: Option<&[DidxEntry]>,
    data: &[u8],
    alignment: usize,
) -> Result<SectionPayload> {
    let didx_entries = didx_entries.ok_or(BnkError::MissingDidx)?;
    // The legacy Data variant cannot carry arbitrary gaps. Preserve noncanonical
    // layouts verbatim and leave media access to BnkRaw.
    let mut pos = 0usize;
    for e in didx_entries {
        let start = e.offset as usize;
        if start != pos.next_multiple_of(alignment)
            || !data
                .get(pos..start)
                .is_some_and(|gap| gap.iter().all(|&x| x == 0))
        {
            return Ok(SectionPayload::Unk {
                data: data.to_vec(),
            });
        }
        pos = start + e.length as usize;
    }
    if pos != data.len() {
        return Ok(SectionPayload::Unk {
            data: data.to_vec(),
        });
    }
    let data_list = raw::extract_wem_data_from_payloads(didx_entries, data)?
        .into_iter()
        .map(|wem| wem.data)
        .collect();
    Ok(SectionPayload::Data { data_list })
}

impl Section {
    fn from_raw(
        raw: &RawSection,
        didx_entries: Option<&[DidxEntry]>,
        bank_version: u32,
        alignment: usize,
    ) -> Result<Self> {
        let payload = match &raw.magic {
            b"BKHD" => parse_bkhd_payload(&raw.data)?,
            b"DIDX" => SectionPayload::Didx {
                entries: raw::parse_didx_payload(&raw.data)?,
            },
            b"HIRC" => match raw::parse_hirc_payload(&raw.data, bank_version) {
                Ok(entries) => SectionPayload::Hirc { entries },
                Err(_) => SectionPayload::Unk {
                    data: raw.data.clone(),
                },
            },
            b"DATA" => parse_data_payload(didx_entries, &raw.data, alignment)?,
            _ => SectionPayload::Unk {
                data: raw.data.clone(),
            },
        };

        Ok(Section {
            magic: raw.magic,
            section_length: raw.section_length,
            payload,
        })
    }
}

#[derive(Debug, Clone)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[cfg_attr(feature = "serde", serde(tag = "type"))]
pub enum SectionPayload {
    Bkhd {
        version: u32,
        id: u32,
        unknown: Vec<u8>,
    },
    Didx {
        entries: Vec<DidxEntry>,
    },
    Hirc {
        entries: Vec<HircEntry>,
    },
    Data {
        data_list: Vec<Vec<u8>>,
    },
    Unk {
        data: Vec<u8>,
    },
}

#[repr(C)]
#[derive(Debug, Clone)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct DidxEntry {
    pub id: u32,
    pub offset: u32,
    pub length: u32,
}

#[cfg(test)]
mod tests {
    use super::*;
    use byteorder::{LE, WriteBytesExt};
    use std::io;

    #[test]
    fn test_raw_audio_parsing_ignores_invalid_hirc() {
        let input = invalid_hirc_with_valid_audio_bank().unwrap();
        let mut reader = io::Cursor::new(&input);
        let raw = BnkRaw::read_from(&mut reader).unwrap();

        assert_eq!(raw.parse_bkhd().unwrap().version, 145);
        assert_eq!(raw.parse_didx().unwrap().len(), 1);
        assert_eq!(raw.extract_wem_data().unwrap()[0].data, b"RIFF");
        assert!(raw.parse_hirc().is_err());
    }

    fn invalid_hirc_with_valid_audio_bank() -> io::Result<Vec<u8>> {
        let mut data = Vec::new();
        write_section(&mut data, b"BKHD", &valid_bkhd_payload()?)?;
        write_section(&mut data, b"DIDX", &valid_didx_payload()?)?;
        write_section(&mut data, b"DATA", b"RIFF")?;
        write_section(&mut data, b"HIRC", &[1, 0, 0, 0, 2])?;
        Ok(data)
    }

    fn valid_bkhd_payload() -> io::Result<Vec<u8>> {
        let mut data = Vec::new();
        data.write_u32::<LE>(145)?;
        data.write_u32::<LE>(1)?;
        Ok(data)
    }

    fn valid_didx_payload() -> io::Result<Vec<u8>> {
        let mut data = Vec::new();
        data.write_u32::<LE>(7)?;
        data.write_u32::<LE>(0)?;
        data.write_u32::<LE>(4)?;
        Ok(data)
    }

    fn write_section(writer: &mut Vec<u8>, magic: &[u8; 4], data: &[u8]) -> io::Result<()> {
        writer.extend_from_slice(magic);
        writer.write_u32::<LE>(data.len() as u32)?;
        writer.extend_from_slice(data);
        Ok(())
    }
}
