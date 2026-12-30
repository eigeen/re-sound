//! 有序字段树。解析只记录“依次读到了什么”，写回就是按同样顺序再写一遍，
//! 因此每个对象只需要一份读取定义（见 `schema`），读和写不会走样。
mod decode;

pub use decode::{Ctx, DecodeError, Decoder, Endian, Result as DecodeResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub enum Ty {
    U8,
    U16,
    U32,
    U64,
    S8,
    S16,
    S32,
    F32,
    F64,
    /// 指向另一个对象、音频或名字哈希的 32 位 ID。
    Id,
    /// 按属性决定是浮点还是整数的 32 位值。
    Union,
    /// 每字节 7 位、高位在前的变长整数。
    Var,
    Bytes,
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub enum Value {
    /// 原始位。浮点也按位保存，NaN 和 -0.0 写回后不变。
    Bits(u64),
    Bytes(Vec<u8>),
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct Node {
    pub name: &'static str,
    pub body: Body,
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub enum Body {
    Field {
        ty: Ty,
        value: Value,
    },
    Object(Vec<Node>),
    List(List),
    /// 长度由前面的 `size` 字段给出的一段。
    Sized {
        size: &'static str,
        children: Vec<Node>,
    },
}

#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct List {
    pub descendants: bool,
    /// 同一父节点里记录数量的字段。写回前自动更新。
    pub count: &'static str,
    /// 每一项都是 `Body::Object`。
    pub items: Vec<Node>,
    /// 按列存放时每列的字段数，如属性表先存全部 ID、再存全部值；按行存放时为空。
    pub columns: Vec<usize>,
}

#[derive(Debug, thiserror::Error)]
#[error("{field}: {value} does not fit")]
pub struct Overflow {
    field: &'static str,
    value: u64,
}

impl Node {
    pub fn field(name: &'static str, ty: Ty, bits: u64) -> Self {
        Self {
            name,
            body: Body::Field {
                ty,
                value: Value::Bits(bits),
            },
        }
    }
    pub fn children(&self) -> &[Node] {
        match &self.body {
            Body::Object(c) | Body::Sized { children: c, .. } => c,
            Body::List(l) => &l.items,
            Body::Field { .. } => &[],
        }
    }
    pub fn children_mut(&mut self) -> &mut [Node] {
        match &mut self.body {
            Body::Object(c) | Body::Sized { children: c, .. } => c,
            Body::List(l) => &mut l.items,
            Body::Field { .. } => &mut [],
        }
    }
    /// 深度优先的第一个同名节点。
    pub fn find(&self, name: &str) -> Option<&Node> {
        self.children().iter().find_map(|n| {
            if n.name == name {
                Some(n)
            } else {
                n.find(name)
            }
        })
    }
    pub fn find_mut(&mut self, name: &str) -> Option<&mut Node> {
        self.children_mut().iter_mut().find_map(|n| {
            if n.name == name {
                Some(n)
            } else {
                n.find_mut(name)
            }
        })
    }
    pub fn bits(&self) -> Option<u64> {
        match self.body {
            Body::Field {
                value: Value::Bits(v),
                ..
            } => Some(v),
            _ => None,
        }
    }
    pub fn get(&self, name: &str) -> Option<u64> {
        self.find(name)?.bits()
    }
    /// 改一个已有字段，返回是否找到。
    pub fn set(&mut self, name: &str, bits: u64) -> bool {
        match self.find_mut(name) {
            Some(Node {
                body: Body::Field { value, .. },
                ..
            }) => {
                *value = Value::Bits(bits);
                true
            }
            _ => false,
        }
    }
    pub fn list_mut(&mut self, name: &str) -> Option<&mut List> {
        match &mut self.find_mut(name)?.body {
            Body::List(l) => Some(l),
            _ => None,
        }
    }

    /// 先把数量和长度字段改成实际值，再按顺序写出。
    pub fn encode(&mut self, endian: Endian) -> Result<Vec<u8>, Overflow> {
        self.sync(endian)?;
        let mut out = Vec::new();
        self.write(endian, &mut out)?;
        Ok(out)
    }

    fn sync(&mut self, endian: Endian) -> Result<(), Overflow> {
        for child in self.children_mut() {
            child.sync(endian)?;
        }
        let children = self.children_mut();
        for i in 0..children.len() {
            let (key, value) = match &children[i].body {
                Body::List(l) if !l.count.is_empty() => {
                    fn total(items: &[Node], name: &str) -> usize {
                        items.len()
                            + items
                                .iter()
                                .filter_map(|item| item.children().iter().find(|n| n.name == name))
                                .map(|n| total(n.children(), name))
                                .sum::<usize>()
                    }
                    (
                        l.count,
                        if l.descendants {
                            total(&l.items, children[i].name)
                        } else {
                            l.items.len()
                        } as u64,
                    )
                }
                Body::Sized { size, children } => {
                    let mut out = Vec::new();
                    write_all(children, endian, &mut out)?;
                    (*size, out.len() as u64)
                }
                _ => continue,
            };
            if let Some(n) = children[..i].iter_mut().rev().find(|n| n.name == key)
                && let Body::Field {
                    value: Value::Bits(v),
                    ..
                } = &mut n.body
            {
                *v = value;
            }
        }
        Ok(())
    }

    /// 按文件中的顺序依次给出每个字段。写回和对照工具都走这里。
    pub fn visit<E>(
        &self,
        f: &mut impl FnMut(&'static str, Ty, &Value) -> Result<(), E>,
    ) -> Result<(), E> {
        match &self.body {
            Body::Field { ty, value } => f(self.name, *ty, value),
            Body::List(l) if !l.columns.is_empty() => {
                let mut start = 0;
                for n in &l.columns {
                    for item in &l.items {
                        // 解析中断时，末尾的项可能缺少后面的列。
                        for c in item.children().iter().skip(start).take(*n) {
                            c.visit(f)?;
                        }
                    }
                    start += n;
                }
                Ok(())
            }
            _ => self.children().iter().try_for_each(|n| n.visit(f)),
        }
    }

    pub(crate) fn write(&self, endian: Endian, out: &mut Vec<u8>) -> Result<(), Overflow> {
        self.visit(&mut |name, ty, value| put(name, ty, value, endian, out))
    }
}

fn write_all(nodes: &[Node], endian: Endian, out: &mut Vec<u8>) -> Result<(), Overflow> {
    nodes.iter().try_for_each(|n| n.write(endian, out))
}

fn put(
    field: &'static str,
    ty: Ty,
    value: &Value,
    endian: Endian,
    out: &mut Vec<u8>,
) -> Result<(), Overflow> {
    let v = match value {
        Value::Bytes(b) => {
            out.extend_from_slice(b);
            return Ok(());
        }
        Value::Bits(v) => *v,
    };
    let width = match ty {
        Ty::U8 | Ty::S8 => 1,
        Ty::U16 | Ty::S16 => 2,
        Ty::U64 | Ty::F64 => 8,
        Ty::Var => {
            let mut shift = (63 - (v | 1).leading_zeros()) / 7 * 7;
            while shift > 0 {
                out.push((v >> shift) as u8 & 0x7F | 0x80);
                shift -= 7;
            }
            out.push(v as u8 & 0x7F);
            return Ok(());
        }
        _ => 4,
    };
    if width < 8 && v >> (width * 8) != 0 {
        return Err(Overflow { field, value: v });
    }
    match endian {
        Endian::Little => out.extend_from_slice(&v.to_le_bytes()[..width]),
        Endian::Big => out.extend_from_slice(&v.to_be_bytes()[8 - width..]),
    }
    Ok(())
}

impl Node {
    /// Paths use slash separators. Array items are zero-based; repeated siblings use name[index].
    pub fn at_path_mut(&mut self, path: &str) -> Option<&mut Self> {
        let mut node = self;
        for segment in path.trim_start_matches('/').split('/') {
            let children = node.children_mut();
            node = if let Ok(index) = segment.parse::<usize>() {
                children.get_mut(index)?
            } else if let Some((name, index)) =
                segment.strip_suffix(']').and_then(|s| s.rsplit_once('['))
            {
                children
                    .iter_mut()
                    .filter(|c| c.name == name)
                    .nth(index.parse().ok()?)?
            } else {
                let mut found = children.iter_mut().filter(|c| c.name == segment);
                let item = found.next()?;
                if found.next().is_some() {
                    return None;
                }
                item
            };
        }
        Some(node)
    }
    /// Build formatted paths only on demand. Visit columnar lists in wire order.
    pub fn trace(&self, endian: Endian) -> Result<Vec<Trace>, Overflow> {
        fn group(
            nodes: &[Node],
            base: &str,
            range: std::ops::Range<usize>,
            out: &mut Vec<Trace>,
            e: Endian,
        ) -> Result<(), Overflow> {
            for i in range {
                let Some(n) = nodes.get(i) else { break };
                let mut path = if base.is_empty() {
                    n.name.into()
                } else {
                    format!("{base}/{}", n.name)
                };
                if nodes.iter().filter(|c| c.name == n.name).nth(1).is_some() {
                    path.push_str(&format!(
                        "[{}]",
                        nodes[..i].iter().filter(|c| c.name == n.name).count()
                    ))
                }
                match &n.body {
                    Body::Field { ty, value } => {
                        let mut raw = vec![];
                        put(n.name, *ty, value, e, &mut raw)?;
                        let offset = out.last().map_or(0, |t| t.offset + t.raw.len());
                        let display = match value {
                            Value::Bits(v) => match ty {
                                Ty::F32 => f32::from_bits(*v as u32).to_string(),
                                Ty::F64 => f64::from_bits(*v).to_string(),
                                Ty::S8 => (*v as i8).to_string(),
                                Ty::S16 => (*v as i16).to_string(),
                                Ty::S32 => (*v as i32).to_string(),
                                _ => v.to_string(),
                            },
                            Value::Bytes(b) => format!("{} bytes", b.len()),
                        };
                        out.push(Trace {
                            offset,
                            path,
                            ty: *ty,
                            raw,
                            display,
                        })
                    }
                    Body::List(l) => {
                        let mut from = 0;
                        let columns = if l.columns.is_empty() {
                            &[usize::MAX][..]
                        } else {
                            &l.columns
                        };
                        for width in columns {
                            for (index, item) in l.items.iter().enumerate() {
                                group(
                                    item.children(),
                                    &format!("{path}/{index}"),
                                    from..from + width,
                                    out,
                                    e,
                                )?;
                            }
                            from += width;
                        }
                    }
                    _ => group(n.children(), &path, 0..n.children().len(), out, e)?,
                }
            }
            Ok(())
        }
        let mut out = vec![];
        group(
            self.children(),
            "",
            0..self.children().len(),
            &mut out,
            endian,
        )?;
        Ok(out)
    }
}
#[derive(Debug)]
#[cfg_attr(feature = "serde", derive(serde::Serialize))]
pub struct Trace {
    pub offset: usize,
    pub path: String,
    pub ty: Ty,
    pub raw: Vec<u8>,
    pub display: String,
}
