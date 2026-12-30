//! 为 tools/oracle.py 生成随机对象和本库的逐字段结果，每行一个用例。
use re_sound::{
    schema::Object,
    tree::{Ctx, Endian, Value},
};

const VERSIONS: [u32; 24] = [
    112, 113, 118, 120, 122, 125, 126, 128, 129, 132, 134, 135, 136, 140, 141, 144, 145, 150, 152,
    154, 160, 168, 172, 176,
];

fn main() {
    let n: u64 = std::env::args().nth(1).map_or(32, |s| s.parse().unwrap());
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed >> 16
    };
    for version in VERSIONS {
        for kind in 1..=23 {
            for i in 0..n {
                let ctx = Ctx {
                    version,
                    endian: if i % 2 == 1 {
                        Endian::Big
                    } else {
                        Endian::Little
                    },
                    feedback: version <= 126 && i % 4 >= 2,
                };
                // 多数为 0 和小数字，才能让数量字段落在合理范围、走进各个分支。
                let mut b: Vec<u8> = (0..60 + next() % 400)
                    .map(|_| match next() % 20 {
                        0..=11 => 0,
                        12..=16 => (next() % 4) as u8,
                        17 => 1 << (next() % 8),
                        _ => next() as u8,
                    })
                    .collect();
                if i < 4 {
                    b = vec![0; 512]
                }
                let word = |v: u32| {
                    if ctx.endian == Endian::Big {
                        v.to_be_bytes()
                    } else {
                        v.to_le_bytes()
                    }
                };
                if kind == 2 {
                    b[4..8].copy_from_slice(&word(0x40001));
                }
                if kind == 3 {
                    let action = ((i % 0x38 + 1) as u16) << 8 | 3;
                    b[4..6].copy_from_slice(&if ctx.endian == Endian::Big {
                        action.to_be_bytes()
                    } else {
                        action.to_le_bytes()
                    });
                }
                if kind == if version <= 126 { 18 } else { 16 } {
                    const PLUGINS: [u32; 18] = [
                        0x640002, 0x650002, 0x660002, 0x690003, 0x6a0003, 0x6e0003, 0x730003,
                        0x760003, 0x7d0003, 0x7e0003, 0x7f0003, 0x810003, 0x870003, 0x8b0003,
                        0x8a0003, 0x940002, 0xc80002, 0x41033,
                    ];
                    if i < 36 {
                        b = vec![0; 512];
                        b[4..8].copy_from_slice(&word(PLUGINS[i as usize / 2]));
                        b[8..12].copy_from_slice(&word(320));
                    }
                }
                let mut o = Object::decode(&ctx, kind, &b);
                if i < 4 && matches!(kind, 12 | 15) {
                    let end = o.gap.as_ref().unwrap().offset;
                    b[end - 5..end - 1].copy_from_slice(&word(12));
                    o = Object::decode(&ctx, kind, &b);
                }
                if i < 4 && kind == 13 {
                    let end = b.len() - o.rest.len();
                    b[end - 34..end - 30].copy_from_slice(&word(1));
                    o = Object::decode(&ctx, kind, &b);
                }
                if o.gap.as_ref().is_some_and(|g| g.reason == "trailing bytes") && i < 4 {
                    b.truncate(b.len() - o.rest.len());
                    o = Object::decode(&ctx, kind, &b);
                }
                let mut fields = vec![];
                let _ = o.root.visit::<()>(&mut |name, _, value| {
                    let v = match value {
                        Value::Bits(v) => v.to_string(),
                        Value::Bytes(b) => b.len().to_string(),
                    };
                    fields.push(format!("{name}={v}"));
                    Ok(())
                });
                let hex: String = b.iter().map(|b| format!("{b:02x}")).collect();
                println!(
                    "{version} {} {} {kind} {} {hex} {}",
                    (ctx.endian == Endian::Big) as u8,
                    ctx.feedback as u8,
                    o.gap.as_ref().map_or("ok", |g| match g.reason {
                        "trailing bytes" => "tail",
                        "invalid variable-length number" => "var",
                        _ => "stop",
                    }),
                    fields.join(";")
                );
            }
        }
    }
}
