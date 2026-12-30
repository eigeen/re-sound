use super::*;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub enum Table {
    Bank,
    Media,
    External,
}
impl Table {
    fn width(self) -> u64 {
        if self == Self::External { 24 } else { 20 }
    }
}
const TABLES: [Table; 3] = [Table::Bank, Table::Media, Table::External];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct Key {
    pub table: Table,
    pub id: u64,
    pub language: u32,
}
impl Key {
    pub fn media(id: u32, language: u32) -> Self {
        Self {
            table: Table::Media,
            id: id.into(),
            language,
        }
    }
}
#[derive(Debug, Clone, Copy)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct PackageEntry {
    pub key: Key,
    pub block: u32,
    pub offset: u64,
    pub len: u32,
}
#[derive(Debug, Clone)]
struct Row {
    entry: PackageEntry,
    data: Payload,
}

pub struct Package<R> {
    reader: R,
    size: u64,
    start: u64,
    pub endian: Endian,
    version: u32,
    sizes: [u32; 4],
    languages: Option<Vec<u8>>,
    tables: BTreeMap<Table, Vec<Row>>,
    dirty: bool,
}
impl<R: Read + Seek> Package<R> {
    pub fn open(mut reader: R) -> Result<Self> {
        let size = reader.seek(SeekFrom::End(0))?;
        reader.rewind()?;
        if array::<4>(&mut reader)? != *b"AKPK" {
            return Err(invalid("missing AKPK"));
        }
        let len = array(&mut reader)?;
        let version = array(&mut reader)?;
        let mut sizes = [0; 4];
        let raw = [
            array(&mut reader)?,
            array(&mut reader)?,
            array(&mut reader)?,
            array(&mut reader)?,
        ];
        let endian = [Endian::Little, Endian::Big]
            .into_iter()
            .find(|&e| {
                let sum = 20 + raw.iter().map(|b| e.word(*b) as u64).sum::<u64>();
                sum == e.word(len) as u64 && 8 + sum <= size
            })
            .ok_or_else(|| invalid("invalid AKPK table lengths at 0x4"))?;
        for (n, b) in sizes.iter_mut().zip(raw) {
            *n = endian.word(b)
        }
        let start = 8 + endian.word(len) as u64;
        Ok(Self {
            reader,
            size,
            start,
            endian,
            version: endian.word(version),
            sizes,
            languages: None,
            tables: BTreeMap::new(),
            dirty: false,
        })
    }
    pub fn header_only(&self) -> bool {
        self.start == self.size
    }
    pub fn dirty(&self) -> bool {
        self.dirty
    }
    pub fn version(&self) -> u32 {
        self.version
    }
    fn language_bytes(&mut self) -> Result<Vec<u8>> {
        if let Some(b) = &self.languages {
            return Ok(b.clone());
        }
        range(&mut self.reader, 28, self.sizes[0])
    }
    pub fn languages(&mut self) -> Result<BTreeMap<u32, String>> {
        let bytes = self.language_bytes()?;
        let mut out = BTreeMap::new();
        if bytes.is_empty() {
            return Ok(out);
        }
        let mut r = &bytes[..];
        let e = self.endian;
        let count = e.read(&mut r)?;
        if count as usize > r.len() / 8 {
            return Err(invalid("bad language count"));
        }
        for _ in 0..count {
            let offset = e.read(&mut r)? as usize;
            let id = e.read(&mut r)?;
            let mut name = vec![];
            let mut data = bytes
                .get(offset..)
                .ok_or_else(|| invalid("bad language offset"))?;
            loop {
                let b = array(&mut data)?;
                let v = match e {
                    Endian::Little => u16::from_le_bytes(b),
                    Endian::Big => u16::from_be_bytes(b),
                };
                if v == 0 {
                    break;
                }
                name.push(v)
            }
            let text = String::from_utf16(&name).map_err(|_| invalid("invalid UTF-16 language"))?;
            if out.insert(id, text).is_some() {
                return Err(invalid("duplicate language"));
            }
        }
        Ok(out)
    }
    pub fn set_languages(&mut self, items: &BTreeMap<u32, String>) -> Result<()> {
        let mut b = vec![];
        let mut names = vec![];
        self.endian.put(&mut b, narrow(items.len() as u64)?)?;
        for (id, name) in items {
            if name.contains('\0') {
                return Err(invalid("NUL in language"));
            }
            self.endian.put(
                &mut b,
                narrow(4 + items.len() as u64 * 8 + names.len() as u64)?,
            )?;
            self.endian.put(&mut b, *id)?;
            for v in name.encode_utf16().chain([0]) {
                names.extend(match self.endian {
                    Endian::Little => v.to_le_bytes(),
                    Endian::Big => v.to_be_bytes(),
                });
            }
        }
        b.extend(names);
        b.resize(b.len().next_multiple_of(4), 0);
        self.languages = Some(b);
        self.dirty = true;
        Ok(())
    }
    fn load(&mut self, table: Table) -> Result<()> {
        if self.tables.contains_key(&table) {
            return Ok(());
        }
        let i = table as usize + 1;
        let start = 28 + self.sizes[..i].iter().map(|n| *n as u64).sum::<u64>();
        let mut rows = vec![];
        let e = self.endian;
        if self.sizes[i] != 0 {
            let r = &mut self.reader;
            at(r, start)?;
            let n = e.read(r)?;
            if 4 + n as u64 * table.width() != self.sizes[i] as u64 {
                return Err(invalid(format!("invalid {table:?} table at {start:#x}")));
            }
            for _ in 0..n {
                let id = if table == Table::External {
                    let b = array(r)?;
                    match e {
                        Endian::Little => u64::from_le_bytes(b),
                        Endian::Big => u64::from_be_bytes(b),
                    }
                } else {
                    e.read(r)? as u64
                };
                let block = e.read(r)?;
                let len = e.read(r)?;
                let offset = e.read(r)? as u64 * block as u64;
                let language = e.read(r)?;
                if block == 0
                    || offset < self.start
                    || (self.size != self.start && offset + len as u64 > self.size)
                {
                    return Err(invalid(format!(
                        "{table:?} {id} invalid range at {offset:#x}"
                    )));
                }
                let key = Key {
                    table,
                    id,
                    language,
                };
                rows.push(Row {
                    entry: PackageEntry {
                        key,
                        block,
                        offset,
                        len,
                    },
                    data: Payload::original(offset, len),
                });
            }
        }
        self.tables.insert(table, rows);
        Ok(())
    }
    pub fn entries(&mut self, table: Table) -> Result<Vec<PackageEntry>> {
        self.load(table)?;
        Ok(self.tables[&table].iter().map(|r| r.entry).collect())
    }
    pub fn media(&mut self) -> Result<Vec<PackageEntry>> {
        self.entries(Table::Media)
    }
    fn locate(&mut self, key: Key) -> Result<usize> {
        self.load(key.table)?;
        let mut rows = self.tables[&key.table]
            .iter()
            .enumerate()
            .filter(|(_, r)| r.entry.key == key);
        let (i, _) = rows
            .next()
            .ok_or_else(|| invalid(format!("missing {key:?}")))?;
        if rows.next().is_some() {
            return Err(invalid(format!("ambiguous {key:?}")));
        }
        Ok(i)
    }
    pub fn read(&mut self, key: Key) -> Result<Box<dyn Read + '_>> {
        let i = self.locate(key)?;
        let row = &self.tables[&key.table][i];
        if self.header_only() && row.data.media.is_none() {
            return Err(invalid("index has no payloads"));
        }
        row.data.reader(&mut self.reader)
    }
    pub fn read_media(&mut self, id: u32, language: u32) -> Result<Box<dyn Read + '_>> {
        self.read(Key::media(id, language))
    }
    pub fn replace(&mut self, key: Key, m: Media) -> Result<()> {
        let i = self.locate(key)?;
        let row = &mut self.tables.get_mut(&key.table).unwrap()[i];
        row.data.replace(m)?;
        row.entry.len = row.data.len;
        self.dirty = true;
        Ok(())
    }
    pub fn replace_media(&mut self, id: u32, language: u32, m: Media) -> Result<Change> {
        let key = Key::media(id, language);
        let i = self.locate(key)?;
        let old_len = self.tables[&key.table][i].entry.len;
        self.replace(key, m)?;
        Ok(Change {
            id,
            old_len,
            new_len: self.tables[&key.table][i].entry.len,
        })
    }
    pub fn add(&mut self, key: Key, block: u32, m: Media) -> Result<()> {
        if block == 0 || key.table != Table::External && key.id > u32::MAX as u64 {
            return Err(invalid("invalid block or ID"));
        }
        self.load(key.table)?;
        let rows = self.tables.get_mut(&key.table).unwrap();
        if rows.iter().any(|r| r.entry.key == key) {
            return Err(invalid("duplicate package key"));
        }
        let mut data = Payload::original(0, 0);
        data.replace(m)?;
        rows.push(Row {
            entry: PackageEntry {
                key,
                block,
                offset: 0,
                len: data.len,
            },
            data,
        });
        rows.sort_by_key(|r| r.entry.key);
        self.dirty = true;
        Ok(())
    }
    pub fn add_media(&mut self, id: u32, language: u32, m: Media) -> Result<()> {
        let block = self.media()?.first().map_or(1, |e| e.block);
        self.add(Key::media(id, language), block, m)
    }
    pub fn remove_media(&mut self, id: u32, language: u32) -> Result<()> {
        self.remove(Key::media(id, language))
    }
    pub fn remove(&mut self, key: Key) -> Result<()> {
        let i = self.locate(key)?;
        self.tables.get_mut(&key.table).unwrap().remove(i);
        self.dirty = true;
        Ok(())
    }
    pub fn save(&mut self, w: &mut impl Write) -> Result<()> {
        self.write(w, self.header_only())
    }
    pub fn write_index(&mut self, w: &mut impl Write) -> Result<()> {
        self.write(w, true)
    }
    pub fn pack(&mut self, w: &mut impl Write) -> Result<()> {
        self.write(w, false)
    }
    fn write(&mut self, w: &mut impl Write, index: bool) -> Result<()> {
        if !self.dirty {
            if !index && self.header_only() {
                return Err(invalid("missing package payloads"));
            }
            self.reader.rewind()?;
            return copy(
                &mut self.reader,
                w,
                if index { self.start } else { self.size },
            );
        }
        let lang = self.language_bytes()?;
        let mut sizes = self.sizes;
        sizes[0] = narrow(lang.len() as u64)?;
        for table in TABLES {
            self.load(table)?;
            let rows = &self.tables[&table];
            let i = table as usize + 1;
            if !rows.is_empty() || sizes[i] != 0 {
                sizes[i] = narrow(4 + table.width() * rows.len() as u64)?;
            }
            if !index && self.header_only() && rows.iter().any(|r| r.data.media.is_none()) {
                return Err(invalid("missing index payload"));
            }
        }
        let start = 28 + sizes.iter().map(|s| *s as u64).sum::<u64>();
        let e = self.endian;
        w.write_all(b"AKPK")?;
        e.put(w, narrow(start - 8)?)?;
        e.put(w, self.version)?;
        for n in sizes {
            e.put(w, n)?
        }
        w.write_all(&lang)?;
        let mut pos = start;
        let mut order = vec![];
        for table in TABLES {
            if sizes[table as usize + 1] == 0 {
                continue;
            }
            let rows = &self.tables[&table];
            e.put(w, rows.len() as u32)?;
            for row in rows {
                let entry = row.entry;
                let id = entry.key.id;
                if table == Table::External {
                    w.write_all(&match e {
                        Endian::Little => id.to_le_bytes(),
                        Endian::Big => id.to_be_bytes(),
                    })?
                } else {
                    e.put(w, id as u32)?
                }
                let block = entry.block as u64;
                let units = narrow(pos.div_ceil(block))?;
                let offset = units as u64 * block;
                for n in [entry.block, entry.len, units, entry.key.language] {
                    e.put(w, n)?
                }
                order.push((offset - pos, &row.data));
                pos = offset + entry.len as u64;
            }
        }
        if !index {
            for (padding, data) in order {
                copy(&mut io::repeat(0), w, padding)?;
                data.write(&mut self.reader, w)?;
            }
        }
        Ok(())
    }
}
