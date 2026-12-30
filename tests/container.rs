mod common;
use common::*;
use re_sound::container::*;
use std::cell::Cell;
use std::io::{self, Cursor, Read, Seek, SeekFrom};
struct Guard<'a> {
    data: Cursor<Vec<u8>>,
    forbidden: u64,
    guard: &'a Cell<bool>,
}
impl Read for Guard<'_> {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        if self.guard.get() && self.data.position() + b.len() as u64 > self.forbidden {
            return Err(io::Error::other("HIRC read"));
        }
        self.data.read(b)
    }
}
impl Seek for Guard<'_> {
    fn seek(&mut self, p: SeekFrom) -> io::Result<u64> {
        self.data.seek(p)
    }
}
#[test]
fn padded_data_is_addressable_without_reading_hirc() {
    for e in [Endian::Little, Endian::Big] {
        let mut b = bank(e, 145, Some(b"old"), &[]);
        chunk(&mut b, e, b"HIRC", &[255; 11]);
        let guard = Cell::new(true);
        let mut bank = Bank::open(Guard {
            forbidden: b.len() as u64 - 11,
            data: Cursor::new(b.clone()),
            guard: &guard,
        })
        .unwrap();
        let mut data = vec![];
        bank.read_media(7).unwrap().read_to_end(&mut data).unwrap();
        assert_eq!(data, b"old");
        bank.replace_media(7, vec![42; 33].into()).unwrap();
        bank.add_media(9, vec![1; 13].into()).unwrap();
        guard.set(false); // save must copy the opaque range
        let mut out = vec![];
        bank.save(&mut out).unwrap();
        assert!(out.ends_with(&b[b.len() - 19..]));
        let mut next = Bank::open(Cursor::new(out)).unwrap();
        assert!(next.objects().is_err());
        let m = next.media().unwrap();
        assert_eq!(m[0].offset % 16, 0);
        assert_eq!(m[1].offset - m[0].offset, 48);
        let mut data = vec![];
        next.read_media(7).unwrap().read_to_end(&mut data).unwrap();
        assert_eq!(data, [42; 33]);
    }
}
#[test]
fn later_damage_is_local_and_new_indices_are_read_only() {
    let mut b = bank(Endian::Little, 176, Some(b"abc"), &[]);
    let mut original = Bank::open(Cursor::new(b.clone())).unwrap();
    assert_eq!(original.media().unwrap()[0].expected_bytes, Some(777));
    assert!(original.remove_media(7).is_err());
    let mut out = vec![];
    original.save(&mut out).unwrap();
    assert_eq!(out, b);
    b.extend(b"tail");
    let mut broken = Bank::open(Cursor::new(b)).unwrap();
    assert_eq!(broken.media().unwrap().len(), 1);
    assert!(broken.save(&mut vec![]).is_err());
}
#[test]
fn package_tables_relocate_together() {
    for e in [Endian::Little, Endian::Big] {
        let mut p = Package::open(Cursor::new(package(e))).unwrap();
        p.set_languages(&[(0, "en".to_string())].into()).unwrap();
        let keys = [
            Key {
                table: Table::Bank,
                id: 3,
                language: 0,
            },
            Key::media(7, 0),
            Key {
                table: Table::External,
                id: 1 << 40,
                language: 0,
            },
        ];
        for (i, key) in keys.iter().enumerate() {
            p.add(*key, 16, vec![i as u8; 21].into()).unwrap();
        }
        let mut out = vec![];
        p.pack(&mut out).unwrap();
        let mut p = Package::open(Cursor::new(out)).unwrap();
        assert_eq!(p.languages().unwrap()[&0], "en");
        p.replace_media(7, 0, vec![9; 1000].into()).unwrap();
        let mut out = vec![];
        p.save(&mut out).unwrap();
        let mut index = vec![];
        p.write_index(&mut index).unwrap();
        assert!(out.starts_with(&index));
        assert_eq!(index.len() % 4, 0);
        let mut p = Package::open(Cursor::new(out)).unwrap();
        for (i, key) in keys.iter().enumerate() {
            let mut bytes = vec![];
            p.read(*key).unwrap().read_to_end(&mut bytes).unwrap();
            assert_eq!(
                bytes,
                if i == 1 {
                    vec![9; 1000]
                } else {
                    vec![i as u8; 21]
                }
            );
        }
    }
}
#[test]
fn failed_saves_never_publish_or_replace() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("source");
    assert!(
        save_new(&path, |f| {
            use std::io::Write;
            f.write_all(b"half")?;
            Err(io::Error::other("fail"))
        })
        .is_err()
    );
    assert_eq!(dir.path().read_dir().unwrap().count(), 0);
    std::fs::write(&path, b"original").unwrap();
    assert!(save_new(&path, |_| Ok(())).is_err());
    assert_eq!(std::fs::read(path).unwrap(), b"original")
}

#[test]
fn bad_didx_rows_do_not_hide_good_audio_or_get_repaired_by_accident() {
    let mut raw = bank(Endian::Little, 145, None, &[]);
    let rows = [7u32, 0, 3, 8, 0, 2, 8, 1, 2, 9, 999, 1]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect::<Vec<_>>();
    chunk(&mut raw, Endian::Little, b"DIDX", &rows);
    chunk(&mut raw, Endian::Little, b"DATA", b"abc");
    raw.extend([0; 5]);
    let mut b = Bank::open(Cursor::new(raw)).unwrap();
    assert_eq!(b.media().unwrap().len(), 1);
    assert_eq!(b.media_problems().count(), 2);
    assert!(b.read_media(8).is_err());
    assert!(b.read_media(9).is_err());
    b.replace_media(7, vec![1; 21].into()).unwrap();
    let mut out = vec![];
    b.save(&mut out).unwrap();
    assert!(out.ends_with(&[0; 5]));
    let mut next = Bank::open(Cursor::new(out)).unwrap();
    assert_eq!(&next.section(b"DIDX").unwrap()[12..], &rows[12..]);
    assert!(next.section(b"DATA").unwrap().starts_with(b"abc"));
    let mut payload = vec![];
    next.read_media(7)
        .unwrap()
        .read_to_end(&mut payload)
        .unwrap();
    assert_eq!(payload, [1; 21]);
    assert_eq!(next.media_problems().count(), 2);
    assert!(next.replace_media(7, vec![1; 1024].into()).is_err());
    let mut saved = vec![];
    next.save(&mut saved).unwrap();
    assert_eq!(
        Bank::open(Cursor::new(saved)).unwrap().media().unwrap()[0].len,
        21
    );
}
