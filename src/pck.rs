use std::{
    fs::File,
    io::{self, Read},
};

use byteorder::{LE, ReadBytesExt, WriteBytesExt};
#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

use crate::utils;
mod pack;
pub use pack::*;

type Result<T> = std::result::Result<T, PckError>;

#[derive(Debug, thiserror::Error)]
pub enum PckError {
    #[error("IO error: {0}")]
    IO(#[from] std::io::Error),

    #[error("Invalid magic of PCK file: {0:X?}")]
    InvalidMagic([u8; 4]),
    #[error("Assertion failed: {0}")]
    Assertion(String),
}

pub struct Pck<R> {
    reader: R,
    header: PckHeader,
}

impl Pck<io::BufReader<File>> {
    pub fn from_file(path: impl AsRef<std::path::Path>) -> Result<Self> {
        let file = File::open(path)?;
        let reader = io::BufReader::new(file);
        Self::from_reader(reader)
    }
}

impl<R> Pck<R>
where
    R: io::Read + io::Seek,
{
    pub fn from_reader(mut reader: R) -> Result<Self>
    where
        R: io::Read + io::Seek,
    {
        let header = PckHeader::from_reader(&mut reader)?;

        Ok(Pck { reader, header })
    }

    pub fn header(&self) -> &PckHeader {
        &self.header
    }

    pub fn header_mut(&mut self) -> &mut PckHeader {
        &mut self.header
    }

    pub fn has_data(&mut self) -> bool {
        self.validate()
            .is_ok_and(|state| state == PackageState::Complete)
            && !self.header.wem_entries.is_empty()
    }

    pub fn wem_reader(&mut self, index: usize) -> Option<PckWemReader<'_, R>> {
        if index >= self.header.wem_entries.len() {
            return None;
        }
        let entry = &self.header.wem_entries[index];

        Some(PckWemReader::new(&mut self.reader, entry))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct PckHeader {
    pub header_length: u32,
    pub unk2: u32,
    pub string_table: Vec<PckString>,
    pub bnk_table_data: Vec<u32>,
    pub wem_entries: Vec<PckWemEntry>,
    pub unk_struct_data: Vec<u32>,
}

impl PckHeader {
    pub fn from_reader<R>(reader: &mut R) -> Result<Self>
    where
        R: io::Read + io::Seek,
    {
        let mut magic = [0; 4];
        reader.read_exact(&mut magic)?;
        if &magic != b"AKPK" {
            return Err(PckError::InvalidMagic(magic));
        }
        let header_length = reader.read_u32::<LE>()?;
        let unk2 = reader.read_u32::<LE>()?;
        let language_length = reader.read_u32::<LE>()?;
        let bnk_table_length = reader.read_u32::<LE>()?;
        let wem_table_length = reader.read_u32::<LE>()?;
        let unk_struct_length = reader.read_u32::<LE>()?;

        if 20
            + u64::from(language_length)
            + u64::from(bnk_table_length)
            + u64::from(wem_table_length)
            + u64::from(unk_struct_length)
            != u64::from(header_length)
            || bnk_table_length % 4 != 0
            || unk_struct_length % 4 != 0
            || language_length < 4
        {
            return Err(PckError::Assertion(
                "inconsistent AKPK header lengths".into(),
            ));
        }
        let pos = reader.stream_position()?;
        if reader.seek(io::SeekFrom::End(0))? < pos + u64::from(header_length) - 20 {
            return Err(io::Error::from(io::ErrorKind::UnexpectedEof).into());
        }
        reader.seek(io::SeekFrom::Start(pos))?;
        // read strings
        #[derive(Debug)]
        struct PckStringEntry {
            offset: u32,
            index: u32,
        }
        let string_start_pos = reader.stream_position()?;
        let string_count = reader.read_u32::<LE>()?;
        if string_count > (language_length - 4) / 8 {
            return Err(PckError::Assertion("language count".into()));
        }
        let mut entries = Vec::new();
        for _ in 0..string_count {
            entries.push(PckStringEntry {
                offset: reader.read_u32::<LE>()?,
                index: reader.read_u32::<LE>()?,
            });
        }
        let mut string_table = Vec::with_capacity(string_count as usize);
        for entry in entries {
            reader.seek(io::SeekFrom::Start(string_start_pos + entry.offset as u64))?;
            if entry.offset >= language_length || entry.offset < 4 + string_count * 8 {
                return Err(PckError::Assertion("language offset".into()));
            }
            let wstr = utils::string_from_utf16_reader(
                &mut reader.take((language_length - entry.offset) as u64),
            )?;
            string_table.push(PckString {
                index: entry.index,
                value: wstr,
            });
        }
        reader.seek(io::SeekFrom::Start(
            string_start_pos + language_length as u64,
        ))?;

        let mut bnk_table_data = vec![0u32; bnk_table_length as usize / 4];
        for i in 0..(bnk_table_length / 4) {
            bnk_table_data[i as usize] = reader.read_u32::<LE>()?;
        }

        let wem_count = reader.read_u32::<LE>()?;
        if 4 + 20 * u64::from(wem_count) != u64::from(wem_table_length) {
            return Err(PckError::Assertion("WEM table size".into()));
        }
        let mut wem_entries = Vec::new();
        for _ in 0..wem_count {
            let entry = PckWemEntry {
                id: reader.read_u32::<LE>()?,
                one: reader.read_u32::<LE>()?,
                length: reader.read_u32::<LE>()?,
                offset: reader.read_u32::<LE>()?,
                language_id: reader.read_u32::<LE>()?,
            };
            if entry.one == 0 {
                return Err(PckError::Assertion("zero block size".into()));
            }
            wem_entries.push(entry);
        }

        let mut unk_struct_data = vec![0u32; unk_struct_length as usize / 4];
        for i in 0..(unk_struct_length / 4) {
            unk_struct_data[i as usize] = reader.read_u32::<LE>()?;
        }

        Ok(PckHeader {
            header_length,
            unk2,
            string_table,
            bnk_table_data,
            wem_entries,
            unk_struct_data,
        })
    }

    pub fn write_to<W>(&self, writer: &mut W) -> io::Result<()>
    where
        W: io::Write + io::Seek,
    {
        let start = writer.stream_position()?;
        writer.write_all(b"AKPK")?;
        writer.write_u32::<LE>(0)?; // header_length
        writer.write_u32::<LE>(self.unk2)?;
        writer.write_u32::<LE>(0)?; // language_length
        writer.write_u32::<LE>(0)?; // bnk_table_length
        writer.write_u32::<LE>(0)?; // wem_table_length
        writer.write_u32::<LE>(0)?; // unk_struct_length

        // write strings
        let language_size = utils::calc_write_size(writer, |writer| {
            writer.write_u32::<LE>(self.string_table.len() as u32)?; // string_count
            let mut utf16_strings = vec![];
            for string in &self.string_table {
                utf16_strings.push(utils::string_to_utf16_bytes(&string.value));
            }
            // calculate offsets and write string entries
            let mut offset = size_of::<u32>() + size_of::<u32>() * 2 * self.string_table.len();
            utf16_strings.iter().zip(&self.string_table).try_for_each(
                |(utf16_bytes, pck_string)| -> io::Result<()> {
                    writer.write_u32::<LE>(offset as u32)?;
                    writer.write_u32::<LE>(pck_string.index)?;
                    offset += utf16_bytes.len();
                    Ok(())
                },
            )?;
            // write string data
            for utf16_bytes in utf16_strings {
                writer.write_all(&utf16_bytes)?;
            }
            Ok(())
        })?;

        for data in &self.bnk_table_data {
            writer.write_u32::<LE>(*data)?;
        }
        writer.write_u32::<LE>(self.wem_entries.len() as u32)?;
        for entry in &self.wem_entries {
            entry.write_to(writer)?;
        }
        for data in &self.unk_struct_data {
            writer.write_u32::<LE>(*data)?;
        }

        let bnk_table_size = self.bnk_table_size();
        let wem_table_size = self.wem_table_size();
        let unk_struct_size = self.unk_struct_size();
        let header_size = size_of::<u32>() * 5
            + language_size as usize
            + bnk_table_size
            + wem_table_size
            + unk_struct_size;
        let end_pos = writer.stream_position()?;

        writer.seek(io::SeekFrom::Start(start + 4))?;
        writer.write_u32::<LE>(header_size as u32)?;
        writer.seek(io::SeekFrom::Current(4))?;
        writer.write_u32::<LE>(language_size as u32)?;
        writer.write_u32::<LE>(bnk_table_size as u32)?;
        writer.write_u32::<LE>(wem_table_size as u32)?;
        writer.write_u32::<LE>(unk_struct_size as u32)?;

        writer.seek(io::SeekFrom::Start(end_pos))?;

        Ok(())
    }

    pub fn get_wem_offset_start(&self) -> u32 {
        // header_size + (magic + header_size(val))
        self.header_size() as u32 + 8
    }

    fn header_size(&self) -> usize {
        self.bnk_table_size()
            + self.wem_table_size()
            + self.unk_struct_size()
            + self.language_size()
            + size_of::<u32>() * 5 // unk + size(val)*4
    }

    fn bnk_table_size(&self) -> usize {
        self.bnk_table_data.len() * 4
    }

    fn wem_table_size(&self) -> usize {
        // entries_count(val) + entries_size
        4 + self.wem_entries.len() * size_of::<PckWemEntry>()
    }

    fn unk_struct_size(&self) -> usize {
        self.unk_struct_data.len() * 4
    }

    fn language_size(&self) -> usize {
        let mut size = 0;
        // strings size
        for string in &self.string_table {
            size += utils::string_to_utf16_bytes(&string.value).len();
        }
        // entries size = count(val) + entry*count
        size += 4 + self.string_table.len() * 8;
        size
    }
}

#[repr(C)]
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct PckWemEntry {
    pub id: u32,
    pub one: u32,
    pub length: u32,
    pub offset: u32,
    pub language_id: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
pub struct PckString {
    pub index: u32,
    pub value: String,
}

pub struct PckWemReader<'a, R> {
    reader: &'a mut R,
    entry: &'a PckWemEntry,
    read_size: usize,
}

impl<'a, R> PckWemReader<'a, R>
where
    R: io::Read + io::Seek,
{
    fn new(reader: &'a mut R, entry: &'a PckWemEntry) -> Self {
        PckWemReader {
            reader,
            entry,
            read_size: 0,
        }
    }
}

impl<R> io::Read for PckWemReader<'_, R>
where
    R: io::Read + io::Seek,
{
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.read_size == 0 {
            self.reader
                .seek(io::SeekFrom::Start(self.entry.byte_offset()))?;
        }
        let available = self.entry.length as usize - self.read_size;
        if available == 0 {
            return Ok(0);
        }

        let size = available.min(buf.len());
        self.reader.read_exact(&mut buf[..size])?;
        self.read_size += size;
        Ok(size)
    }
}
