#![allow(dead_code)]
use re_sound::container::Endian;
pub fn chunk(out: &mut Vec<u8>, e: Endian, name: &[u8; 4], data: &[u8]) {
    out.extend(name);
    out.extend(e.bytes(data.len() as u32));
    out.extend(data)
}
pub fn bank(e: Endian, v: u32, media: Option<&[u8]>, objects: &[(u8, &[u8])]) -> Vec<u8> {
    let mut b = vec![];
    let mut h = [v, 1, 0, 16, 42]
        .into_iter()
        .flat_map(|n| e.bytes(n))
        .collect::<Vec<_>>();
    if v > 141 {
        h.resize(40, 0)
    }
    if media.is_some() {
        while !(h.len() + 24 + if v >= 173 { 16 } else { 12 }).is_multiple_of(16) {
            h.push(0)
        }
    }
    chunk(&mut b, e, b"BKHD", &h);
    if let Some(m) = media {
        let mut idx = [7, 0, m.len() as u32]
            .into_iter()
            .flat_map(|n| e.bytes(n))
            .collect::<Vec<_>>();
        if v >= 173 {
            idx.extend(e.bytes(777))
        }
        chunk(&mut b, e, b"DIDX", &idx);
        let mut padded = m.to_vec();
        padded.extend([0x81; 16]);
        chunk(&mut b, e, b"DATA", &padded);
    }
    if !objects.is_empty() {
        let mut h = e.bytes(objects.len() as u32).to_vec();
        for (kind, obj) in objects {
            h.push(*kind);
            h.extend(e.bytes(obj.len() as u32));
            h.extend(*obj)
        }
        chunk(&mut b, e, b"HIRC", &h)
    }
    b
}
pub fn package(e: Endian) -> Vec<u8> {
    let mut p = b"AKPK".to_vec();
    for n in [36, 1, 4, 4, 4, 4, 0, 0, 0, 0] {
        p.extend(e.bytes(n))
    }
    p
}
pub fn sound(id: u32, stream: u8, len: u32) -> Vec<u8> {
    let mut s = id.to_le_bytes().to_vec();
    s.extend(0x40001u32.to_le_bytes());
    s.push(stream);
    s.extend(7u32.to_le_bytes());
    s.extend(len.to_le_bytes());
    s.push(0);
    s.extend([0; 33]);
    s
}
