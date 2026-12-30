//! 内核验证：全部 Sound 无改动逐字节一致；再对每个对象插入一个循环属性并核对只多出对应字节。
use re_sound::{
    schema::Object,
    tree::{Body, Ctx, Endian, Node, Ty},
};
use std::collections::BTreeMap;

fn main() {
    let (mut total, mut complete, mut same, mut inserted, mut looped) = (0, 0, 0, 0, 0);
    let mut gaps = BTreeMap::<String, usize>::new();
    let mut stack: Vec<_> = std::env::args()
        .skip(1)
        .map(std::path::PathBuf::from)
        .collect();
    while let Some(p) = stack.pop() {
        if p.is_dir() {
            stack.extend(std::fs::read_dir(p).unwrap().map(|e| e.unwrap().path()));
            continue;
        }
        use std::io::Read;
        let mut tag = [0; 4];
        if std::fs::File::open(&p)
            .unwrap()
            .read_exact(&mut tag)
            .is_err()
            || tag != *b"BKHD"
        {
            continue;
        }
        let b = std::fs::read(&p).unwrap();
        if b.get(..4) != Some(b"BKHD") {
            continue;
        }
        let u = |i: usize| u32::from_le_bytes(b[i..i + 4].try_into().unwrap());
        let ctx = Ctx {
            version: u(8),
            endian: Endian::Little,
            feedback: false,
        };
        let mut at = 0;
        while at + 8 <= b.len() {
            let (tag, len) = (&b[at..at + 4], u(at + 4) as usize);
            if tag == b"HIRC" {
                let mut q = at + 12;
                for _ in 0..u(at + 8) {
                    let (kind, n) = (b[q], u(q + 1) as usize);
                    let body = &b[q + 5..q + 5 + n];
                    q += 5 + n;

                    total += 1;
                    let mut o = Object::decode(&ctx, kind, body);
                    if let Some(g) = &o.gap {
                        *gaps
                            .entry(format!(
                                "v{} kind{kind} {} {}",
                                ctx.version, g.field, g.reason
                            ))
                            .or_default() += 1;
                    } else {
                        complete += 1
                    }
                    same += usize::from(o.encode(&ctx, n).is_ok_and(|x| x == body));
                    if kind != 2 {
                        continue;
                    }
                    looped += usize::from(o.root.find("NodeInitialParams").is_some_and(|n| {
                        n.children()[0].children()[1]
                            .children()
                            .iter()
                            .any(|i| i.get("pID") == Some(0x3A))
                    }));
                    let props = o
                        .root
                        .find_mut("NodeInitialParams")
                        .and_then(|n| n.list_mut("pProps"));
                    if o.gap.is_none()
                        && let Some(l) = props
                        && !l.items.iter().any(|i| i.get("pID") == Some(0x3A))
                    {
                        let i = l.items.partition_point(|i| i.get("pID") < Some(0x3A));
                        l.items.insert(
                            i,
                            Node {
                                name: "",
                                body: Body::Object(vec![
                                    Node::field("pID", Ty::U8, 0x3A),
                                    Node::field("pValue", Ty::Union, 0),
                                ]),
                            },
                        );
                        inserted += usize::from(o.encode(&ctx, n).is_ok_and(|x| x.len() == n + 5));
                    }
                }
            }
            at += 8 + len;
        }
    }
    println!(
        "objects {total} complete {complete} identical {same} already looped {looped} loop-inserted {inserted} gaps {gaps:?}"
    );
}
