//! Optional real-file checks. No extracted material is committed.
use re_sound::{
    container::{Bank, Package},
    edit::{Edit, Number},
    schema::{Object, Section},
    tree::Ctx,
};
use std::{
    fs::{self, File},
    io::{self, BufReader, Read, Seek, Write},
    path::Path,
};
struct Compare(BufReader<File>);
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
fn check(path: &Path) -> io::Result<usize> {
    if path.is_dir() {
        let mut total = 0;
        for item in fs::read_dir(path)? {
            let item = item?;
            if !item.file_type()?.is_symlink() {
                total += check(&item.path())?
            }
        }
        return Ok(total);
    }
    let mut r = BufReader::new(File::open(path)?);
    let mut tag = [0; 4];
    if r.read_exact(&mut tag).is_err() {
        return Ok(0);
    }
    r.rewind()?;
    let mut compare = Compare(BufReader::new(File::open(path)?));
    match &tag {
        b"BKHD" => {
            let mut b = Bank::open(r)?;
            let h = b.header()?;
            b.save(&mut compare)?;
            let ctx = Ctx {
                version: h.version,
                endian: h.endian,
                feedback: h.feedback,
            };
            for tag in [*b"STMG", *b"ENVS", *b"STID", *b"PLAT", *b"INIT"] {
                if b.has(&tag) {
                    let raw = b.section(&tag)?;
                    let mut section = Section::decode(&ctx, tag, &raw)
                        .unwrap_or_else(|err| panic!("{} {tag:?}: {err}", path.display()));
                    assert!(section.encode(&ctx).unwrap() == raw);
                }
            }
            let objects = b.objects()?.to_vec();
            for o in &objects {
                let data = b.object_bytes(o.index)?;
                let mut obj = Object::decode_at(&ctx, o.kind, &data, o.offset);
                assert!(obj.gap.is_none(), "{} {:?}", path.display(), obj.gap);
                if obj.kind == 12 {
                    let analysis = obj.analysis(&ctx).unwrap();
                    assert_eq!(analysis.arguments.len(), analysis.tree_depth as usize);
                    let rewritten = obj.apply(
                        &ctx,
                        data.len(),
                        &[Edit::SetDecision {
                            paths: analysis.paths,
                        }],
                    )?;
                    assert!(
                        rewritten == data,
                        "decision mismatch {} {}",
                        path.display(),
                        o.id
                    );
                    println!("decision v{} {}", h.version, o.id);
                }
                assert!(obj.encode(&ctx, data.len()).unwrap() == data);
                if obj.kind == 2 && obj.property(&ctx, "Loop").is_none() {
                    let inserted = obj.apply(&ctx, data.len(), &[Edit::SetLoop { count: 2 }])?;
                    let mut edited = Object::decode(&ctx, 2, &inserted);
                    assert!(matches!(
                        edited.property(&ctx, "Loop"),
                        Some(Number::Integer(2))
                    ));
                    let restored = edited.apply(
                        &ctx,
                        inserted.len(),
                        &[Edit::RemoveProp {
                            prop: "Loop".into(),
                        }],
                    )?;
                    assert!(restored == data);
                }
            }
            if h.version < 173
                && let Some(m) = b.media()?.first()
            {
                let payload = vec![23; 37];
                b.replace_media(m.id, payload.clone().into())?;
                let mut out = vec![];
                b.save(&mut out)?;
                let mut next = Bank::open(io::Cursor::new(out))?;
                let mut result = vec![];
                next.read_media(m.id)?.read_to_end(&mut result)?;
                assert_eq!(result, payload);
                assert_eq!(next.objects()?.len(), objects.len());
            }
            println!(
                "{} bank {} objects {}",
                path.display(),
                h.version,
                objects.len()
            );
        }
        b"AKPK" => {
            let mut p = Package::open(r)?;
            p.save(&mut compare)?;
            let rows = p.media()?;
            if !p.header_only()
                && let Some(entry) = rows.first()
            {
                let key = entry.key;
                p.replace(key, vec![71; 37].into())?;
                let mut tmp = tempfile::tempfile()?;
                p.save(&mut tmp)?;
                let mut next = Package::open(BufReader::new(tmp))?;
                for row in rows {
                    let mut old = p.read(row.key)?;
                    let mut new = next.read(row.key)?;
                    let mut remaining = if row.key == key { 37 } else { row.len as usize };
                    let (mut a, mut b) = ([0; 8192], [0; 8192]);
                    while remaining > 0 {
                        let n = remaining.min(a.len());
                        old.read_exact(&mut a[..n])?;
                        new.read_exact(&mut b[..n])?;
                        assert!(a[..n] == b[..n]);
                        remaining -= n;
                    }
                    assert_eq!(new.read(&mut b)?, 0);
                }
            }
            println!(
                "{} package {} bytes",
                path.display(),
                path.metadata()?.len()
            );
        }
        _ => return Ok(0),
    }
    assert_eq!(compare.0.read(&mut tag)?, 0);
    Ok(1)
}
#[test]
fn local_samples() -> io::Result<()> {
    let Some(paths) = std::env::var_os("RE_SOUND_SAMPLES") else {
        writeln!(io::stderr(), "SKIP: RE_SOUND_SAMPLES is unset")?;
        return Ok(());
    };
    for path in std::env::split_paths(&paths) {
        if !path.exists() {
            writeln!(io::stderr(), "SKIP: {} is missing", path.display())?;
            continue;
        }
        println!("verified {} sample files", check(&path)?);
    }
    Ok(())
}
