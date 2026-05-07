pub mod hirc;
pub mod raw;

use std::io;

use byteorder::{LE, ReadBytesExt, WriteBytesExt};

use hirc::*;
pub use raw::{Bkhd, BnkRaw, RawSection, WemData};

#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

type Result<T> = std::result::Result<T, BnkError>;

#[derive(Debug, thiserror::Error)]
pub enum BnkError {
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
    #[error("Unknown HIRC entry type at offset {0}: {0}")]
    UnknownHircEntryType(u64, u8),
    #[error("Unknown SoundType at offset {0}: {0}")]
    UnknownSoundType(u64, u8),
    #[error("Unknown EventActionScope at offset {0}: {0}")]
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
        let bank_version = raw.parse_bkhd()?.version;
        let mut sections = Vec::with_capacity(raw.sections.len());
        let mut didx_entries: Option<Vec<DidxEntry>> = None;
        for raw_section in &raw.sections {
            let section = Section::from_raw(raw_section, didx_entries.as_deref(), bank_version)?;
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
                        let entry_bytes: [u8; 12] = unsafe { std::mem::transmute(entry.clone()) };
                        writer.write_all(&entry_bytes)?;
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
                    let data_start_pos = writer.stream_position()?;
                    for (i, data) in data_list.iter().enumerate() {
                        let entry = &didx_entries[i];
                        writer.seek(io::SeekFrom::Start(data_start_pos + entry.offset as u64))?;
                        writer.write_all(data)?;
                        // Unimplemented feature: 16字节对齐 padding
                    }
                }
                SectionPayload::Unk { data } => {
                    writer.write_all(data)?;
                }
            }

            let end_pos = writer.stream_position()?;
            // write section length
            let length = (end_pos - start_pos) as u32;
            writer.seek(io::SeekFrom::Start(start_pos - 4))?;
            writer.write_u32::<LE>(length)?;
            writer.seek(io::SeekFrom::Start(end_pos))?;
        }
        Ok(())
    }

    fn fix_values(&mut self) -> Result<()> {
        // 查找 DIDX 和 DATA 部分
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

        // 修复偏移和长度值
        let mut current_offset = 0u32;
        for (didx_entry, data) in didx_entries.iter_mut().zip(data_list.iter()) {
            current_offset = align_data_offset(current_offset);
            didx_entry.length = data.len() as u32;
            didx_entry.offset = current_offset;
            current_offset += didx_entry.length;
        }

        Ok(())
    }
}

fn align_data_offset(offset: u32) -> u32 {
    let remainder = offset % 16;
    if remainder == 0 {
        return offset;
    }
    offset + 16 - remainder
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

fn parse_data_payload(didx_entries: Option<&[DidxEntry]>, data: &[u8]) -> Result<SectionPayload> {
    let didx_entries = didx_entries.ok_or(BnkError::MissingDidx)?;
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
    ) -> Result<Self> {
        let payload = match &raw.magic {
            b"BKHD" => parse_bkhd_payload(&raw.data)?,
            b"DIDX" => SectionPayload::Didx {
                entries: raw::parse_didx_payload(&raw.data)?,
            },
            b"HIRC" => SectionPayload::Hirc {
                entries: raw::parse_hirc_payload(&raw.data, bank_version)?,
            },
            b"DATA" => parse_data_payload(didx_entries, &raw.data)?,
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
    use std::{
        fs::{self, File},
        io::{self, Seek},
    };

    use byteorder::{LE, WriteBytesExt};

    use crate::rwext::ReadVecExt;

    use super::*;

    const INPUT_HIRC: &str = "test_files/Wp00_Cmn.sbnk.1.X64";
    const INPUT_HIRC_2: &str = "test_files/bgm_resident_ev.sbnk.1.X64";
    const INPUT_DIDX_DATA: &str = "test_files/Wp00_Cmn_m.sbnk.1.X64";

    #[test]
    fn test_hirc() {
        let input = fs::read(INPUT_HIRC).unwrap();
        let mut reader = io::Cursor::new(&input);
        let raw = BnkRaw::read_from(&mut reader).unwrap();
        let mut bnk = BnkDeep::parse_from_raw(&raw).unwrap();
        assert_eq!(&bnk.sections[0].magic, b"BKHD");

        let mut output = Vec::new();
        let mut writer = io::Cursor::new(&mut output);
        bnk.write_to(&mut writer).unwrap();
        assert!(input == output);
    }

    #[test]
    fn test_hirc_2() {
        let input = fs::read(INPUT_HIRC_2).unwrap();
        let mut reader = io::Cursor::new(&input);
        let raw = BnkRaw::read_from(&mut reader).unwrap();
        let mut bnk = BnkDeep::parse_from_raw(&raw).unwrap();

        let mut output = Vec::new();
        let mut writer = io::Cursor::new(&mut output);
        bnk.write_to(&mut writer).unwrap();
        assert!(input == output);
    }

    #[test]
    fn test_didx_data() {
        let input = fs::read(INPUT_DIDX_DATA).unwrap();
        let mut reader = io::Cursor::new(&input);
        let raw = BnkRaw::read_from(&mut reader).unwrap();
        let mut bnk = BnkDeep::parse_from_raw(&raw).unwrap();

        let mut output = Vec::new();
        let mut writer = io::Cursor::new(&mut output);
        bnk.write_to(&mut writer).unwrap();
        assert!(input == output);
    }

    #[test]
    fn test_raw_roundtrip() {
        let input = fs::read(INPUT_DIDX_DATA).unwrap();
        let mut reader = io::Cursor::new(&input);
        let raw = BnkRaw::read_from(&mut reader).unwrap();

        let mut output = Vec::new();
        let mut writer = io::Cursor::new(&mut output);
        raw.write_to(&mut writer).unwrap();
        assert_eq!(input, output);
    }

    #[test]
    fn test_raw_parse_bkhd() {
        let input = fs::read(INPUT_HIRC).unwrap();
        let mut reader = io::Cursor::new(&input);
        let raw = BnkRaw::read_from(&mut reader).unwrap();
        let bkhd = raw.parse_bkhd().unwrap();

        assert_eq!(bkhd.version, 145);
        assert_eq!(bkhd.id, 2395936707);
        assert_eq!(bkhd.unknown.len(), 32);
    }

    #[test]
    fn test_raw_replace_wem_data_only_rebuilds_audio_sections() {
        let input = fs::read(INPUT_DIDX_DATA).unwrap();
        let mut reader = io::Cursor::new(&input);
        let mut raw = BnkRaw::read_from(&mut reader).unwrap();
        let original_sections = raw.sections.clone();
        let original_wems = raw.extract_wem_data().unwrap();
        let replacement = WemData {
            id: original_wems[0].id,
            data: b"RIFFreplacement".to_vec(),
        };

        raw.replace_wem_data(&[replacement.clone()]).unwrap();
        let next_wems = raw.extract_wem_data().unwrap();
        let next_entries = raw.parse_didx().unwrap();

        assert_eq!(next_wems[0], replacement);
        assert!(next_entries.iter().all(|entry| entry.offset % 16 == 0));
        assert_non_audio_sections_unchanged(&original_sections, &raw.sections);
    }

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

    fn assert_non_audio_sections_unchanged(before: &[RawSection], after: &[RawSection]) {
        for (before, after) in before.iter().zip(after) {
            if matches!(&before.magic, b"DIDX" | b"DATA") {
                continue;
            }
            assert_eq!(before.magic, after.magic);
            assert_eq!(before.data, after.data);
        }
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

    #[test]
    #[ignore]
    fn test_on_all_files() {
        let wwise_path = "E:/dev/MHWs-in-json-1.0/Sound/Wwise";

        for entry in fs::read_dir(wwise_path).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            let path_str = path.to_str().unwrap();
            if path_str.contains(".sbnk.1.X64") {
                let file = File::open(&path).unwrap();
                let mut reader = io::BufReader::new(file);
                let magic = reader.read_vec_u8(4).unwrap();
                if magic != [b'B', b'K', b'H', b'D'] {
                    continue;
                }
                reader.seek(io::SeekFrom::Start(0)).unwrap();
                eprintln!("Testing {}", path_str);
                // exclude special files
                if ["System.sbnk.1.X64"].contains(&path.file_name().unwrap().to_str().unwrap()) {
                    eprintln!("Skipping special file.");
                    continue;
                }

                let raw = BnkRaw::read_from(&mut reader).unwrap();
                if let Err(e) = BnkDeep::parse_from_raw(&raw) {
                    eprintln!("Error on {}", path_str);
                    panic!("{:?}", e);
                };
            }
        }
    }
}
