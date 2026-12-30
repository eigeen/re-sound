use re_sound::{
    bnk::{hirc::HircEntryPayload, *},
    pck::*,
};
use std::io::{Cursor, Read};

fn section(magic: [u8; 4], data: Vec<u8>) -> RawSection {
    RawSection {
        magic,
        section_length: data.len() as u32,
        data,
    }
}
fn bank(v: u32) -> BnkRaw {
    let mut header = vec![0; 40];
    header[..4].copy_from_slice(&v.to_le_bytes());
    header[12] = 32;
    BnkRaw {
        sections: vec![section(*b"BKHD", header), section(*b"XTRA", vec![9, 7, 1])],
    }
}
fn bytes(b: &BnkRaw) -> Vec<u8> {
    let mut w = Cursor::new(vec![]);
    b.write_to(&mut w).unwrap();
    w.into_inner()
}
fn deep_roundtrip(b: &BnkRaw) {
    let mut out = Cursor::new(vec![]);
    BnkDeep::parse_from_raw(b)
        .unwrap()
        .write_to(&mut out)
        .unwrap();
    assert_eq!(out.into_inner(), bytes(b))
}
fn hirc(items: &[(u8, u32, &[u8])]) -> RawSection {
    let mut data = (items.len() as u32).to_le_bytes().to_vec();
    for (kind, id, body) in items {
        data.push(*kind);
        data.extend((body.len() as u32 + 4).to_le_bytes());
        data.extend(id.to_le_bytes());
        data.extend_from_slice(body);
    }
    section(*b"HIRC", data)
}

#[test]
fn failing_objects_are_bounded_and_unknown_versions_are_opaque() {
    for v in [140, 145, 999] {
        let mut b = bank(v);
        b.sections.push(hirc(&[
            (2, 1, &[0]),
            (21, 2, &[9, 8]),
            (3, 3, &[255]),
            (4, 4, &[1, 42, 0, 0, 0]),
        ]));
        let items = b.parse_hirc().unwrap();
        assert_eq!(items.len(), 4);
        assert!(matches!(items[0].payload, HircEntryPayload::Unknown(_)));
        assert_eq!(
            matches!(&items[3].payload,HircEntryPayload::Event{action_ids} if action_ids==&[42]),
            v != 999
        );
        deep_roundtrip(&b);
    }
}

#[test]
fn absolute_alignment_and_opaque_padding() {
    let mut b = bank(145);
    b.add_wem(WemData {
        id: 2,
        data: vec![9; 5],
    })
    .unwrap();
    b.add_wem(WemData {
        id: 1,
        data: vec![7; 35],
    })
    .unwrap();
    let raw = bytes(&b);
    let start = raw.windows(4).position(|w| w == b"DATA").unwrap() + 8;
    assert_eq!(start % 32, 0);
    assert_eq!(&raw[start + 64..start + 69], &[9; 5]);
    deep_roundtrip(&b);
    b.sections
        .iter_mut()
        .find(|s| s.magic == *b"DATA")
        .unwrap()
        .data[45] = 123;
    deep_roundtrip(&b);
    let before = bytes(&b);
    assert!(
        b.add_wem(WemData {
            id: 1,
            data: vec![]
        })
        .is_err()
    );
    assert_eq!(bytes(&b), before);
    b.remove_wem(1).unwrap();
    assert_eq!(b.extract_wem_data().unwrap()[0].data, [9; 5]);
    assert_eq!(b.sections.last().unwrap().data, [9, 7, 1]);
}

#[test]
fn source_sizes_and_clip_ids_follow_edits() {
    let mut b = bank(140);
    let mut track = vec![
        0, 1, 0, 0, 0, 1, 0, 4, 0, 1, 9, 0, 0, 0, 2, 0, 0, 0, 0, 1, 0, 0, 0,
    ];
    track.extend([0; 44]);
    track[27] = 9;
    b.sections.push(hirc(&[(11, 1, &track)]));
    b.add_wem(WemData {
        id: 9,
        data: vec![1, 2],
    })
    .unwrap();
    b.replace_prefetch(9, &[8, 7, 6, 5, 4], 3).unwrap();
    assert_eq!(b.extract_wem_data().unwrap()[0].data, [8, 7, 6]);
    assert_eq!(b.objects().unwrap()[0].sources[0].memory_size, 3);
    b.edit_object(
        1,
        Edit::Source {
            from: 9,
            to: 11,
            memory_size: 7,
        },
    )
    .unwrap();
    let body = &b.sections.last().unwrap().data[13..];
    assert_eq!((body[10], body[14], body[27]), (11, 7, 11));
}
#[test]
fn volume_in_a_multi_property_bundle_changes_only_its_value() {
    let mut b = bank(145);
    let mut node = vec![0; 14];
    node.extend([2, 1, 0, 12, 34, 56, 78]);
    node.extend((-3f32).to_le_bytes());
    node.extend([0, 99, 98]);
    b.sections.push(hirc(&[(6, 8, &node)]));
    b.edit_object(8, Edit::VolumeDb(-8.0)).unwrap();
    node[21..25].copy_from_slice(&(-8f32).to_le_bytes());
    assert_eq!(b.sections[2].data, hirc(&[(6, 8, &node)]).data);
}
fn package() -> Vec<u8> {
    let mut p = Cursor::new(vec![]);
    PckHeader {
        header_length: 0,
        unk2: 1,
        string_table: vec![
            PckString {
                index: 0,
                value: "sfx".into(),
            },
            PckString {
                index: 1,
                value: "en".into(),
            },
        ],
        bnk_table_data: vec![0],
        unk_struct_data: vec![0],
        wem_entries: vec![
            PckWemEntry {
                id: 5,
                one: 16,
                length: 3,
                offset: 8,
                language_id: 0,
            },
            PckWemEntry {
                id: 5,
                one: 16,
                length: 2,
                offset: 9,
                language_id: 1,
            },
        ],
    }
    .write_to(&mut p)
    .unwrap();
    let mut data = p.into_inner();
    data.resize(128, 77);
    data.extend([1, 2, 3]);
    data.resize(144, 0);
    data.extend([4, 5]);
    data
}
#[test]
fn block_offsets_language_selection_and_truncation() {
    let raw = package();
    let mut p = Pck::from_reader(Cursor::new(&raw)).unwrap();
    let mut copy = vec![];
    p.write_to(&mut copy).unwrap();
    assert_eq!(copy, raw);
    let mut out = vec![];
    p.repack(
        &mut out,
        &[
            PckEdit::Replace {
                id: 5,
                language: 0,
                data: Media::Bytes(&[6; 35]),
            },
            PckEdit::Add {
                id: 9,
                language: 0,
                data: Media::Bytes(&[88]),
            },
        ],
    )
    .unwrap();
    let mut p = Pck::from_reader(Cursor::new(out)).unwrap();
    assert_eq!(p.validate().unwrap(), PackageState::Complete);
    let mut buf = vec![];
    p.wem_reader(1).unwrap().read_to_end(&mut buf).unwrap();
    assert_eq!(buf, [4, 5]);
    let mut out = vec![];
    p.repack(&mut out, &[PckEdit::Remove { id: 5, language: 1 }])
        .unwrap();
    assert_eq!(
        Pck::from_reader(Cursor::new(out))
            .unwrap()
            .header()
            .wem_entries
            .len(),
        2
    );
    assert!(
        Pck::from_reader(Cursor::new(&raw[..145]))
            .unwrap()
            .validate()
            .is_err()
    );
}

#[test]
fn play_events_resolve_across_files_and_ignore_stop_actions() {
    use re_sound::catalog::Catalog;
    use std::path::Path;
    let mut event = bank(145);
    event.sections.push(hirc(&[
        (4, 10, &[2, 11, 0, 0, 0, 12, 0, 0, 0]),
        (3, 11, &[3, 4, 13, 0, 0, 0, 0, 0, 0]),
        (3, 12, &[3, 1, 15, 0, 0, 0, 0, 0, 0]),
    ]));
    let mut sound = vec![0; 48];
    sound[0] = 1;
    sound[5] = 7;
    sound[9] = 3;
    sound[23] = 13;
    let mut other = sound.clone();
    other[23] = 0;
    let mut nodes = bank(145);
    nodes
        .sections
        .push(hirc(&[(5, 13, &[0; 34]), (2, 14, &sound), (2, 15, &other)]));
    let mut media = bank(145);
    media
        .add_wem(WemData {
            id: 7,
            data: vec![1, 2, 3],
        })
        .unwrap();
    let mut index = Catalog::default();
    for (path, b) in [("events", &event), ("objects", &nodes), ("audio", &media)] {
        index.add_bank(Path::new(path), b).unwrap()
    }
    let rows = index.event_media();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        (rows[0].event_id, rows[0].sound_id, rows[0].source.id),
        (10, 14, 7)
    );
    assert_eq!(rows[0].locations[0].file, Path::new("audio"));
}

#[test]
fn legacy_data_list_resizing_syncs_embedded_but_not_streamed_sizes() {
    for v in [140, 145] {
        let mut b = bank(v);
        let mut sound = vec![0; 48];
        sound[0] = 1;
        sound[5] = 7;
        sound[9] = 3;
        let mut stream = sound.clone();
        stream[4] = 2;
        stream[9] = 0;
        b.sections.push(hirc(&[(2, 14, &sound), (2, 15, &stream)]));
        b.add_wem(WemData {
            id: 7,
            data: vec![1, 2, 3],
        })
        .unwrap();
        let mut deep = BnkDeep::parse_from_raw(&b).unwrap();
        for s in &mut deep.sections {
            if let SectionPayload::Data { data_list } = &mut s.payload {
                data_list[0].resize(4097, 9)
            }
        }
        let mut w = Cursor::new(vec![]);
        deep.write_to(&mut w).unwrap();
        w.set_position(0);
        let b = BnkRaw::read_from(&mut w).unwrap();
        let nodes = b.objects().unwrap();
        assert_eq!(nodes[0].sources[0].memory_size, 4097);
        assert_eq!(nodes[1].sources[0].memory_size, 0);
    }
}

#[test]
fn header_only_requires_all_missing_payloads() {
    let mut full = Pck::from_reader(Cursor::new(package())).unwrap();
    let mut bytes = vec![];
    full.write_index(&mut bytes).unwrap();
    let mut p = Pck::from_reader(Cursor::new(bytes)).unwrap();
    assert_eq!(p.validate().unwrap(), PackageState::HeaderOnly);
    assert!(!p.has_data());
    let edits = [
        PckEdit::Replace {
            id: 5,
            language: 0,
            data: Media::Bytes(b"audio"),
        },
        PckEdit::Remove { id: 5, language: 1 },
    ];
    let mut out = vec![];
    assert!(p.repack(&mut out, &edits[..1]).is_err());
    assert!(out.is_empty());
    p.repack(&mut out, &edits).unwrap();
    let mut rebuilt = Pck::from_reader(Cursor::new(out)).unwrap();
    assert_eq!(rebuilt.validate().unwrap(), PackageState::Complete);
    let mut data = vec![];
    rebuilt
        .wem_reader(0)
        .unwrap()
        .read_to_end(&mut data)
        .unwrap();
    assert_eq!(data, b"audio");
}
