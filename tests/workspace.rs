mod common;
use common::*;
use re_sound::{container::*, edit::*, schema::Object, tree::Ctx, wem, workspace::*};
use std::{
    fs,
    io::{Cursor, Read},
};
const LE: Endian = Endian::Little;
fn ctx(version: u32) -> Ctx {
    Ctx {
        version,
        endian: LE,
        feedback: false,
    }
}

#[test]
fn sound_loop_and_columnar_insertion_are_versioned_and_atomic() {
    for (v, id) in [(140, 0x3a), (145, 0x3a)] {
        let mut data = sound(8, 0, 17);
        data.splice(32..33, [1, id, 2, 0, 0, 0]);
        let mut o = Object::decode(&ctx(v), 2, &data);
        assert_eq!(o.gap, None);
        assert!(matches!(
            o.property(&ctx(v), "Loop"),
            Some(Number::Integer(2))
        ));
        let edits = [
            Edit::SetProp {
                prop: "Volume".into(),
                value: Number::Float(-6.0),
            },
            Edit::SetLoop { count: 4 },
        ];
        let bytes = o.apply(&ctx(v), data.len(), &edits).unwrap();
        assert_eq!(&bytes[32..35], &[2, 0, id]);
        assert_eq!(bytes[39], 4);
        let before = o.clone();
        assert!(
            o.apply(
                &ctx(v),
                bytes.len(),
                &[Edit::SetLoop { count: 77 }, Edit::SetDuration { ms: 50. }]
            )
            .is_err()
        );
        assert_eq!(o, before);
        let restored = o
            .apply(
                &ctx(v),
                bytes.len(),
                &[
                    Edit::SetLoop { count: 2 },
                    Edit::RemoveProp {
                        prop: "Volume".into(),
                    },
                ],
            )
            .unwrap();
        assert_eq!(data, restored);
    }
    assert_eq!(re_sound::props::id(150, "Loop"), Some(0x54));
}
#[test]
fn split_media_updates_partial_references_and_preserves_the_tail() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let mut s = sound(8, 0, 3);
    s.truncate(35);
    let p = d.join("references.bnk");
    fs::write(&p, bank(LE, 145, None, &[(2, &s)])).unwrap();
    let q = d.join("media.bnk");
    fs::write(&q, bank(LE, 145, Some(b"abc"), &[])).unwrap();
    let f = d.join("new.wem");
    fs::write(&f, [99; 88]).unwrap();
    let mut ws = Workspace::open(&[p, q]).unwrap();
    let r = ws.replace_media(7, 0, &f).unwrap();
    assert_eq!(r.changed.len(), 2);
    assert_eq!(r.references.len(), 1);
    assert!(r.problems[0].contains("SoundInitialValues/NodeBaseParams/AuxParams/byBitVector"));
    ws.save(&d.join("out")).unwrap();
    let mut b = Bank::open(fs::File::open(d.join("out/references.bnk")).unwrap()).unwrap();
    s[13] = 88;
    assert_eq!(b.object_bytes(0).unwrap(), s);
}
#[test]
fn prefetch_grows_to_first_packet_and_updates_companion_index() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let w = vorbis();
    let mut pkg = Package::open(Cursor::new(package(LE))).unwrap();
    pkg.add_media(7, 0, vec![0; 64].into()).unwrap();
    let mut full = vec![];
    pkg.pack(&mut full).unwrap();
    let mut index = vec![];
    pkg.write_index(&mut index).unwrap();
    let paths = ["objects", "prefix", "streams", "index"].map(|s| d.join(s));
    for (p, b) in paths.iter().zip([
        bank(LE, 140, None, &[(2, &sound(1, 1, 80))]),
        bank(LE, 140, Some(&w[..80]), &[]),
        full,
        index,
    ]) {
        fs::write(p, b).unwrap()
    }
    let f = d.join("new.wem");
    fs::write(&f, &w).unwrap();
    let mut ws = Workspace::open(&paths).unwrap();
    let report = ws.replace_media(7, 0, &f).unwrap();
    assert!(!report.missing_stream && !report.missing_references);
    assert_eq!(report.changed.len(), 4);
    let out = d.join("new");
    ws.save(&out).unwrap();
    let full = fs::read(out.join("streams")).unwrap();
    assert!(full.starts_with(&fs::read(out.join("index")).unwrap()));
    assert!(full.ends_with(&w));
    let mut bank = Bank::open(fs::File::open(out.join("prefix")).unwrap()).unwrap();
    let mut prefix = vec![];
    bank.read_media(7)
        .unwrap()
        .read_to_end(&mut prefix)
        .unwrap();
    assert_eq!(prefix, w[..98]);
    let mut bank = Bank::open(fs::File::open(out.join("objects")).unwrap()).unwrap();
    assert_eq!(decode(&mut bank, 0).unwrap().1.sources()[0].memory_size, 98);
}
#[test]
fn switch_view_preserves_arguments_children_and_reindexes_paths() {
    let mut b = vec![0; 4 + 1 + 32];
    b[0] = 9;
    b.extend(1u32.to_le_bytes());
    b.extend(87u32.to_le_bytes());
    b.extend([0; 22 + 1 + 4 + 4]);
    b.push(1);
    b.extend(1u32.to_le_bytes());
    b.extend(17u32.to_le_bytes());
    b.push(0);
    b.extend(24u32.to_le_bytes());
    b.push(1);
    b.extend([
        0, 0, 0, 0, 1, 0, 1, 0, 0, 0, 100, 0, 5, 0, 0, 0, 87, 0, 0, 0, 4, 0, 100, 0,
    ]);
    let c = ctx(145);
    let mut obj = Object::decode(&c, 12, &b);
    assert_eq!(obj.gap, None);
    let a = obj.analysis(&c).unwrap();
    assert_eq!(a.child_ids, [87]);
    assert_eq!(a.arguments[0].group_id, 17);
    assert_eq!(a.paths[0].values, [5]);
    let mut paths = a.paths;
    paths.push(DecisionPath {
        values: vec![7],
        audio_node_id: 87,
        weight: 8,
        probability: 45,
    });
    let out = obj
        .apply(
            &c,
            b.len(),
            &[Edit::SetDecision {
                paths: paths.clone(),
            }],
        )
        .unwrap();
    let a = Object::decode(&c, 12, &out).analysis(&c).unwrap();
    assert_eq!(a.tree_data_size, 36);
    assert_eq!(a.paths, paths)
}
#[test]
fn loop_end_is_exclusive_and_packet_bounds_are_checked() {
    let mut data = vorbis();
    let fixed = wem::fix(&data, Some((100, 850))).unwrap();
    let info = wem::inspect(&fixed[..]).unwrap();
    assert_eq!(info.loop_points, Some((100, 850)));
    assert_eq!(info.channel_config, Some(0x3102));
    assert_eq!(&fixed[48..60], &[0, 0, 0, 0, 12, 0, 0, 0, 100, 0, 46, 1]);
    data[94] = 255;
    assert!(wem::fix(&data, Some((100, 850))).is_err());
}

#[test]
fn derived_counts_cannot_be_silently_overridden() {
    let data = [1, 0, 0, 0, 1, 2, 0, 0, 0];
    let mut event = Object::decode(&ctx(145), 4, &data);
    assert!(
        event
            .apply(
                &ctx(145),
                data.len(),
                &[Edit::SetField {
                    path: "EventInitialValues/ulActionListSize".into(),
                    value: Number::Integer(0)
                }]
            )
            .is_err()
    );
    assert_eq!(event.encode(&ctx(145), data.len()).unwrap(), data);
}

#[test]
fn mixed_track_preserves_other_storage_modes_for_the_same_id() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("track.bnk");
    let mut track = vec![1, 0, 0, 0, 0, 3, 0, 0, 0];
    for stream in 0..3 {
        track.extend_from_slice(&sound(1, stream, 3)[4..18]);
    }
    fs::write(&file, bank(LE, 145, Some(b"abc"), &[(11, &track)])).unwrap();
    let f = dir.path().join("new.wem");
    fs::write(&f, [77; 30]).unwrap();
    let mut ws = Workspace::open(&[file]).unwrap();
    let r = ws.replace_media(7, 0, &f).unwrap();
    assert_eq!(r.references.len(), 1);
    let (_, obj, _) = decode(ws.bank(0).unwrap(), 0).unwrap();
    assert_eq!(
        obj.sources()
            .iter()
            .map(|s| s.memory_size)
            .collect::<Vec<_>>(),
        [30, 3, 3]
    );
}

#[test]
fn decision_branch_metadata_follows_prefix_when_siblings_move() {
    // Two groups, a weighted root, one intermediate node and a leaf.
    let mut raw = vec![
        9, 0, 0, 0, 100, 2, 0, 0, 0, 17, 0, 0, 0, 18, 0, 0, 0, 0, 0, 36, 0, 0, 0, 1,
    ];
    raw.extend([0, 0, 0, 0, 1, 0, 1, 0, 50, 0, 100, 0]);
    raw.extend([7, 0, 0, 0, 2, 0, 1, 0, 42, 0, 73, 0]);
    raw.extend([8, 0, 0, 0, 87, 0, 0, 0, 4, 0, 100, 0, 0, 0]);
    let c = ctx(145);
    let mut obj = Object::decode(&c, 15, &raw);
    assert_eq!(obj.gap, None);
    let mut paths = obj.analysis(&c).unwrap().paths;
    assert_eq!(
        obj.apply(
            &c,
            raw.len(),
            &[Edit::SetDecision {
                paths: paths.clone()
            }]
        )
        .unwrap(),
        raw
    );
    paths.push(DecisionPath {
        values: vec![3, 9],
        audio_node_id: 88,
        weight: 6,
        probability: 100,
    });
    let edited = obj
        .apply(&c, raw.len(), &[Edit::SetDecision { paths }])
        .unwrap();
    assert_eq!(&edited[32..36], &[50, 0, 100, 0]);
    assert_eq!(&edited[44..48], &[50, 0, 100, 0]);
    assert_eq!(&edited[48..60], &[7, 0, 0, 0, 4, 0, 1, 0, 42, 0, 73, 0]);
}

#[test]
fn complete_short_prefetch_is_still_prefetch_after_reopening() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let short = vorbis();
    let mut long = short.clone();
    long.resize(4094, 0);
    long[4..8].copy_from_slice(&4086u32.to_le_bytes());
    long[90..94].copy_from_slice(&4000u32.to_le_bytes());
    long[94..96].copy_from_slice(&200u16.to_le_bytes());
    fs::write(d.join("media"), bank(LE, 145, Some(&long[..800]), &[])).unwrap();
    fs::write(
        d.join("refs"),
        bank(LE, 145, None, &[(2, &sound(8, 1, 800))]),
    )
    .unwrap();
    let mut src = d.to_path_buf();
    for (name, bytes, len) in [("first", &short, 174), ("second", &long, 296)] {
        let mut ws = Workspace::open(&[src.join("media"), src.join("refs")]).unwrap();
        let f = d.join("new.wem");
        fs::write(&f, bytes).unwrap();
        let report = ws.replace_media(7, 0, &f).unwrap();
        assert!(report.problems.is_empty(), "{report:?}");
        src = d.join(name);
        ws.save(&src).unwrap();
        let mut b = Bank::open(fs::File::open(src.join("media")).unwrap()).unwrap();
        let mut saved = vec![];
        b.read_media(7).unwrap().read_to_end(&mut saved).unwrap();
        assert_eq!(saved, bytes[..len]);
        let mut refs = Bank::open(fs::File::open(src.join("refs")).unwrap()).unwrap();
        assert_eq!(
            decode(&mut refs, 0).unwrap().1.sources()[0].memory_size,
            len as u32
        );
    }
}

#[test]
fn changing_embedded_or_prefetch_id_requires_the_new_size() {
    for stream in 0..=2 {
        let data = sound(8, stream, 3);
        let mut obj = Object::decode(&ctx(145), 2, &data);
        let result = obj.apply(
            &ctx(145),
            data.len(),
            &[Edit::SetSource {
                from: 7,
                to: 42,
                memory_size: None,
            }],
        );
        assert_eq!(result.is_ok(), stream == 2);
    }
}
