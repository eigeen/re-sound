use super::{Body, List, Node, Ty, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Endian {
    Little,
    Big,
}

/// 决定对象布局的全部外部条件，取自文件头。
#[derive(Debug, Clone, Copy)]
pub struct Ctx {
    pub version: u32,
    pub endian: Endian,
    /// 版本 126 及更早：对象末尾带手柄震动数据。
    pub feedback: bool,
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
#[error(
    "bank v{version} kind {kind} id {id:?} at file {file_offset:#x} object {offset:#x} {path}: {reason}"
)]
pub struct DecodeError {
    pub version: u32,
    pub kind: u8,
    pub id: Option<u32>,
    pub file_offset: u64,
    pub path: String,
    pub offset: usize,
    pub field: &'static str,
    pub reason: &'static str,
}

impl DecodeError {
    fn inside(mut self, name: &str) -> Self {
        if !name.is_empty() {
            self.path = format!("{name}/{}", self.path)
        }
        self
    }
}

/// 读到的每个字段都追加到当前节点。中途失败时，已读到的部分仍保留。
pub struct Decoder<'a> {
    pub ctx: &'a Ctx,
    data: &'a [u8],
    pos: usize,
    nodes: Vec<Node>,
}

/// 一列的字段数和读取方法。
pub type Column<'f, 'a> = (usize, &'f dyn Fn(&mut Decoder<'a>) -> Result);

pub type Result<T = ()> = std::result::Result<T, DecodeError>;

impl<'a> Decoder<'a> {
    /// 返回读到的字段、停下的位置，以及没读完的原因。
    pub fn run(
        ctx: &'a Ctx,
        data: &'a [u8],
        schema: impl FnOnce(&mut Self) -> Result,
    ) -> (Vec<Node>, usize, Option<DecodeError>) {
        let mut d = Self {
            ctx,
            data,
            pos: 0,
            nodes: Vec::new(),
        };
        let error = schema(&mut d).err();
        (d.nodes, d.pos, error)
    }
    pub fn v(&self) -> u32 {
        self.ctx.version
    }
    pub fn fail<T>(&self, field: &'static str, reason: &'static str) -> Result<T> {
        Err(DecodeError {
            version: self.ctx.version,
            kind: 0,
            id: None,
            file_offset: self.pos as u64,
            path: field.into(),
            offset: self.pos,
            field,
            reason,
        })
    }
    fn take(&mut self, name: &'static str, n: usize) -> Result<&'a [u8]> {
        match self.data[self.pos..].get(..n) {
            Some(b) => {
                self.pos += n;
                Ok(b)
            }
            None => self.fail(name, "past end of object"),
        }
    }
    fn num(&mut self, name: &'static str, ty: Ty, width: usize) -> Result<u64> {
        let b = self.take(name, width)?;
        let add = |v, b: &u8| v << 8 | u64::from(*b);
        let v = match self.ctx.endian {
            Endian::Little => b.iter().rev().fold(0, add),
            Endian::Big => b.iter().fold(0, add),
        };
        self.nodes.push(Node::field(name, ty, v));
        Ok(v)
    }
    pub fn u8(&mut self, name: &'static str) -> Result<u64> {
        self.num(name, Ty::U8, 1)
    }
    pub fn u16(&mut self, name: &'static str) -> Result<u64> {
        self.num(name, Ty::U16, 2)
    }
    pub fn s16(&mut self, name: &'static str) -> Result<u64> {
        self.num(name, Ty::S16, 2)
    }
    pub fn u32(&mut self, name: &'static str) -> Result<u64> {
        self.num(name, Ty::U32, 4)
    }
    pub fn s32(&mut self, name: &'static str) -> Result<u64> {
        self.num(name, Ty::S32, 4)
    }
    pub fn f32(&mut self, name: &'static str) -> Result<u64> {
        self.num(name, Ty::F32, 4)
    }
    pub fn f64(&mut self, name: &'static str) -> Result<u64> {
        self.num(name, Ty::F64, 8)
    }
    pub fn id(&mut self, name: &'static str) -> Result<u64> {
        self.num(name, Ty::Id, 4)
    }
    pub fn union(&mut self, name: &'static str) -> Result<u64> {
        self.num(name, Ty::Union, 4)
    }
    pub fn s8(&mut self, name: &'static str) -> Result<u64> {
        self.num(name, Ty::S8, 1)
    }
    pub fn remaining(&self) -> usize {
        self.data.len() - self.pos
    }
    pub fn peek_u32(&self) -> Option<u32> {
        let b = self.data.get(self.pos..self.pos + 4)?.try_into().ok()?;
        Some(match self.ctx.endian {
            Endian::Little => u32::from_le_bytes(b),
            Endian::Big => u32::from_be_bytes(b),
        })
    }
    pub fn stz(&mut self, name: &'static str) -> Result {
        match self.data[self.pos..].iter().position(|&b| b == 0) {
            Some(i) if std::str::from_utf8(&self.data[self.pos..self.pos + i]).is_ok() => {
                self.bytes(name, i + 1)
            }
            Some(_) => self.fail(name, "invalid UTF-8 string"),
            None => self.fail(name, "unterminated string"),
        }
    }
    pub fn var(&mut self, name: &'static str) -> Result<u64> {
        let start = self.pos;
        let mut v = 0u64;
        loop {
            let Some(&b) = self.data.get(self.pos) else {
                self.pos = start;
                return self.fail(name, "past end of object");
            };
            self.pos += 1;
            v = v << 7 | u64::from(b & 0x7F);
            if b & 0x80 == 0 {
                break;
            }
            // 前导 0x80 或超过 5 字节都不是正常编码，重写会改变字节。
            if v == 0 || self.pos - start >= 5 {
                self.pos = start;
                return self.fail(name, "invalid variable-length number");
            }
        }
        self.nodes.push(Node::field(name, Ty::Var, v));
        Ok(v)
    }
    pub fn bytes(&mut self, name: &'static str, n: usize) -> Result {
        let b = self.take(name, n)?.to_vec();
        self.nodes.push(Node {
            name,
            body: Body::Field {
                ty: Ty::Bytes,
                value: Value::Bytes(b),
            },
        });
        Ok(())
    }

    fn scope(&mut self, f: impl FnOnce(&mut Self) -> Result) -> (Vec<Node>, Result) {
        let outer = std::mem::take(&mut self.nodes);
        let result = f(self);
        (std::mem::replace(&mut self.nodes, outer), result)
    }
    pub fn node(&mut self, name: &'static str, f: impl FnOnce(&mut Self) -> Result) -> Result {
        let (children, result) = self.scope(f);
        self.nodes.push(Node {
            name,
            body: Body::Object(children),
        });
        result.map_err(|e| e.inside(name))
    }
    /// `size` 是刚读到的长度字段名，`n` 是它的值。未知内容用 `bytes` 收尾。
    pub fn sized(
        &mut self,
        name: &'static str,
        size: &'static str,
        n: u64,
        f: impl FnOnce(&mut Self, usize) -> Result,
    ) -> Result {
        let n = n as usize;
        if n > self.data.len() - self.pos {
            return self.fail(name, "size past end of object");
        }
        let (outer, end) = (self.data, self.pos + n);
        self.data = &outer[..end];
        let (children, mut result) = self.scope(|d| f(d, n));
        self.data = outer;
        self.nodes.push(Node {
            name,
            body: Body::Sized { size, children },
        });
        if result.is_ok() && self.pos != end {
            result = self.fail(name, "size mismatch");
        }
        result.map_err(|e| e.inside(name))
    }
    /// 每项至少占一字节。数量还没有核对过，不能按它预留内存或空转。
    fn check_count(&self, name: &'static str, n: u64) -> Result {
        if n > (self.data.len() - self.pos) as u64 {
            return self.fail(name, "count past end of object");
        }
        Ok(())
    }
    /// 按行存放的列表。`count` 是刚读到的数量字段名，`n` 是它的值。
    pub fn list(
        &mut self,
        name: &'static str,
        count: &'static str,
        n: u64,
        mut f: impl FnMut(&mut Self) -> Result,
    ) -> Result {
        self.check_count(name, n)?;
        let (items, result) = self.scope(|d| {
            (0..n).try_for_each(|_| {
                d.node("", &mut f)
                    .map_err(|e| e.inside(&format!("[{}]", d.nodes.len() - 1)))
            })
        });
        self.nodes.push(Node {
            name,
            body: Body::List(List {
                count,
                descendants: false,
                items,
                columns: vec![],
            }),
        });
        result.map_err(|e| e.inside(name))
    }
    /// A length-delimited list terminated by a schema condition (decision leaves).
    pub fn until(
        &mut self,
        name: &'static str,
        mut f: impl FnMut(&mut Self) -> Result<bool>,
    ) -> Result {
        let (items, result) = self.scope(|d| {
            loop {
                let mut more = false;
                let start = d.pos;
                d.node("", |d| {
                    more = f(d)?;
                    Ok(())
                })
                .map_err(|e| e.inside(&format!("[{}]", d.nodes.len() - 1)))?;
                if !more {
                    return Ok(());
                }
                if d.pos == start {
                    return d.fail(name, "empty item");
                }
            }
        });
        self.nodes.push(Node {
            name,
            body: Body::List(List {
                count: "",
                descendants: false,
                items,
                columns: vec![],
            }),
        });
        result.map_err(|e| e.inside(name))
    }
    /// The outer count includes descendants. Inner counts remain direct child counts.
    pub fn recursive_list(
        &mut self,
        name: &'static str,
        count: &'static str,
        f: impl FnMut(&mut Self) -> Result,
    ) -> Result {
        let result = self.list(name, count, 1, f);
        if let Some(Node {
            body: Body::List(list),
            ..
        }) = self.nodes.last_mut()
        {
            list.descendants = true;
        }
        result
    }
    /// 按列存放的列表：先是每一项的第一列，再是每一项的第二列。
    /// 每列写明字段数，列表为空时也要知道，之后才能插入。
    pub fn columns(
        &mut self,
        name: &'static str,
        count: &'static str,
        n: u64,
        columns: &[Column<'_, 'a>],
    ) -> Result {
        self.check_count(name, n)?;
        let mut items: Vec<Vec<Node>> = vec![vec![]; n as usize];
        let mut result = Ok(());
        'read: for (_, column) in columns {
            for (idx, item) in items.iter_mut().enumerate() {
                let (fields, r) = self.scope(|d| column(d));
                item.extend(fields);
                if r.is_err() {
                    result = r.map_err(|e| e.inside(&format!("[{idx}]")));
                    break 'read;
                }
            }
        }
        let widths = columns.iter().map(|(width, _)| *width).collect();
        let items = items
            .into_iter()
            .map(|c| Node {
                name: "",
                body: Body::Object(c),
            })
            .collect();
        self.nodes.push(Node {
            name,
            body: Body::List(List {
                count,
                descendants: false,
                items,
                columns: widths,
            }),
        });
        result.map_err(|e| e.inside(name))
    }
}
