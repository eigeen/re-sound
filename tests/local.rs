//! Opt in with RE_SOUND_SAMPLES. Never write into the input directory.
use re_sound::{
    bnk::{BnkDeep, BnkRaw, Edit, WemData},
    pck::*,
};
use std::{
    env,
    fs::{self, File},
    io::{self, BufReader, Cursor, Read, Seek, Write},
    path::Path,
};

fn check_bank(path: &Path) {
    let original = fs::read(path).unwrap();
    let mut b = BnkRaw::read_from(&mut Cursor::new(&original)).unwrap();
    b.validate().unwrap();
    let mut out = Cursor::new(vec![]);
    b.write_to(&mut out).unwrap();
    assert!(out.into_inner() == original);
    let mut out = Cursor::new(vec![]);
    BnkDeep::parse_from_raw(&b)
        .unwrap()
        .write_to(&mut out)
        .unwrap();
    assert!(out.into_inner() == original);
    print!(" v{} raw+deep", b.parse_bkhd().unwrap().version);
    if b.sections.iter().any(|s| s.magic == *b"HIRC") {
        let objects = b.objects().unwrap();
        if let Some(o) = objects.iter().find(|o| o.duration_ms.is_some()) {
            b.edit_object(o.id, Edit::DurationMs(1234.5)).unwrap();
            assert_eq!(
                b.objects()
                    .unwrap()
                    .iter()
                    .find(|x| x.id == o.id)
                    .unwrap()
                    .duration_ms,
                Some(1234.5)
            );
            if o.cues.iter().any(|c| c.id == 43573010) && o.cues.iter().any(|c| c.id == 1539036744)
            {
                b.edit_object(
                    o.id,
                    Edit::Cues {
                        entry: 1.0,
                        exit: 1230.0,
                    },
                )
                .unwrap();
                let objects = b.objects().unwrap();
                let changed = objects.iter().find(|x| x.id == o.id).unwrap();
                assert!(
                    changed
                        .cues
                        .iter()
                        .any(|c| c.id == 1539036744 && c.position_ms == 1230.0)
                );
                print!(" cues");
            }
            print!(" duration");
        }
        if let Some(o) = objects.iter().find(|o| o.loops.is_some()) {
            b.edit_object(o.id, Edit::Loops(3)).unwrap();
            assert_eq!(
                b.objects()
                    .unwrap()
                    .iter()
                    .find(|x| x.id == o.id)
                    .unwrap()
                    .loops,
                Some(3)
            );
            print!(" loops");
        }
        if let Some(o) = objects.iter().find(|o| o.volume_db.is_some()) {
            b.edit_object(o.id, Edit::VolumeDb(-7.5)).unwrap();
            assert_eq!(
                b.objects()
                    .unwrap()
                    .iter()
                    .find(|x| x.id == o.id)
                    .unwrap()
                    .volume_db,
                Some(-7.5)
            );
            print!(" volume");
        }
    }
    if b.sections.iter().any(|s| s.magic == *b"DIDX") {
        let mut items = b.extract_wem_data().unwrap();
        if let Some(first) = items.first_mut() {
            first.data.extend([7; 37]);
            b.replace_wem_data(std::slice::from_ref(first)).unwrap();
            let extra = WemData {
                id: 0xfffffff1,
                data: vec![9; 51],
            };
            b.add_wem(extra.clone()).unwrap();
            b.validate().unwrap();
            assert!(b.extract_wem_data().unwrap().contains(&extra));
            b.remove_wem(extra.id).unwrap();
            let mut out = Cursor::new(vec![]);
            b.write_to(&mut out).unwrap();
            out.rewind().unwrap();
            let reread = BnkRaw::read_from(&mut out).unwrap();
            reread.validate().unwrap();
            assert!(reread.extract_wem_data().unwrap() == items);
            if reread.sections.iter().any(|s| s.magic == *b"HIRC") {
                for s in reread
                    .objects()
                    .unwrap()
                    .into_iter()
                    .flat_map(|o| o.sources)
                    .filter(|s| s.id == items[0].id && s.stream != re_sound::bnk::Stream::Streamed)
                {
                    assert_eq!(s.memory_size as usize, items[0].data.len());
                    print!(" size");
                }
            }
            print!(" replace/add/remove");
        }
    }
    let mut out = Cursor::new(vec![]);
    b.write_to(&mut out).unwrap();
    out.rewind().unwrap();
    BnkDeep::parse_from_raw(&BnkRaw::read_from(&mut out).unwrap()).unwrap();
    println!();
}

struct Compare(File);
impl Write for Compare {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        let mut buf = [0; 8192];
        let n = b.len().min(buf.len());
        self.0.read_exact(&mut buf[..n])?;
        assert!(buf[..n] == b[..n]);
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn check_package(path: &Path) {
    let mut p = Pck::from_file(path).unwrap();
    let mut cmp = Compare(File::open(path).unwrap());
    p.write_to(&mut cmp).unwrap();
    assert_eq!(cmp.0.read(&mut [0]).unwrap(), 0);
    let state = p.validate().unwrap();
    if state == PackageState::HeaderOnly || p.header().wem_entries.is_empty() {
        println!(" {state:?} roundtrip only");
        return;
    }
    let e = &p.header().wem_entries[0];
    let (id, language) = (e.id, e.language_id);
    let temp = env::temp_dir().join(format!("re-sound-{}.tmp", std::process::id()));
    let mut out = File::options()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&temp)
        .unwrap();
    let result = p.repack(
        &mut out,
        &[PckEdit::Replace {
            id,
            language,
            data: Media::Bytes(&[8; 37]),
        }],
    );
    out.rewind().unwrap();
    let result = result.and_then(|_| Pck::from_reader(BufReader::new(out)));
    fs::remove_file(temp).unwrap();
    let mut next = result.unwrap();
    assert_eq!(next.validate().unwrap(), PackageState::Complete);
    for (i, e) in next.header().wem_entries.clone().into_iter().enumerate() {
        let mut reader = next.wem_reader(i).unwrap();
        if (e.id, e.language_id) == (id, language) {
            let mut buf = vec![];
            reader.read_to_end(&mut buf).unwrap();
            assert_eq!(buf, [8; 37]);
        } else {
            let j = p
                .header()
                .wem_entries
                .iter()
                .position(|x| (x.id, x.language_id) == (e.id, e.language_id))
                .unwrap();
            let mut old = p.wem_reader(j).unwrap();
            let mut a = [0; 8192];
            let mut b = [0; 8192];
            loop {
                let n = reader.read(&mut a).unwrap();
                assert_eq!(n, old.read(&mut b).unwrap());
                if n == 0 {
                    break;
                }
                assert!(a[..n] == b[..n]);
            }
        }
    }
    println!(" complete roundtrip+replace");
}

fn visit(path: &Path) -> usize {
    if path.is_dir() {
        return fs::read_dir(path)
            .unwrap()
            .map(|p| visit(&p.unwrap().path()))
            .sum();
    }
    let mut magic = [0; 4];
    if File::open(path).unwrap().read_exact(&mut magic).is_err() {
        return 0;
    }
    match &magic {
        b"BKHD" => {
            print!("{}", path.display());
            check_bank(path)
        }
        b"AKPK" => {
            print!("{}", path.display());
            check_package(path)
        }
        _ => return 0,
    }
    1
}
#[test]
fn local_samples() {
    let Some(path) = env::var_os("RE_SOUND_SAMPLES") else {
        writeln!(io::stderr(), "SKIP: RE_SOUND_SAMPLES is unset").unwrap();
        return;
    };
    let path = Path::new(&path);
    if !path.exists() {
        writeln!(io::stderr(), "SKIP: {} is missing", path.display()).unwrap();
        return;
    }
    let count = visit(path);
    assert!(count > 0, "no banks or packages found");
    println!("verified {count} local files")
}
