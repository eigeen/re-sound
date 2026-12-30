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
    let n: u64 = std::env::args().nth(1).map_or(400, |s| s.parse().unwrap());
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed >> 16
    };
    for version in VERSIONS {
        for i in 0..n {
            let ctx = Ctx {
                version,
                endian: if i % 4 == 3 {
                    Endian::Big
                } else {
                    Endian::Little
                },
                feedback: version <= 126 && i % 2 == 1,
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
            // 插件参数由另一批移植，这里只用普通编码音源。
            b[4..8].copy_from_slice(&if ctx.endian == Endian::Big {
                [0, 4, 0, 1]
            } else {
                [1, 0, 4, 0]
            });
            let o = Object::decode(&ctx, 2, &b);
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
                "{version} {} {} 2 {} {hex} {}",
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
