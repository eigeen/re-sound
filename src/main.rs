use clap::{Parser, Subcommand};
use re_sound::{
    container::{Bank, Package, Table, save_new},
    edit::Edit,
    wem,
    workspace::{Asset, ObjectRef, Publication, Workspace, decode},
};
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::{self, BufReader, Write},
    path::{Path, PathBuf},
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
#[derive(Parser)]
#[command(about = "Read and edit Wwise banks, packages and WEM headers")]
struct Cli {
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Command,
}
#[derive(Subcommand)]
enum Command {
    Info {
        #[arg(required = true)]
        files: Vec<PathBuf>,
    },
    Media {
        #[arg(required = true)]
        files: Vec<PathBuf>,
        #[arg(long)]
        id: Option<u32>,
    },
    Events {
        #[arg(required = true)]
        files: Vec<PathBuf>,
        #[arg(long)]
        id: Option<u32>,
        #[arg(long)]
        media: Option<u32>,
    },
    Objects {
        bank: PathBuf,
        #[arg(long)]
        kind: Option<u8>,
    },
    Object {
        bank: PathBuf,
        id: u32,
        #[arg(long)]
        trace: bool,
        #[arg(long)]
        index: Option<usize>,
    },
    Extract {
        #[arg(required = true)]
        files: Vec<PathBuf>,
        #[arg(long)]
        out: PathBuf,
        #[arg(long)]
        id: Option<u32>,
    },
    Replace {
        #[arg(required = true)]
        files: Vec<PathBuf>,
        #[arg(
            long,
            required_unless_present = "manifest",
            value_name = "ID[:LANG]=WEM"
        )]
        media: Vec<String>,
        /// JSON array of {id, language, wem}. Relative WEM paths start at the manifest directory.
        #[arg(long)]
        manifest: Option<PathBuf>,
        #[arg(long)]
        out: PathBuf,
    },
    Edit {
        bank: PathBuf,
        #[arg(long)]
        edits: PathBuf,
        #[arg(long)]
        out: PathBuf,
    },
    Index {
        pck: PathBuf,
        #[arg(long)]
        out: PathBuf,
    },
    #[command(subcommand)]
    Wem(Wem),
}
#[derive(Subcommand)]
enum Wem {
    Info {
        #[arg(required = true)]
        files: Vec<PathBuf>,
    },
    Fix {
        input: PathBuf,
        output: PathBuf,
        #[arg(long = "loop", value_name = "START:END")]
        points: Option<String>,
    },
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    object: u32,
    index: Option<usize>,
    edits: Vec<Edit>,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Replacement {
    id: u32,
    #[serde(default)]
    language: u32,
    wem: PathBuf,
}

fn main() {
    let json = std::env::args_os().any(|a| a == "--json");
    let args = match Cli::try_parse() {
        Ok(args) => args,
        Err(e) if !json || !e.use_stderr() => e.exit(),
        Err(e) => failure("arguments", e, true),
    };
    match run(args) {
        Err(e) => failure("operation", e, json),
        Ok(v) => {
            if !v.is_null() {
                if json {
                    println!("{v}")
                } else {
                    println!("{}", serde_json::to_string_pretty(&v).unwrap())
                }
                if v.get("error").is_some() {
                    std::process::exit(1)
                }
            }
        }
    }
}
fn failure(code: &str, e: impl std::fmt::Display, machine: bool) -> ! {
    if machine {
        println!("{}", json!({"error":{"code":code,"message":e.to_string()}}))
    } else {
        eprintln!("{}: {e}", env!("CARGO_PKG_NAME"))
    }
    std::process::exit(1)
}
fn open(path: &Path) -> io::Result<BufReader<File>> {
    File::open(path)
        .map(BufReader::new)
        .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", path.display())))
}
fn select(bank: &mut Bank<BufReader<File>>, id: u32, index: Option<usize>) -> Result<usize> {
    let mut found = bank
        .objects()?
        .iter()
        .filter(|o| o.id == id && index.is_none_or(|i| o.index == i));
    let i = found
        .next()
        .ok_or_else(|| format!("object {id} not found"))?
        .index;
    if found.next().is_some() {
        return Err(format!("ambiguous object {id}, specify index").into());
    }
    Ok(i)
}
fn run(args: Cli) -> Result<Value> {
    match args.command {
        Command::Info { files } => info(&files),
        Command::Media { files, id } => media(&files, id, None),
        Command::Extract { files, id, out } => media(&files, id, Some(&out)),
        Command::Events { files, id, media } => {
            let mut ws = Workspace::open(&files)?;
            let mut rows = ws.events()?;
            rows.retain(|r| {
                id.is_none_or(|i| i == r.event_id) && media.is_none_or(|i| i == r.source.id)
            });
            Ok(json!({"events":rows,"problems":ws.problems}))
        }
        Command::Objects { bank, kind } => {
            let mut b = Bank::open(open(&bank)?)?;
            let objects = b
                .objects()?
                .iter()
                .filter(|o| kind.is_none_or(|k| k == o.kind))
                .collect::<Vec<_>>();
            Ok(json!({"file":bank,"objects":objects}))
        }
        Command::Object {
            bank,
            id,
            index,
            trace,
        } => object(&bank, id, index, trace, args.json),
        Command::Index { pck, out } => {
            let mut p = Package::open(open(&pck)?)?;
            save_new(&out, |w| p.write_index(w))?;
            Ok(json!({"file":out}))
        }
        Command::Replace {
            files,
            media,
            manifest,
            out,
        } => {
            let mut ws = Workspace::open(&files)?;
            let mut items: Vec<Replacement> = vec![];
            if let Some(file) = manifest {
                items = serde_json::from_reader(open(&file)?)?;
                let dir = file.parent().unwrap_or(Path::new("."));
                for item in &mut items {
                    item.wem = dir.join(&item.wem);
                }
            }
            for arg in &media {
                let (key, path) = arg.split_once('=').ok_or("expected ID[:LANG]=WEM")?;
                let (id, language) = key.split_once(':').unwrap_or((key, "0"));
                items.push(Replacement {
                    id: id.parse()?,
                    language: language.parse()?,
                    wem: path.into(),
                });
            }
            if items.is_empty() {
                return Err("empty replacement list".into());
            }
            let requests: Vec<_> = items
                .iter()
                .map(|m| (m.id, m.language, m.wem.as_path()))
                .collect();
            let mut reports = vec![];
            let mut errors = vec![];
            for (item, result) in items.iter().zip(ws.replace_many(&requests)) {
                match result {
                    Ok(report) => reports.push(json!(report)),
                    Err(e) => {
                        let message = format!("{}:{}: {e}", item.id, item.language);
                        reports
                            .push(json!({"id":item.id,"language":item.language,"error": message}));
                        errors.push(message);
                    }
                }
            }
            if errors.len() == items.len() {
                return Ok(
                    json!({"reports":reports,"written":[],"error":{"code":"operation","message":errors.join("; ")}}),
                );
            }
            let written = ws.save(&out)?;
            let mut result = json!({"reports":reports,"written":written});
            if !errors.is_empty() {
                result["error"] = json!({"code":"partial","message":errors.join("; ")});
            }
            Ok(result)
        }
        Command::Edit { bank, edits, out } => {
            let mut ws = Workspace::open(&[bank])?;
            let requests: Vec<Request> = serde_json::from_reader(open(&edits)?)?;
            for r in requests {
                let index = select(ws.bank(0)?, r.object, r.index)?;
                ws.edit(ObjectRef { file: 0, index }, &r.edits)?;
            }
            Ok(json!({"written":ws.save(&out)?}))
        }
        Command::Wem(Wem::Info { files }) => {
            let mut rows = vec![];
            for file in files {
                rows.push(json!({"file":file,"info":wem::inspect(open(&file)?)?}))
            }
            Ok(json!({"files":rows}))
        }
        Command::Wem(Wem::Fix {
            input,
            output,
            points,
        }) => {
            let lp = if let Some(p) = points {
                let (a, b) = p.split_once(':').ok_or("expected START:END")?;
                Some((a.parse()?, b.parse()?))
            } else {
                None
            };
            let fixed = wem::fix(&fs::read(input)?, lp)?;
            save_new(&output, |w| w.write_all(&fixed))?;
            Ok(json!({"file":output}))
        }
    }
}
fn object(path: &Path, id: u32, index: Option<usize>, trace: bool, machine: bool) -> Result<Value> {
    let mut bank = Bank::open(open(path)?)?;
    let i = select(&mut bank, id, index)?;
    let info = bank.objects()?[i];
    let (ctx, obj, _) = decode(&mut bank, i)?;
    if trace {
        let rows = obj.root.trace(ctx.endian)?;
        if !machine {
            for t in rows {
                println!(
                    "{:#010x} +{:#06x} {} {:?} {:02x?} {}",
                    info.offset + t.offset as u64,
                    t.offset,
                    t.path,
                    t.ty,
                    t.raw,
                    t.display
                )
            }
            if let Some(g) = obj.gap {
                println!("STOP {g}\nremaining {:02x?}", obj.rest)
            }
            return Ok(Value::Null);
        }
        return Ok(
            json!({"file":path,"object":info,"trace":rows,"gap":obj.gap,"remaining":obj.rest}),
        );
    }
    let mut v = json!({"file":path,"object":info,"fields":obj.root,"gap":obj.gap,"remaining":obj.rest,"child_ids":obj.child_ids(),"sources":obj.sources()});
    if matches!(obj.kind, 12 | 15) {
        match obj.analysis(&ctx) {
            Ok(a) => v["analysis"] = json!(a),
            Err(e) => v["analysis_error"] = json!(e.to_string()),
        }
    }
    Ok(v)
}
fn info(files: &[PathBuf]) -> Result<Value> {
    let mut ws = Workspace::open(files)?;
    let mut rows = vec![];
    for input in &mut ws.inputs {
        let path = &input.path;
        let mut row = json!({"file":path});
        let mut record = |e: io::Error| ws.problems.push(format!("{}: {e}", path.display()));
        match &mut input.asset {
            Asset::Bank(b) => {
                row["format"] = json!("BKHD");
                row["chunks"]=b.chunks().iter().map(|c|json!({"tag":String::from_utf8_lossy(&c.tag),"offset":c.offset,"length":c.len})).collect();
                match b.header() {
                    Ok(h) => row["header"] = json!(h),
                    Err(e) => record(e),
                }
                match b.media() {
                    Ok(m) => row["media"] = json!(m.len()),
                    Err(e) => record(e),
                }
                for issue in b.media_problems() {
                    record(io::Error::new(io::ErrorKind::InvalidData, issue.to_owned()));
                }
                match b.objects() {
                    Ok(o) => row["objects"] = json!(o.len()),
                    Err(e) => record(e),
                }
            }
            Asset::Package(p) => {
                row["format"] = json!("AKPK");
                row["index"] = json!(p.header_only());
                row["endian"] = json!(p.endian);
                row["version"] = json!(p.version());
                match p.languages() {
                    Ok(l) => row["languages"] = json!(l),
                    Err(e) => record(e),
                }
                for (t, key) in [
                    (Table::Bank, "banks"),
                    (Table::Media, "media"),
                    (Table::External, "external"),
                ] {
                    match p.entries(t) {
                        Ok(v) => row[key] = json!(v.len()),
                        Err(e) => record(e),
                    }
                }
            }
        }
        rows.push(row)
    }
    Ok(json!({"files":rows,"problems":ws.problems}))
}
fn media(files: &[PathBuf], id: Option<u32>, out: Option<&Path>) -> Result<Value> {
    let mut ws = Workspace::open(files)?;
    let mut rows = vec![];
    let mut publication = Publication::default();
    for (i, input) in ws.inputs.iter_mut().enumerate() {
        let path = &input.path;
        let dir = out.map(|d| {
            if files.len() > 1 {
                d.join(format!(
                    "{i}-{}",
                    path.file_name().unwrap().to_string_lossy()
                ))
            } else {
                d.to_path_buf()
            }
        });
        match &mut input.asset {
            Asset::Bank(b) => {
                let entries = match b.media() {
                    Ok(m) => m,
                    Err(e) => {
                        ws.problems.push(format!("{}: {e}", path.display()));
                        continue;
                    }
                };
                ws.problems.extend(
                    b.media_problems()
                        .map(|e| format!("{}: {e}", path.display())),
                );
                for m in entries.into_iter().filter(|m| id.is_none_or(|k| k == m.id)) {
                    let prefix = b.is_prefetch(m.id)?;
                    if let Some(d) = &dir {
                        publication.write(&d.join(format!("{}.wem", m.id)), |w| {
                            io::copy(&mut b.read_media(m.id)?, w).map(drop)
                        })?
                    }
                    rows.push(json!({"file":path,"media":m,"prefetch":prefix}))
                }
            }
            Asset::Package(p) => {
                if out.is_some() && p.header_only() {
                    ws.problems
                        .push(format!("{} is index only", path.display()));
                    continue;
                }
                let entries = match p.media() {
                    Ok(m) => m,
                    Err(e) => {
                        ws.problems.push(format!("{}: {e}", path.display()));
                        continue;
                    }
                };
                for m in entries
                    .into_iter()
                    .filter(|m| id.is_none_or(|k| k as u64 == m.key.id))
                {
                    if let Some(d) = &dir {
                        publication.write(
                            &d.join(format!("{}_{}.wem", m.key.id, m.key.language)),
                            |w| io::copy(&mut p.read(m.key)?, w).map(drop),
                        )?
                    }
                    rows.push(json!({"file":path,"media":m}))
                }
            }
        }
    }
    if rows.is_empty() && out.is_some() {
        return Err(format!("no matching payloads: {:?}", ws.problems).into());
    }
    Ok(json!({"media":rows,"written":publication.finish(),"problems":ws.problems}))
}
