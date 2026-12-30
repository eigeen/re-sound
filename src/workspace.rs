//! Explicit file sets. No game paths or implicit scans of neighboring folders.
mod events;
use crate::{
    container::{Bank, Header, Media, ObjectInfo, Package, Table, save_new},
    edit::{Edit, Source, invalid},
    schema::Object,
    tree::Ctx,
    wem,
};
pub use events::*;
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    fs::{self, File},
    io::{self, BufReader, Read, Result, Seek},
    path::{Path, PathBuf},
};
type Reference = (usize, ObjectInfo, Vec<Source>);
#[derive(Default)]
struct Targets {
    refs: Vec<Reference>,
    requested: BTreeSet<u32>,
    // Languages may be split across files. Check full packages and indices separately.
    packages: HashMap<u32, Vec<usize>>,
    streams: BTreeSet<u32>,
    indices: BTreeSet<u32>,
}
type Reader = BufReader<File>;
pub enum Asset {
    Bank(Bank<Reader>),
    Package(Package<Reader>),
}
pub struct Input {
    pub path: PathBuf,
    pub asset: Asset,
}
#[derive(Default)]
pub struct Workspace {
    pub inputs: Vec<Input>,
    pub problems: Vec<String>,
}

#[derive(Debug, Clone, Copy)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct ObjectRef {
    pub file: usize,
    pub index: usize,
}
#[derive(Debug, Default)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct Report {
    pub id: u32,
    pub language: u32,
    pub changed: Vec<PathBuf>,
    pub references: Vec<ObjectRef>,
    pub problems: Vec<String>,
    pub missing_stream: bool,
    pub missing_references: bool,
}
impl From<Header> for Ctx {
    fn from(h: Header) -> Self {
        Self {
            version: h.version,
            endian: h.endian,
            feedback: h.feedback,
        }
    }
}
impl Asset {
    pub fn open(path: &Path) -> Result<Self> {
        let mut r = BufReader::new(File::open(path)?);
        let mut magic = [0; 4];
        r.read_exact(&mut magic)?;
        r.rewind()?;
        match &magic {
            b"BKHD" => Ok(Self::Bank(Bank::open(r)?)),
            b"AKPK" => Ok(Self::Package(Package::open(r)?)),
            _ => Err(invalid("expected BKHD or AKPK")),
        }
    }
    pub fn dirty(&self) -> bool {
        match self {
            Self::Bank(b) => b.dirty(),
            Self::Package(p) => p.dirty(),
        }
    }
}
pub fn decode<R: Read + Seek>(bank: &mut Bank<R>, index: usize) -> Result<(Ctx, Object, usize)> {
    let ctx = bank.basic()?.into();
    let info = *bank
        .objects()?
        .get(index)
        .ok_or_else(|| invalid("missing object"))?;
    let bytes = bank.object_bytes(index)?;
    Ok((
        ctx,
        Object::decode_at(&ctx, info.kind, &bytes, info.offset),
        bytes.len(),
    ))
}
impl Workspace {
    pub fn open(paths: &[impl AsRef<Path>]) -> Result<Self> {
        let mut ws = Self::default();
        for p in paths {
            let path = p.as_ref().to_path_buf();
            match Asset::open(&path) {
                Ok(mut asset) => {
                    if let Asset::Package(p) = &mut asset {
                        match p.entries(Table::Bank) {
                            Ok(rows) if !rows.is_empty() => ws.problems.push(format!(
                                "{}: {} nested banks not inspected or updated; use Package::read for individual banks",
                                path.display(), rows.len())),
                            Err(e) => ws.problems.push(format!("{}: cannot list nested banks: {e}", path.display())),
                            _ => {}
                        }
                    }
                    if let Asset::Bank(b) = &asset
                        && let Some(problem) = b.problem()
                    {
                        ws.problems.push(format!("{}: {problem}", path.display()));
                    }
                    ws.inputs.push(Input { path, asset });
                }
                Err(e) => ws.problems.push(format!("{}: {e}", path.display())),
            }
        }
        if ws.inputs.is_empty() {
            return Err(invalid(format!(
                "no readable inputs: {}",
                ws.problems.join(", ")
            )));
        }
        Ok(ws)
    }
    pub fn bank(&mut self, file: usize) -> Result<&mut Bank<Reader>> {
        match self.inputs.get_mut(file) {
            Some(Input {
                asset: Asset::Bank(b),
                ..
            }) => Ok(b),
            _ => Err(invalid("expected bank")),
        }
    }
    pub fn edit(&mut self, target: ObjectRef, edits: &[Edit]) -> Result<()> {
        let b = self.bank(target.file)?;
        let (ctx, mut object, len) = decode(b, target.index)?;
        let data = object.apply(&ctx, len, edits).map_err(|e| {
            invalid(format!(
                "HIRC[{}] {:?}: {e}",
                target.index,
                object.root.get("ulID")
            ))
        })?;
        b.set_object_bytes(target.index, data)
    }
    /// Inspect references to distinguish complete prefetch data from embedded media,
    /// then stage all payloads before updating sizes. Broken references are reported independently.
    pub fn replace_media(&mut self, id: u32, language: u32, path: &Path) -> Result<Report> {
        self.replace_many(&[(id, language, path)]).pop().unwrap()
    }

    /// Scan HIRC once for the entire batch. Results follow request order.
    /// Successful changes remain staged if another request fails.
    pub fn replace_many(&mut self, requests: &[(u32, u32, &Path)]) -> Vec<Result<Report>> {
        if requests.is_empty() {
            return vec![];
        }
        let mut problems = self.problems.clone();
        let mut by_id = HashMap::<u32, Targets>::new();
        for &(id, language, _) in requests {
            by_id.entry(id).or_default().requested.insert(language);
        }
        for (file, input) in self.inputs.iter_mut().enumerate() {
            let b = match &mut input.asset {
                Asset::Bank(b) => b,
                Asset::Package(p) => {
                    match p.media() {
                        Ok(rows) => {
                            for row in rows {
                                if let Some(target) = by_id.get_mut(&(row.key.id as u32)) {
                                    target
                                        .packages
                                        .entry(row.key.language)
                                        .or_default()
                                        .push(file);
                                    if p.header_only() {
                                        target.indices.insert(row.key.language);
                                    } else {
                                        target.streams.insert(row.key.language);
                                    }
                                }
                            }
                        }
                        Err(e) => problems.push(format!("{}: {e}", input.path.display())),
                    }
                    continue;
                }
            };
            let objects = match b.objects() {
                Ok(rows) => rows.to_vec(),
                Err(e) => {
                    problems.push(format!("{}: {e}", input.path.display()));
                    continue;
                }
            };
            for o in objects.into_iter().filter(|o| matches!(o.kind, 2 | 11)) {
                match decode(b, o.index) {
                    Ok((_, obj, _)) => {
                        if let Some(gap) = &obj.gap {
                            problems.push(format!("{}: {gap}", input.path.display()));
                        }
                        for source in obj.sources() {
                            let Some(target) = by_id.get_mut(&source.id) else {
                                continue;
                            };
                            let refs = &mut target.refs;
                            if let Some((f, info, sources)) = refs.last_mut()
                                && *f == file
                                && info.index == o.index
                            {
                                sources.push(source);
                            } else {
                                refs.push((file, o, vec![source]));
                            }
                        }
                    }
                    Err(e) => problems.push(format!("{} HIRC {}: {e}", input.path.display(), o.id)),
                }
            }
        }
        let mut reports: Vec<Result<Report>> = Vec::with_capacity(requests.len());
        let mut previous = HashMap::new();
        for &(id, language, path) in requests {
            let result =
                self.replace_indexed(id, language, path, by_id.get_mut(&id).unwrap(), &problems);
            let ordinal = reports.len() + 1;
            if result.is_ok()
                && let Some(index) = previous.insert((id, language), reports.len())
            {
                let previous: &mut Report = reports[index].as_mut().unwrap();
                previous.problems.push(format!(
                    "media {id}:{language} overwritten by request {ordinal}"
                ));
            }
            reports.push(result);
        }
        reports
    }

    fn replace_indexed(
        &mut self,
        id: u32,
        language: u32,
        path: &Path,
        target: &mut Targets,
        problems: &[String],
    ) -> Result<Report> {
        for (kind, available) in [("package", &target.streams), ("index", &target.indices)] {
            if !available.is_empty() && !available.contains(&language) {
                let languages: Vec<_> = available.iter().copied().collect();
                return Err(invalid(format!(
                    "{kind} media {id} has languages {languages:?}, requested {language}"
                )));
            }
        }
        let refs = &mut target.refs;
        let full = Media::File(path.into());
        let length = full.size()?;
        let mut report = Report {
            id,
            language,
            problems: problems.to_vec(),
            ..Default::default()
        };
        let has_mode = |mode| {
            refs.iter()
                .any(|(_, _, sources)| sources.iter().any(|s| s.stream == mode))
        };
        let prefetch_ref = has_mode(1);
        let embedded_ref = has_mode(0);
        let mut plan = vec![];
        let mut sizes = std::collections::BTreeMap::<bool, u32>::new();
        let mut stream = false;
        let mut prefix = false;
        let mut has_package = false;
        for (i, input) in self.inputs.iter_mut().enumerate() {
            let location = input.path.display();
            match &mut input.asset {
                Asset::Bank(b) => {
                    let media = match b.media() {
                        Ok(v) => v,
                        Err(e) => {
                            report.problems.push(format!("{location}: {e}"));
                            continue;
                        }
                    };
                    report
                        .problems
                        .extend(b.media_problems().map(|e| format!("{location}: {e}")));
                    let Some(entry) = media.iter().find(|m| m.id == id) else {
                        continue;
                    };
                    if target.requested.len() > 1 {
                        return Err(invalid(format!(
                            "{location}: bank media {id} cannot be replaced for multiple languages {:?}",
                            target.requested
                        )));
                    }
                    b.check_media_edit()?;
                    let prefetch = b.is_prefetch(id)? || (prefetch_ref && !embedded_ref);
                    let replacement = if prefetch {
                        prefix = true;
                        let info = wem::inspect(BufReader::new(File::open(path)?))?;
                        let end = info
                            .packet_end
                            .ok_or_else(|| invalid("unknown prefetch packet layout"))?;
                        Media::Prefix(path.into(), entry.len.max(end).min(length))
                    } else {
                        full.clone()
                    };
                    let new_len = replacement.size()?;
                    b.check_replacement(id, new_len)?;
                    let state = sizes.entry(prefetch).or_insert(new_len);
                    if *state != new_len {
                        return Err(invalid("ambiguous reference size across banks"));
                    }
                    plan.push((i, replacement));
                }
                Asset::Package(p) => {
                    let Some(files) = target.packages.get(&language) else {
                        continue;
                    };
                    let n = files.iter().filter(|&&f| f == i).count();
                    if n > 1 {
                        return Err(invalid("ambiguous package media"));
                    }
                    if n == 1 {
                        has_package = true;
                        stream |= !p.header_only();
                        plan.push((i, full.clone()));
                    }
                }
            }
        }
        if plan.is_empty() {
            return Err(invalid(format!(
                "media {id}:{language} not found: {}",
                report.problems.join(", ")
            )));
        }
        for (i, data) in plan {
            let input = &mut self.inputs[i];
            match &mut input.asset {
                Asset::Bank(b) => {
                    b.replace_media(id, data)?;
                }
                Asset::Package(p) => {
                    p.replace_media(id, language, data)?;
                }
            }
            report.changed.push(input.path.clone());
        }
        report.missing_stream = (prefix || has_package) && !stream;
        report.missing_references = refs.is_empty();
        for (i, o, sources) in refs {
            let i = *i;
            let input = &mut self.inputs[i];
            let Asset::Bank(b) = &mut input.asset else {
                unreachable!()
            };
            let mut update = || -> Result<()> {
                let mut targets = [None; 2];
                for source in sources.iter() {
                    if source.stream == 2 {
                        report.missing_stream |= !stream;
                        continue;
                    }
                    let prefetch = source.stream == 1;
                    report.missing_stream |= prefetch && !stream;
                    let Some(&new_len) = sizes.get(&prefetch) else {
                        report.problems.push(format!(
                            "{} HIRC {} missing {} media {id}",
                            input.path.display(),
                            o.id,
                            if prefetch { "prefetch" } else { "embedded" }
                        ));
                        continue;
                    };
                    if source.memory_size != new_len {
                        targets[usize::from(prefetch)] = Some(new_len)
                    }
                }
                if targets.iter().any(Option::is_some) {
                    let (ctx, mut obj, len) = decode(b, o.index)?;
                    let data = obj.sync_sizes(&ctx, len, id, targets)?;
                    b.set_object_bytes(o.index, data)?;
                    for source in sources.iter_mut() {
                        if let Some(Some(n)) = targets.get(source.stream as usize) {
                            source.memory_size = *n;
                        }
                    }
                    report.references.push(ObjectRef {
                        file: i,
                        index: o.index,
                    });
                    if !report.changed.contains(&input.path) {
                        report.changed.push(input.path.clone())
                    }
                }
                Ok(())
            };
            if let Err(e) = update() {
                report.problems.push(format!(
                    "{} HIRC {} at {:#x}: {e}",
                    input.path.display(),
                    o.id,
                    o.offset
                ))
            }
        }
        Ok(report)
    }

    /// Only modified files are published. Colliding filenames keep their distinct relative directories.
    pub fn save(&mut self, dir: &Path) -> Result<Vec<PathBuf>> {
        let paths: Vec<_> = self
            .inputs
            .iter()
            .filter(|i| i.asset.dirty())
            .map(|i| i.path.clone())
            .collect();
        let outputs = destinations(&paths, dir)?;
        let mut published = Publication::default();
        for (input, dest) in self
            .inputs
            .iter_mut()
            .filter(|i| i.asset.dirty())
            .zip(outputs)
        {
            published.write(&dest, |w| match &mut input.asset {
                Asset::Bank(b) => b.save(w),
                Asset::Package(p) => p.save(w),
            })?;
        }
        Ok(published.finish())
    }
}

fn destinations(paths: &[PathBuf], dir: &Path) -> Result<Vec<PathBuf>> {
    let mut names = HashSet::new();
    let mut outputs = vec![];
    for p in paths {
        let name = p.file_name().ok_or_else(|| invalid("invalid filename"))?;
        let mut dest = dir.join(name);
        if paths
            .iter()
            .filter(|p| p.file_name() == Some(name))
            .nth(1)
            .is_some()
        {
            let canonical = fs::canonicalize(p)?;
            let mut ancestors = canonical.ancestors().skip(1);
            let mut parent = ancestors.next().ok_or_else(|| invalid("missing parent"))?;
            for other in paths.iter().filter(|x| x.file_name() == Some(name)) {
                let other = fs::canonicalize(other)?;
                while !other.starts_with(parent) {
                    parent = ancestors
                        .next()
                        .ok_or_else(|| invalid("no common output root"))?;
                }
            }
            dest = dir.join(canonical.strip_prefix(parent).unwrap());
        }
        if !names.insert(dest.clone()) || dest.exists() {
            return Err(io::Error::new(
                io::ErrorKind::AlreadyExists,
                dest.display().to_string(),
            ));
        }
        outputs.push(dest)
    }
    Ok(outputs)
}
#[derive(Default)]
pub struct Publication(Vec<PathBuf>);
impl Publication {
    pub fn write(
        &mut self,
        path: &Path,
        write: impl FnOnce(&mut File) -> Result<()>,
    ) -> Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        save_new(path, write).map_err(|e| invalid(format!("{}: {e}", path.display())))?;
        self.0.push(path.into());
        Ok(())
    }
    pub fn finish(mut self) -> Vec<PathBuf> {
        std::mem::take(&mut self.0)
    }
}
impl Drop for Publication {
    fn drop(&mut self) {
        for path in self.0.drain(..) {
            let _ = fs::remove_file(path);
        }
    }
}
