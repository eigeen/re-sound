use super::*;

#[derive(Debug, Clone, Copy)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct Chunk {
    pub tag: [u8; 4],
    pub offset: u64,
    pub len: u32,
}
#[derive(Debug, Clone, Copy)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct Header {
    pub version: u32,
    pub id: u32,
    pub alignment: u32,
    pub feedback: bool,
    pub endian: Endian,
    pub unknown_version: bool,
}
#[derive(Debug, Clone)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct BankMedia {
    pub id: u32,
    pub len: u32,
    pub expected_bytes: Option<u32>,
    pub offset: u64,
}
#[derive(Debug, Clone, Copy)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct ObjectInfo {
    pub index: usize,
    pub kind: u8,
    pub id: u32,
    pub offset: u64,
    pub len: u32,
}

#[derive(Clone)]
struct Entry {
    id: u32,
    expected: Option<u32>,
    data: Payload,
}
pub struct Bank<R> {
    reader: R,
    size: u64,
    pub endian: Endian,
    chunks: Vec<Chunk>,
    problem: Option<String>,
    padding: usize,
    media: Option<Vec<Entry>>,
    media_dirty: bool,
    media_errors: std::collections::BTreeMap<u32, String>,
    preserve_data: bool,
    inferred: Option<u32>,
    objects: Option<Vec<ObjectInfo>>,
    changes: std::collections::BTreeMap<usize, Vec<u8>>,
    sections: std::collections::HashMap<[u8; 4], Vec<u8>>,
}
impl<R: Read + Seek> Bank<R> {
    pub fn open(mut reader: R) -> Result<Self> {
        let size = reader.seek(SeekFrom::End(0))?;
        reader.rewind()?;
        if array::<4>(&mut reader)? != *b"BKHD" {
            return Err(invalid("missing BKHD"));
        }
        let endian = Endian::detect(array(&mut reader)?, size);
        let mut chunks = vec![];
        let mut pos = 0;
        let mut problem = None;
        let mut padding = 0;
        while pos < size {
            at(&mut reader, pos)?;
            if size - pos < 8 {
                let mut tail = [0; 7];
                padding = (size - pos) as usize;
                reader.read_exact(&mut tail[..padding])?;
                if tail != [0; 7] {
                    problem = Some(format!("cannot save: truncated section header at {pos:#x}"));
                }
                break;
            }
            let tag = array(&mut reader)?;
            let len = endian.read(&mut reader)?;
            if size - pos - 8 < u64::from(len) {
                problem = Some(format!(
                    "cannot save: truncated {} at {pos:#x}",
                    String::from_utf8_lossy(&tag)
                ));
                break;
            }
            chunks.push(Chunk {
                tag,
                offset: pos + 8,
                len,
            });
            pos += 8 + len as u64;
        }
        Ok(Self {
            reader,
            size,
            endian,
            chunks,
            problem,
            padding,
            media: None,
            media_dirty: false,
            media_errors: Default::default(),
            preserve_data: false,
            inferred: None,
            objects: None,
            changes: Default::default(),
            sections: Default::default(),
        })
    }
    pub fn chunks(&self) -> &[Chunk] {
        &self.chunks
    }
    pub fn problem(&self) -> Option<&str> {
        self.problem.as_deref()
    }
    pub fn dirty(&self) -> bool {
        self.media_dirty || !self.changes.is_empty() || !self.sections.is_empty()
    }
    pub fn has(&self, tag: &[u8; 4]) -> bool {
        self.chunks.iter().any(|c| &c.tag == tag)
    }
    fn chunk(&self, tag: &[u8; 4]) -> Result<Chunk> {
        let mut found = self.chunks.iter().filter(|c| &c.tag == tag);
        let c = found
            .next()
            .ok_or_else(|| invalid(format!("missing {}", String::from_utf8_lossy(tag))))?;
        if found.next().is_some() {
            return Err(invalid(format!(
                "duplicate {}",
                String::from_utf8_lossy(tag)
            )));
        }
        Ok(*c)
    }
    pub fn section(&mut self, tag: &[u8; 4]) -> Result<Vec<u8>> {
        if let Some(bytes) = self.sections.get(tag) {
            return Ok(bytes.clone());
        }
        let c = self.chunk(tag)?;
        range(&mut self.reader, c.offset, c.len)
    }
    pub fn set_section(&mut self, tag: [u8; 4], data: Vec<u8>) -> Result<()> {
        if matches!(&tag, b"BKHD" | b"DATA" | b"DIDX" | b"HIRC") {
            return Err(invalid("use the corresponding indexed API"));
        }
        self.chunk(&tag)?;
        narrow(data.len() as u64)?;
        self.sections.insert(tag, data);
        Ok(())
    }
    pub fn basic(&mut self) -> Result<Header> {
        let c = self.chunk(b"BKHD")?;
        if c.len < 8 {
            return Err(invalid("short BKHD at 0x8"));
        }
        at(&mut self.reader, c.offset)?;
        let version = self.endian.read(&mut self.reader)?;
        if version == 0 || version > 0xffff {
            return Err(invalid("unsupported encrypted bank"));
        }
        let id = self.endian.read(&mut self.reader)?;
        let flags = if c.len >= 16 {
            at(&mut self.reader, c.offset + 12)?;
            self.endian.read(&mut self.reader)?
        } else {
            0
        };
        let alignment = if version > 134 { flags & 65535 } else { 0 };
        if alignment != 0 && !alignment.is_power_of_two() {
            return Err(invalid("invalid BKHD alignment"));
        }
        Ok(Header {
            version,
            id,
            endian: self.endian,
            alignment,
            feedback: version <= 126 && flags & 1 == 1,
            unknown_version: !(112..=176).contains(&version),
        })
    }
    pub fn header(&mut self) -> Result<Header> {
        let mut h = self.basic()?;
        if h.alignment == 0 {
            self.entries()?;
            h.alignment = self.inferred.unwrap_or(16);
        }
        Ok(h)
    }

    fn entries(&mut self) -> Result<&mut Vec<Entry>> {
        if self.media.is_none() {
            let version = self.basic()?.version;
            let mut entries = vec![];
            let mut seen = std::collections::HashSet::new();
            if self.has(b"DIDX") || self.has(b"DATA") {
                let idx = self.chunk(b"DIDX")?;
                let data = self.chunk(b"DATA")?;
                let width = if version >= 173 { 16 } else { 12 };
                if idx.len % width != 0 {
                    return Err(invalid(format!("invalid DIDX length at {:#x}", idx.offset)));
                }
                at(&mut self.reader, idx.offset)?;
                for _ in 0..idx.len / width {
                    let id = self.endian.read(&mut self.reader)?;
                    let off = self.endian.read(&mut self.reader)?;
                    let len = self.endian.read(&mut self.reader)?;
                    let expected = if width == 16 {
                        Some(self.endian.read(&mut self.reader)?)
                    } else {
                        None
                    };
                    if off > data.len || len > data.len - off {
                        self.media_errors
                            .insert(id, format!("DIDX {id} outside DATA at {off:#x}"));
                        self.preserve_data = true;
                    }
                    if !seen.insert(id) {
                        self.preserve_data = true;
                        self.media_errors
                            .entry(id)
                            .or_insert_with(|| format!("ambiguous media {id} in DIDX"));
                    }
                    entries.push(Entry {
                        id,
                        expected,
                        data: Payload::original(data.offset + off as u64, len),
                    });
                }
            }
            if !entries.is_empty() {
                let start = self.chunk(b"DATA")?.offset;
                let common = entries
                    .iter()
                    .filter(|e| !self.media_errors.contains_key(&e.id))
                    .fold(start, |v, e| v | e.data.offset);
                self.inferred = Some(1 << common.trailing_zeros().min(12));
            }
            self.media = Some(entries)
        }
        Ok(self.media.as_mut().unwrap())
    }
    /// Invalid or ambiguous entries are excluded. Inspect media_problems for details.
    pub fn media(&mut self) -> Result<Vec<BankMedia>> {
        self.entries()?;
        Ok(self
            .media
            .as_ref()
            .unwrap()
            .iter()
            .filter(|e| !self.media_errors.contains_key(&e.id))
            .map(|e| BankMedia {
                id: e.id,
                len: e.data.len,
                offset: e.data.offset,
                expected_bytes: e.expected,
            })
            .collect())
    }
    /// Per-ID problems found during the most recent index scan.
    pub fn media_problems(&self) -> impl Iterator<Item = &str> {
        self.media_errors.values().map(String::as_str)
    }
    fn find(&mut self, id: u32) -> Result<usize> {
        self.entries()?;
        if let Some(err) = self.media_errors.get(&id) {
            return Err(invalid(err.clone()));
        }
        self.entries()?
            .iter()
            .position(|e| e.id == id)
            .ok_or_else(|| invalid(format!("missing media {id}")))
    }
    pub fn read_media(&mut self, id: u32) -> Result<Box<dyn Read + '_>> {
        let i = self.find(id)?;
        self.media.as_ref().unwrap()[i]
            .data
            .reader(&mut self.reader)
    }
    pub fn is_prefetch(&mut self, id: u32) -> Result<bool> {
        let i = self.find(id)?;
        let data = &self.media.as_ref().unwrap()[i].data;
        if data.len < 8 {
            return Ok(false);
        }
        let b = array::<8>(&mut data.reader(&mut self.reader)?)?;
        let size = b[4..].try_into().unwrap();
        let n = match &b[..4] {
            b"RIFF" => u32::from_le_bytes(size),
            b"RIFX" => u32::from_be_bytes(size),
            _ => return Ok(false),
        };
        Ok(u64::from(n) + 8 > data.len as u64)
    }
    pub fn check_media_edit(&mut self) -> Result<()> {
        if self.basic()?.version >= 173 {
            return Err(invalid("DIDX uExpectedBytes editing unsupported for v173+"));
        }
        self.entries()?;
        Ok(())
    }
    fn media_layout(
        &mut self,
        alignment: u64,
        change: Option<(usize, u32)>,
    ) -> Result<(Vec<u32>, u32)> {
        // An invalid range may still point at meaningful bytes. Keep the original
        // DATA intact, and append only new payloads without legitimizing a bad range.
        let original = if self.preserve_data {
            Some(self.chunk(b"DATA")?)
        } else {
            None
        };
        let mut pos = original.map_or(0, |c| u64::from(c.len));
        let mut first_invalid_end = u64::MAX;
        let mut offsets = vec![];
        for (i, e) in self.entries()?.iter().enumerate() {
            let replacement = change.filter(|(index, _)| *index == i).map(|(_, len)| len);
            if let Some(c) = original
                && e.data.media.is_none()
                && replacement.is_none()
            {
                let off = e.data.offset - c.offset;
                let end = off + u64::from(e.data.len);
                if end > u64::from(c.len) {
                    first_invalid_end = first_invalid_end.min(end);
                }
                offsets.push(narrow(off)?);
                continue;
            }
            pos = pos.next_multiple_of(alignment);
            offsets.push(narrow(pos)?);
            pos += u64::from(replacement.unwrap_or(e.data.len));
        }
        if pos >= first_invalid_end {
            return Err(invalid("replacement would overlap an invalid DIDX range"));
        }
        Ok((offsets, narrow(pos)?))
    }
    pub(crate) fn check_replacement(&mut self, id: u32, len: u32) -> Result<usize> {
        self.check_media_edit()?;
        let i = self.find(id)?;
        if self.preserve_data {
            let alignment = self.header()?.alignment;
            self.media_layout(alignment.into(), Some((i, len)))?;
        }
        Ok(i)
    }
    pub fn replace_media(&mut self, id: u32, m: Media) -> Result<Change> {
        let i = self.check_replacement(id, m.size()?)?;
        let data = &mut self.entries()?[i].data;
        let old_len = data.len;
        data.replace(m)?;
        let new_len = data.len;
        self.media_dirty = true;
        Ok(Change {
            id,
            old_len,
            new_len,
        })
    }
    pub fn add_media(&mut self, id: u32, m: Media) -> Result<()> {
        self.check_media_edit()?;
        let entries = self.entries()?;
        if entries.iter().any(|e| e.id == id) {
            return Err(invalid("duplicate media"));
        }
        let mut data = Payload::original(0, 0);
        data.replace(m)?;
        entries.push(Entry {
            id,
            data,
            expected: None,
        });
        self.media_dirty = true;
        Ok(())
    }
    pub fn remove_media(&mut self, id: u32) -> Result<()> {
        self.check_media_edit()?;
        let i = self.find(id)?;
        self.entries()?.remove(i);
        self.media_dirty = true;
        Ok(())
    }

    pub fn objects(&mut self) -> Result<&[ObjectInfo]> {
        if self.objects.is_none() {
            let mut objects = vec![];
            if self.has(b"HIRC") {
                let c = self.chunk(b"HIRC")?;
                if c.len < 4 {
                    return Err(invalid(format!("short HIRC at {:#x}", c.offset)));
                }
                let end = c.offset + c.len as u64;
                let mut pos = c.offset + 4;
                at(&mut self.reader, c.offset)?;
                let count = self.endian.read(&mut self.reader)?;
                for index in 0..count as usize {
                    if end - pos < 9 {
                        return Err(invalid(format!("short HIRC[{index}] at {pos:#x}")));
                    }
                    let kind = array::<1>(&mut self.reader)?[0];
                    let len = self.endian.read(&mut self.reader)?;
                    let id = self.endian.read(&mut self.reader)?;
                    if len < 4 || len as u64 > end - pos - 5 {
                        return Err(invalid(format!(
                            "HIRC[{index}] id {id} invalid length at {pos:#x}"
                        )));
                    }
                    objects.push(ObjectInfo {
                        kind,
                        index,
                        id,
                        len,
                        offset: pos + 5,
                    });
                    pos += 5 + len as u64;
                    self.reader.seek_relative(i64::from(len - 4))?;
                }
            }
            self.objects = Some(objects);
        }
        Ok(self.objects.as_deref().unwrap())
    }
    fn object(&mut self, index: usize) -> Result<ObjectInfo> {
        self.objects()?
            .get(index)
            .copied()
            .ok_or_else(|| invalid("object index out of bounds"))
    }
    pub fn object_bytes(&mut self, index: usize) -> Result<Vec<u8>> {
        if let Some(b) = self.changes.get(&index) {
            return Ok(b.clone());
        }
        let o = self.object(index)?;
        range(&mut self.reader, o.offset, o.len)
    }
    pub fn set_object_bytes(&mut self, index: usize, bytes: Vec<u8>) -> Result<()> {
        let o = self.object(index)?;
        narrow(bytes.len() as u64)?;
        if !bytes.starts_with(&self.endian.bytes(o.id)) {
            return Err(invalid("object ID changed"));
        }
        self.changes.insert(index, bytes);
        Ok(())
    }
}
impl<R: Read + Seek> Bank<R> {
    /// Stream a complete bank to a separate destination. HIRC is copied as one range
    /// unless the caller explicitly registered object edits.
    pub fn save(&mut self, w: &mut impl Write) -> Result<()> {
        if let Some(p) = &self.problem {
            return Err(invalid(p.clone()));
        }
        if !self.dirty() {
            self.reader.rewind()?;
            return copy(&mut self.reader, w, self.size);
        }
        let mut chunks = self.chunks.clone();
        let mut offsets = vec![];
        let mut header = None;
        let mut alignment = 1;
        if self.media_dirty {
            alignment = self.header()?.alignment as u64;
            if !self.has(b"DIDX") {
                chunks.splice(
                    1..1,
                    [*b"DIDX", *b"DATA"].map(|tag| Chunk {
                        tag,
                        offset: 0,
                        len: 0,
                    }),
                );
            }
            let (planned, data_len) = self.media_layout(alignment, None)?;
            offsets = planned;
            for c in &mut chunks {
                match &c.tag {
                    b"DIDX" => c.len = narrow(offsets.len() as u64 * 12)?,
                    b"DATA" => c.len = data_len,
                    _ => {}
                }
            }
        }
        for c in &mut chunks {
            if let Some(data) = self.sections.get(&c.tag) {
                c.len = narrow(data.len() as u64)?
            }
            if c.tag == *b"HIRC" && !self.changes.is_empty() {
                let objects = self.objects.as_ref().unwrap();
                let mut len = c.len as u64;
                for (&i, b) in &self.changes {
                    len = len - objects[i].len as u64 + b.len() as u64;
                }
                c.len = narrow(len)?;
            }
        }
        if let Some(idx) = chunks.iter().position(|c| c.tag == *b"DATA") {
            let start = chunks[..idx].iter().map(|c| 8 + c.len as u64).sum::<u64>() + 8;
            if self.media_dirty || start != chunks[idx].offset {
                let h = self.header()?;
                if !self.media_dirty {
                    alignment = h.alignment as u64
                }
                if !start.is_multiple_of(alignment) {
                    let mut b = self.section(b"BKHD")?;
                    let base = match h.version {
                        ..=76 => 16,
                        77..=141 => 20,
                        _ => 40,
                    };
                    if b.get(base..)
                        .is_some_and(|tail| tail.iter().all(|&x| x == 0))
                    {
                        b.truncate(base)
                    }
                    let pos = start - chunks[0].len as u64 + b.len() as u64;
                    b.resize(
                        b.len() + (pos.next_multiple_of(alignment) - pos) as usize,
                        0,
                    );
                    chunks[0].len = narrow(b.len() as u64)?;
                    header = Some(b);
                }
            }
        }
        for c in chunks {
            w.write_all(&c.tag)?;
            self.endian.put(w, c.len)?;
            if let Some(bytes) = self.sections.get(&c.tag) {
                w.write_all(bytes)?;
                continue;
            }
            match &c.tag {
                b"BKHD" if header.is_some() => w.write_all(header.as_ref().unwrap())?,
                b"DIDX" if self.media_dirty => {
                    for (entry, off) in self.media.as_ref().unwrap().iter().zip(&offsets) {
                        for v in [entry.id, *off, entry.data.len] {
                            self.endian.put(w, v)?
                        }
                    }
                }
                b"DATA" if self.media_dirty => {
                    let mut pos = 0;
                    if self.preserve_data {
                        let original = self.chunk(b"DATA")?;
                        at(&mut self.reader, original.offset)?;
                        copy(&mut self.reader, w, original.len.into())?;
                        pos = original.len;
                    }
                    for (entry, off) in self.media.as_ref().unwrap().iter().zip(&offsets) {
                        if self.preserve_data && entry.data.media.is_none() {
                            continue;
                        }
                        copy(&mut io::repeat(0), w, (off - pos) as u64)?;
                        entry.data.write(&mut self.reader, w)?;
                        pos = off + entry.data.len;
                    }
                }
                b"HIRC" if !self.changes.is_empty() => {
                    let end = c.offset + self.chunk(b"HIRC")?.len as u64;
                    let mut pos = c.offset;
                    for (&i, data) in &self.changes {
                        let o = self.objects.as_ref().unwrap()[i];
                        at(&mut self.reader, pos)?;
                        copy(&mut self.reader, w, o.offset - 4 - pos)?;
                        self.endian.put(w, data.len() as u32)?;
                        w.write_all(data)?;
                        pos = o.offset + o.len as u64;
                    }
                    at(&mut self.reader, pos)?;
                    copy(&mut self.reader, w, end - pos)?;
                }
                _ => {
                    at(&mut self.reader, c.offset)?;
                    copy(&mut self.reader, w, c.len as u64)?;
                }
            }
        }
        w.write_all(&[0; 7][..self.padding])
    }
}
