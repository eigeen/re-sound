use std::io::{self, Read, Write};

pub trait ReadVecExt: Read {
    fn read_vec_u8(&mut self, vec_size: usize) -> io::Result<Vec<u8>> {
        if vec_size == 0 {
            return Ok(Vec::new());
        }
        let mut v = Vec::new();
        self.take(vec_size as u64).read_to_end(&mut v)?;
        if v.len() != vec_size {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        Ok(v)
    }

    fn read_vec_fn<F, T, E>(&mut self, vec_size: usize, mut f: F) -> std::result::Result<Vec<T>, E>
    where
        F: FnMut(&mut Self) -> std::result::Result<T, E>,
    {
        let mut v = Vec::new();
        for _ in 0..vec_size {
            v.push(f(self)?);
        }
        Ok(v)
    }
}

impl<T> ReadVecExt for T where T: Read {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BinrwNullString(pub binrw::NullString);

#[cfg(feature = "serde")]
impl serde::Serialize for BinrwNullString {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(&self.0.to_string())
    }
}

#[cfg(feature = "serde")]
impl<'de> serde::de::Deserialize<'de> for BinrwNullString {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let s = String::deserialize(deserializer)?;
        Ok(BinrwNullString(binrw::NullString::from(s)))
    }
}

impl AsRef<binrw::NullString> for BinrwNullString {
    fn as_ref(&self) -> &binrw::NullString {
        &self.0
    }
}

impl binrw::BinRead for BinrwNullString {
    type Args<'a> = ();

    fn read_options<R: Read + io::Seek>(
        reader: &mut R,
        endian: binrw::Endian,
        args: Self::Args<'_>,
    ) -> binrw::BinResult<Self> {
        Ok(BinrwNullString(binrw::NullString::read_options(
            reader, endian, args,
        )?))
    }
}

impl binrw::BinWrite for BinrwNullString {
    type Args<'a> = ();

    fn write_options<W: Write + io::Seek>(
        &self,
        writer: &mut W,
        endian: binrw::Endian,
        args: Self::Args<'_>,
    ) -> binrw::BinResult<()> {
        self.0.write_options(writer, endian, args)?;
        Ok(())
    }
}
