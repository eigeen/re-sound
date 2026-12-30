//! 各对象的读取定义。函数名、字段名和版本分界与 wwiser 一致，便于逐项对照和以后同步。
//! 移植自 wwiser（ISC，Copyright (c) 2020-2026 bnnm），全文见 THIRD_PARTY.md。
mod node;
mod sound;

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
        let (children, end, error) = Decoder::run(ctx, body, |d| object(d, kind));
        let gap = error.or_else(|| {
            (end < body.len()).then_some(DecodeError {
                offset: end,
                field: "",
                reason: "trailing bytes",
            })
        });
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
        let mut out = self.root.encode(ctx.endian)?;
        out.extend_from_slice(&self.rest);
        if let Some(gap) = &self.gap
            && out.len() != original_len
        {
            return Err(EditError::Partial(gap.clone()));
        }
        if Self::decode(ctx, self.kind, &out) != *self {
            return Err(EditError::Inconsistent);
        }
        Ok(out)
    }
}

fn object(d: &mut Decoder, kind: u8) -> Result {
    d.id("ulID")?;
    match kind {
        2 => sound::sound_initial_values(d),
        _ => d.fail("eHircType", "no definition for this object type"),
    }
}
