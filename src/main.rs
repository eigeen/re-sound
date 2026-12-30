use re_sound::{
    bnk::{BnkRaw, Edit, WemData},
    catalog::Catalog,
    pck::{Media, Pck, PckEdit},
};
use serde_json::json;
use std::{
    error::Error,
    fs::{self, File},
    io::{self, BufReader, BufWriter, Read, Seek, Write},
    path::{Path, PathBuf},
};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const HELP: &str = "re-sound [--json] info|list|verify INPUT
re-sound [--json] events BANK [BANK_OR_PCK ...]
re-sound index PACKAGE OUTPUT
re-sound export INPUT NEW_DIR
re-sound replace|add INPUT OUTPUT ID[:LANG] FILE.wem
re-sound prefetch BANK OUTPUT ID FILE.wem PREFIX_BYTES
re-sound remove INPUT OUTPUT ID[:LANG]
re-sound pack TEMPLATE OUTPUT DIR
re-sound edit BANK OUTPUT OBJECT_ID volume|loops|duration VALUE
re-sound edit BANK OUTPUT OBJECT_ID cues ENTRY_MS EXIT_MS
re-sound edit BANK OUTPUT OBJECT_ID source OLD_ID NEW_ID MEMORY_BYTES
Pack replaces the entire WEM table using ID.wem or ID_LANG.wem. Outputs must be new.";

fn main() {
    if let Err(e) = run() {
        eprintln!("re-sound: {e}");
        std::process::exit(1)
    }
}

fn run() -> Result<()> {
    let mut args: Vec<_> = std::env::args().skip(1).collect();
    let json = args.first().is_some_and(|s| s == "--json");
    if json {
        args.remove(0);
    }
    if args.is_empty() || matches!(args[0].as_str(), "-h" | "--help") {
        println!("{HELP}");
        return Ok(());
    }
    let op = args[0].as_str();
    if op == "events" && args.len() >= 2 {
        return events(&args[1..], json);
    }
    if json && !matches!(op, "info" | "list" | "verify") {
        return Err(HELP.into());
    }
    match (op, args.len()) {
        ("info" | "list" | "verify", 2)
        | ("export" | "index", 3)
        | ("replace" | "add", 5)
        | ("remove" | "pack", 4)
        | ("prefetch", 6)
        | ("edit", 6..=8) => {}
        _ => return Err(HELP.into()),
    }
    let mut input = BufReader::new(File::open(&args[1])?);
    let mut magic = [0; 4];
    input.read_exact(&mut magic)?;
    input.rewind()?;
    match &magic {
        b"BKHD" => bank(BnkRaw::read_from(&mut input)?, op, &args[2..], json),
        b"AKPK" => package(Pck::from_reader(input)?, op, &args[2..], json),
        _ => Err("expected BKHD or AKPK".into()),
    }
}

fn output(path: &str, write: impl FnOnce(&mut BufWriter<File>) -> Result<()>) -> Result<()> {
    let mut w = BufWriter::new(File::create_new(path)?);
    let result = write(&mut w).and_then(|_| Ok(w.flush()?));
    drop(w);
    if result.is_err() {
        fs::remove_file(path)?
    }
    result
}

fn files(dir: &str) -> Result<Vec<PathBuf>> {
    let mut paths = Vec::new();
    for item in fs::read_dir(dir)? {
        let p = item?.path();
        if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("wem")) {
            paths.push(p)
        }
    }
    if paths.is_empty() {
        return Err("no WEM files".into());
    }
    paths.sort();
    Ok(paths)
}
fn stem(path: &Path) -> Result<&str> {
    path.file_stem()
        .and_then(|s| s.to_str())
        .ok_or_else(|| "invalid filename".into())
}

fn bank(mut b: BnkRaw, op: &str, a: &[String], json: bool) -> Result<()> {
    if json {
        let h = b.parse_bkhd()?;
        let mut value = json!({"format":"BNK","version":h.version,"id":h.id});
        match op {
            "verify" => {
                b.validate()?;
                value["valid"] = json!(true)
            }
            "list" => {
                if b.sections.iter().any(|s| s.magic == *b"DIDX") {
                    value["media"] = serde_json::to_value(b.parse_didx()?)?;
                }
                if b.sections.iter().any(|s| s.magic == *b"HIRC") {
                    value["objects"] = serde_json::to_value(b.objects()?)?;
                }
            }
            _ => {
                value["sections"] = b
                    .sections
                    .iter()
                    .map(|s| json!({"tag":String::from_utf8_lossy(&s.magic),"size":s.data.len()}))
                    .collect()
            }
        }
        println!("{value}");
        return Ok(());
    }
    match op {
        "info" => {
            let h = b.parse_bkhd()?;
            println!("BNK v{} id {}", h.version, h.id);
            for s in b.sections {
                println!("{} {}", String::from_utf8_lossy(&s.magic), s.data.len())
            }
            return Ok(());
        }
        "verify" => {
            b.validate()?;
            println!("BNK structure OK");
            return Ok(());
        }
        "list" => {
            if b.sections.iter().any(|s| s.magic == *b"DIDX") {
                for e in b.parse_didx()? {
                    println!("WEM {} {} {}", e.id, e.offset, e.length)
                }
            }
            if b.sections.iter().any(|s| s.magic == *b"HIRC") {
                for object in b.objects()? {
                    println!("{object:?}")
                }
            }
            return Ok(());
        }
        "export" => {
            let data = b.extract_wem_data()?;
            fs::create_dir(&a[0])?;
            for w in data {
                File::create_new(Path::new(&a[0]).join(format!("{}.wem", w.id)))?
                    .write_all(&w.data)?
            }
            return Ok(());
        }
        "prefetch" => b.replace_prefetch(a[1].parse()?, &fs::read(&a[2])?, a[3].parse()?)?,
        "remove" => b.remove_wem(a[1].parse()?)?,
        "replace" | "add" => {
            let wem = WemData {
                id: a[1].parse()?,
                data: fs::read(&a[2])?,
            };
            if op == "add" {
                b.add_wem(wem)?
            } else {
                b.replace_wem_data(&[wem])?
            }
        }
        "pack" => {
            let mut wems = vec![];
            for p in files(&a[1])? {
                wems.push(WemData {
                    id: stem(&p)?.parse()?,
                    data: fs::read(p)?,
                })
            }
            wems.sort_by_key(|w| w.id);
            b.set_wems(&wems)?
        }
        "edit" => {
            let edit = match (a[2].as_str(), a.len()) {
                ("volume", 4) => Edit::VolumeDb(a[3].parse()?),
                ("loops", 4) => Edit::Loops(a[3].parse()?),
                ("duration", 4) => Edit::DurationMs(a[3].parse()?),
                ("cues", 5) => Edit::Cues {
                    entry: a[3].parse()?,
                    exit: a[4].parse()?,
                },
                ("source", 6) => Edit::Source {
                    from: a[3].parse()?,
                    to: a[4].parse()?,
                    memory_size: a[5].parse()?,
                },
                _ => return Err(HELP.into()),
            };
            b.edit_object(a[1].parse()?, edit)?
        }
        _ => return Err(HELP.into()),
    }
    b.validate()?;
    output(&a[0], |w| Ok(b.write_to(w)?))
}

fn key(s: &str) -> Result<(u32, u32)> {
    let (id, lang) = s.split_once([':', '_']).unwrap_or((s, "0"));
    Ok((id.parse()?, lang.parse()?))
}
fn package(mut p: Pck<BufReader<File>>, op: &str, a: &[String], json: bool) -> Result<()> {
    if json {
        let mut value =
            json!({"format":"AKPK","state":p.validate()?,"count":p.header().wem_entries.len()});
        if op == "list" {
            value["media"] = serde_json::to_value(&p.header().wem_entries)?
        }
        if op == "verify" {
            value["valid"] = json!(true)
        }
        println!("{value}");
        return Ok(());
    }
    if op == "index" {
        return output(&a[0], |w| Ok(p.write_index(w)?));
    }
    let entries = &p.header().wem_entries;
    let mut edits = vec![];
    let paths;
    match op {
        "info" => {
            println!("AKPK {} WEMs {:?}", entries.len(), p.validate()?);
            return Ok(());
        }
        "verify" => {
            println!("AKPK index OK {:?}", p.validate()?);
            return Ok(());
        }
        "list" => {
            for e in entries {
                println!(
                    "WEM {}:{} {} {}",
                    e.id,
                    e.language_id,
                    e.byte_offset(),
                    e.length
                )
            }
            return Ok(());
        }
        "export" => {
            if !p.has_data() {
                return Err("no complete WEM data".into());
            }
            fs::create_dir(&a[0])?;
            for i in 0..p.header().wem_entries.len() {
                let e = &p.header().wem_entries[i];
                let path = Path::new(&a[0]).join(format!("{}_{}.wem", e.id, e.language_id));
                io::copy(&mut p.wem_reader(i).unwrap(), &mut File::create_new(path)?)?;
            }
            return Ok(());
        }
        "pack" => {
            paths = files(&a[1])?;
            let mut old: std::collections::HashSet<_> =
                entries.iter().map(|e| (e.id, e.language_id)).collect();
            for path in &paths {
                let (id, language) = key(stem(path)?)?;
                let data = Media::File(path);
                edits.push(if old.remove(&(id, language)) {
                    PckEdit::Replace { id, language, data }
                } else {
                    PckEdit::Add { id, language, data }
                });
            }
            edits.extend(
                old.into_iter()
                    .map(|(id, language)| PckEdit::Remove { id, language }),
            );
        }
        "add" | "remove" | "replace" => {
            let (id, language) = key(&a[1])?;
            edits.push(match op {
                "add" => PckEdit::Add {
                    id,
                    language,
                    data: Media::File(Path::new(&a[2])),
                },
                "remove" => PckEdit::Remove { id, language },
                _ => PckEdit::Replace {
                    id,
                    language,
                    data: Media::File(Path::new(&a[2])),
                },
            });
        }
        _ => return Err(HELP.into()),
    }
    output(&a[0], |w| {
        p.repack(w, &edits)?;
        Ok(())
    })
}

fn events(paths: &[String], json: bool) -> Result<()> {
    let mut catalog = Catalog::default();
    for name in paths {
        let path = Path::new(name);
        let mut reader = BufReader::new(File::open(path)?);
        let mut magic = [0; 4];
        reader.read_exact(&mut magic)?;
        reader.rewind()?;
        match &magic {
            b"BKHD" => catalog.add_bank(path, &BnkRaw::read_from(&mut reader)?)?,
            b"AKPK" => catalog.add_package(path, &mut Pck::from_reader(reader)?)?,
            _ => return Err(format!("unrecognized file {name}").into()),
        }
    }
    let rows = catalog.event_media();
    if json {
        serde_json::to_writer(io::stdout().lock(), &rows)?;
        println!()
    } else {
        for row in rows {
            println!(
                "{} ({}) -> {} ({}) -> {} {:?}",
                row.event_id,
                row.event_bank.display(),
                row.sound_id,
                row.sound_bank.display(),
                row.source.id,
                row.locations
            )
        }
    }
    Ok(())
}
