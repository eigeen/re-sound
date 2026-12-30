//! Container indexes and streaming copies. No HIRC layout knowledge.
mod bank;
mod package;
pub use bank::*;
use io::Result;
pub use package::*;
use std::{
    fs::File,
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub enum Endian {
    Little,
    Big,
}
impl Endian {
    fn detect(b: [u8; 4], size: u64) -> Self {
        let le = u32::from_le_bytes(b) as u64;
        let be = u32::from_be_bytes(b) as u64;
        if be <= size && be < le {
            Self::Big
        } else {
            Self::Little
        }
    }
    pub fn word(self, b: [u8; 4]) -> u32 {
        match self {
            Self::Little => u32::from_le_bytes(b),
            Self::Big => u32::from_be_bytes(b),
        }
    }
    pub fn bytes(self, n: u32) -> [u8; 4] {
        match self {
            Self::Little => n.to_le_bytes(),
            Self::Big => n.to_be_bytes(),
        }
    }
    fn read(self, r: &mut impl Read) -> Result<u32> {
        Ok(self.word(array(r)?))
    }
    fn put(self, w: &mut impl Write, n: u32) -> Result<()> {
        w.write_all(&self.bytes(n))
    }
}
fn invalid(msg: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.into())
}
fn array<const N: usize>(r: &mut impl Read) -> Result<[u8; N]> {
    let mut b = [0; N];
    r.read_exact(&mut b)?;
    Ok(b)
}
fn narrow(n: u64) -> Result<u32> {
    n.try_into()
        .map_err(|_| invalid(format!("size or offset exceeds 32 bits: {n}")))
}
fn copy(r: &mut impl Read, w: &mut impl Write, n: u64) -> Result<()> {
    if io::copy(&mut r.take(n), w)? != n {
        return Err(io::ErrorKind::UnexpectedEof.into());
    }
    Ok(())
}
fn at(r: &mut impl Seek, pos: u64) -> Result<()> {
    r.seek(SeekFrom::Start(pos))?;
    Ok(())
}
fn range(r: &mut (impl Read + Seek), pos: u64, n: u32) -> Result<Vec<u8>> {
    at(r, pos)?;
    let mut b = vec![];
    copy(r, &mut b, n.into())?;
    Ok(b)
}
#[derive(Debug, Clone)]
pub enum Media {
    File(PathBuf),
    Bytes(Arc<[u8]>),
    Prefix(PathBuf, u32),
}
impl From<Vec<u8>> for Media {
    fn from(b: Vec<u8>) -> Self {
        Self::Bytes(b.into())
    }
}
impl Media {
    pub fn size(&self) -> Result<u32> {
        match self {
            Self::File(p) => narrow(File::open(p)?.metadata()?.len()),
            Self::Bytes(b) => narrow(b.len() as u64),
            Self::Prefix(p, n) => {
                if File::open(p)?.metadata()?.len() >= *n as u64 {
                    Ok(*n)
                } else {
                    Err(invalid("short prefix source"))
                }
            }
        }
    }
    fn reader(&self) -> Result<Box<dyn Read + '_>> {
        Ok(match self {
            Self::File(p) => Box::new(File::open(p)?),
            Self::Prefix(p, n) => Box::new(File::open(p)?.take(*n as u64)),
            Self::Bytes(b) => Box::new(&b[..]),
        })
    }
}

#[derive(Debug, Clone)]
struct Payload {
    offset: u64,
    len: u32,
    media: Option<Media>,
}
impl Payload {
    fn original(offset: u64, len: u32) -> Self {
        Self {
            offset,
            len,
            media: None,
        }
    }
    fn replace(&mut self, media: Media) -> Result<()> {
        self.len = media.size()?;
        self.media = Some(media);
        Ok(())
    }
    fn reader<'a>(&'a self, r: &'a mut (impl Read + Seek)) -> Result<Box<dyn Read + 'a>> {
        if let Some(m) = &self.media {
            return m.reader();
        }
        at(r, self.offset)?;
        Ok(Box::new(r.take(self.len.into())))
    }
    fn write(&self, r: &mut (impl Read + Seek), w: &mut impl Write) -> Result<()> {
        if let Some(m) = &self.media
            && m.size()? != self.len
        {
            return Err(invalid("replacement changed size"));
        }
        copy(&mut self.reader(r)?, w, self.len.into())
    }
}

#[derive(Debug, Clone, Copy)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct Change {
    pub id: u32,
    pub old_len: u32,
    pub new_len: u32,
}

/// Stage beside the destination and publish only after all writes have succeeded.
/// Never truncate an existing file, even when it is also the source.
pub fn save_new(path: &Path, write: impl FnOnce(&mut File) -> Result<()>) -> Result<()> {
    let mut tmp = tempfile::NamedTempFile::new_in(
        path.parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new(".")),
    )?;
    write(tmp.as_file_mut())?;
    tmp.as_file_mut().sync_all()?;
    tmp.persist_noclobber(path).map_err(|e| e.error)?;
    Ok(())
}
