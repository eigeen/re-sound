//! 各对象的读取定义。函数名、字段名和版本分界与 wwiser 一致，便于逐项对照和以后同步。
//! 移植自 wwiser（ISC，Copyright (c) 2020-2026 bnnm），全文见 THIRD_PARTY.md。
mod actor;
mod chunks;
mod fx;
mod music;
mod node;
mod plugin;
mod sound;
pub use chunks::Section;

use crate::tree::{Ctx, DecodeError, DecodeResult as Result, Decoder, Node, Overflow};

/// HIRC 里的一个对象。`rest` 是定义没有覆盖或没读完的末尾字节，原样写回。
#[derive(Debug, Clone, PartialEq)]
pub struct Object {
    pub kind: u8,
    pub root: Node,
    pub rest: Vec<u8>,
    /// 没有读完的原因；空表示每个字节都有对应字段。
    pub gap: Option<DecodeError>,
}

#[derive(Debug, thiserror::Error)]
pub enum EditError {
    #[error(transparent)]
    Overflow(#[from] Overflow),
    /// 改动后的字节重新解析得到的不是同一份内容，例如改了决定后续字段是否存在的开关。
    #[error("edited object does not read back as written")]
    Inconsistent,
    /// 没有读完的对象只能改等长字段，增删内容可能让未知部分错位。
    #[error("object is only partly understood: {0}")]
    Partial(DecodeError),
}

impl Object {
    /// `body` 从对象 ID 开始，不含类型和长度。
    pub fn decode(ctx: &Ctx, kind: u8, body: &[u8]) -> Self {
        Self::decode_at(ctx, kind, body, 0)
    }
    pub fn decode_at(ctx: &Ctx, kind: u8, body: &[u8], file_offset: u64) -> Self {
        let (children, end, error) = Decoder::run(ctx, body, |d| object(d, kind));
        let mut gap = error.or_else(|| {
            (end < body.len()).then(|| DecodeError {
                version: ctx.version,
                kind,
                id: None,
                file_offset: 0,
                path: "<tail>".into(),
                offset: end,
                field: "",
                reason: "trailing bytes",
            })
        });
        if let Some(err) = &mut gap {
            err.kind = kind;
            err.id = children.first().and_then(Node::bits).map(|v| v as u32);
            err.file_offset = file_offset + err.offset as u64;
        }
        Self {
            kind,
            root: Node {
                name: "",
                body: crate::tree::Body::Object(children),
            },
            rest: body[end..].to_vec(),
            gap,
        }
    }

    /// 写回并立即重读核对。`original_len` 是改动前的长度。
    pub fn encode(
        &mut self,
        ctx: &Ctx,
        original_len: usize,
    ) -> std::result::Result<Vec<u8>, EditError> {
        let mut out = if self.gap.is_some() {
            let mut bytes = Vec::new();
            self.root.write(ctx.endian, &mut bytes)?;
            bytes
        } else {
            self.root.encode(ctx.endian)?
        };
        out.extend_from_slice(&self.rest);
        if let Some(gap) = &self.gap
            && out.len() != original_len
        {
            return Err(EditError::Partial(gap.clone()));
        }
        let base = self
            .gap
            .as_ref()
            .map_or(0, |g| g.file_offset - g.offset as u64);
        if Self::decode_at(ctx, self.kind, &out, base) != *self {
            return Err(EditError::Inconsistent);
        }
        Ok(out)
    }
}

fn object(d: &mut Decoder, kind: u8) -> Result {
    if d.v() < 112 {
        return d.fail("eHircType", "unsupported bank version");
    }
    d.id(if kind == 1 { "ulStateID" } else { "ulID" })?;
    match kind {
        1 => actor::state(d),
        2 => sound::sound_initial_values(d),
        3 => actor::action(d),
        4 => actor::event(d),
        5 => actor::random(d),
        6 => actor::switch(d),
        7 => actor::mixer(d),
        8 => fx::bus(d),
        9 => actor::layer_container(d),
        10 => music::segment(d),
        11 => music::track(d),
        12 => music::switch(d),
        13 => music::random(d),
        14 => fx::attenuation(d),
        15 => music::dialogue(d),
        16 if d.v() <= 126 => fx::bus(d),
        17 if d.v() <= 126 => fx::feedback(d),
        16..=23 => match if d.v() <= 126 { kind - 2 } else { kind } {
            16 | 17 => fx::base(d),
            18 => fx::bus(d),
            19 | 20 | 22 => fx::modulator(d),
            21 => fx::device(d),
            23 => fx::sidechain(d),
            _ => unreachable!(),
        },
        _ => d.fail("eHircType", "no definition for this object type"),
    }
}

/// parse_rtpc_graph
fn graph(d: &mut Decoder, name: &'static str, count: &'static str, n: u64) -> Result {
    d.list(name, count, n, |d| {
        d.f32("From")?;
        d.f32("To")?;
        d.u32("Interp").map(drop)
    })
}
