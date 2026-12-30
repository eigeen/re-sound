# re-sound 架构

读写 Wwise 的 bnk 和 pck，覆盖 bank 版本 112（2014.1）到 176（2026.1）。读和写同等重要。
实现入口见 [README](../README.md)。旧接口已删除，调用方迁移见[第 5 批计划](modder-migration.md)。

## 三条规则

1. **用到哪块才读哪块。** 打开文件只读各段的标签和长度；容器层换音频不碰 HIRC；看一个对象只解析这一个。某一块坏了，只有访问它的调用失败。
2. **一种对象只有一份定义。** 定义只描述怎么读，写回由通用代码完成。不再有第二套手写偏移。
3. **没改的字节原样写回。** 没改的段和对象直接拷贝，不重新生成；读不懂的内容保留原字节。

## 分层

```text
cli          参数、JSON 输出、落盘
workspace    一组文件：事件关系、跨文件替换音频、同步引用
edit         对象改动：属性、音源、循环、时长、提示点
schema       各对象的读取定义（移植自 wwiser）   props  属性编号表
tree         有序字段树：读、写、数量和长度自动更新
container    bnk 的段、音频索引和数据；pck 的各张表
wem          wem 文件头：声道、样本数、循环点、首个音频包
```

上层依赖下层，反过来不行。`container` 不依赖 `tree` 和 `schema`，这保证了换音频与 HIRC 无关。

## container：分块读写

```rust
let mut bank = Bank::open(reader)?;              // 只扫段的标签、长度、位置
bank.header()?;                                  // 版本、ID、对齐
bank.media()?;                                   // 只读 DIDX，是否预取另用 bank.is_prefetch(id)? 查询
bank.read_media(id)?;                            // 只读这一条，返回 Read
bank.replace_media(id, Media::File(path))?;      // 登记改动，返回 { id, old_len, new_len }
bank.add_media(..)?;  bank.remove_media(id)?;
bank.objects()?;                                 // 只扫 HIRC 的类型、ID、位置
bank.object_bytes(index)?;
bank.set_object_bytes(index, bytes)?;
bank.save(&mut writer)?;                         // 没改的部分从原文件流式拷贝
```

- `Bank` 持有 `Read + Seek` 和一份改动记录，不把整个文件读进内存；`Package`（pck）同形，多一个语言编号。
- 对象用在文件中的序号定位；按 ID 查可能得到多个，由调用方选，不替它猜。
- 段的标签和长度读到一半出错，前面的段仍可用，错误记在文件信息里；要保存时才报错。
- 大小端从 BKHD 或 AKPK 头判断，存在 `Bank` 里往下传。
- 加密的 BKHD（版本号明显异常）报“不支持加密 bank”。
- 改动音频后按原顺序重排 DATA。对齐取 BKHD 的 `uAlignment`；版本 134 及以前没有这个字段，取现有偏移和 DATA 起点共同满足的最大 2 的幂，封顶 4096，没有音频时用 16。DATA 起点靠调整 BKHD 末尾的填充对齐。
- pck 的四张表（语言、bank、音频、外部音频）都能读写，前三张的 ID 是 32 位，外部音频是 64 位。任何一张改动后，其余表的偏移一起重算。
- “是否只是开头一段”的唯一判断：RIFF 头写的长度大于实际存的长度。不看 HIRC。

## tree：一份定义，读写都行

解析的结果是按读取顺序排列的字段，写回就是照顺序再写一遍。节点四种：

| 节点 | 含义 | 写回时 |
|---|---|---|
| 字段 | 名字、类型、原始位 | 按类型和大小端写出。浮点存原始位，NaN 不变 |
| 对象 | 一组子节点 | 依次写出 |
| 列表 | 若干项，记着数量字段的名字 | 先把数量改成实际项数；按列存放的（属性表先存全部 ID 再存全部值）按列写 |
| 定长段 | 记着长度字段的名字 | 先把长度改成实际值 |

所以插入一个属性就是往列表里加一项，不用管数量、长度和偏移。

**改完必须重读。** `Object::encode` 写出后立即用同一份定义再解析，结果和内存里的不一致就报错。它能拦下的情况：改了决定后续字段是否存在的开关、两个列表共用一个数量却只改了一个。只重读这一个对象，不涉及整个 bank。

**没读完的对象**（定义缺失或数据异常）保留剩余字节和原因，可以改已读到的等长字段，不能增删。音源在 Sound 和 MusicTrack 的最前面，因此后半段读不懂也不影响同步音频大小。

## schema：照搬 wwiser

- 一个 wwiser 函数对应一个 Rust 函数，注释写原函数名；字段名和 `version <=` 的分界原样保留。这样上游更新时能直接对着改，也能自动对照。
- 对应关系：

| wwiser | re-sound |
|---|---|
| `obj.U8x / u8i` | `d.u8`；`u32 / U32` 为 `d.u32`，其余同理 |
| `obj.tid / sid` | `d.id` |
| `obj.uni / var` | `d.union / d.var` |
| `obj.gap / str` | `d.bytes` |
| `obj.node(..)` | `d.node(name, \|d\| ..)` |
| `for elem in obj.list(..)` | `d.list(name, 数量字段, n, ..)` |
| `.preload()` 后分几次循环 | `d.columns(name, 数量字段, n, &[(字段数, ..)])` |
| `obj.omax(size)` 加 `consume()` | `d.sized(name, 长度字段, n, ..)`，没读完的用 `d.bytes` 收尾 |
| `for _ in range(n): obj.tid(..)` | 也写成 `d.list`，否则没法增删 |
| `cls.CAkClass__xxx` 回调 | 直接调用对应函数，公共函数差异用参数传 |
| `.fmt(..)`、`.bit(..)`、`.fnv(..)` | 不进定义。要用的枚举和位在 `edit` 或 JSON 输出里解释 |

- 三处不照搬，需要单独设计：
  - **决策树**（`AkDecisionTree`）：文件里是平铺数组，父节点用序号指向子节点。按平铺列表存，树形只作为读取视图；增删节点由 `edit` 重排序号。
  - **音乐播放列表**：数量字段是整棵树的节点总数，每个节点另记子节点数。存成嵌套列表，给 `List` 的数量加一种“含全部后代”的算法。
  - **长度算出来的列表**（如决策树的节点数等于长度除以 12）：放在定长段里，列表不带数量字段。
- 只搬 112 及以后的分支。更早的版本容器层照常可用，对象不解析。手柄震动数据只在 126 及以前，由文件头的标志决定，已在 `Ctx` 里。
- 比 176 更新的版本按 176 的定义尝试，读不完的按“没读完”处理；输出里标明版本未知。
- 总战争系列的自定义版本、个别游戏的错误 bank 不做特判。
- `props.rs` 放各版本的属性编号、名字和值类型（浮点、整数、对象 ID），取自 `wdefs.py`。用名字查编号，例如循环在 140 是 `0x3A`、在 150 是 `0x54`，不在别处写死。

## edit：对象改动

```rust
pub enum Edit {
    SetProp { prop: Prop, value: PropValue },   // 没有就插入，按编号排序
    RemoveProp { prop: Prop },
    SetLoop { count: u32 },                     // 0 为无限；Sound 写属性，随机容器写自己的字段
    SetSource { from: u32, to: u32, memory_size: Option<u32> },
    SetDuration { ms: f64 },
    SetCues { entry: f64, exit: f64 },
    SetField { path: String, value: Number },   // 已有数值字段，派生计数由列表维护
    SetDecision { paths: Vec<DecisionPath> },
}
```

- 一个对象上的多个改动一起执行、一起核对，失败则这个对象不变。
- 新增操作时只写在这里，用字段名访问树，不出现字节偏移。

## workspace：一组文件

游戏常把引用和音频分在两个 bank，流式音频又在 pck 里。替换音频时把相关文件一起给它：

```rust
let mut ws = Workspace::open(&paths)?;           // 单个文件打不开记在 problems，其余照用
let report = ws.replace_media(id, language, path)?;
ws.events()?;                                    // 事件 → 对象 → 音频 → 所在文件
ws.edit(object_ref, &edits)?;
ws.save(out_dir)?;                               // 只写有改动的文件，文件名不变
```

`replace_media` 依次做：

1. 先按需读取 Sound 和 MusicTrack 的引用类型，辨认已经装下完整短音频的预取条目，再替换存着这条音频的 bank 和 pck。bank 里只存开头一段的，从新文件截取，长度与原来相同；原长度装不下文件头和首个音频包时才加长。
2. 更新引用对象里的 `uInMemoryMediaSize`，只重写实际存入长度与引用大小不一致的对象。
3. 返回结果：写了哪些文件、改了哪些引用、哪些对象读不懂、是否缺少流式文件或引用文件。

第 1 步成功就能保存，第 2 步有读不懂的对象只列在结果里，不让整个替换失败。

## wem

读声道配置、采样率、样本数、循环点、首个音频包位置。另提供 `fix`，把开源编码器的产物改成 Wwise 的写法：声道配置、解码内存、`smpl` 段和 Vorbis 循环字段。算法已和 Wwise 2025.1.9 的输出逐项对过，原型见交接目录的 `wem_fix.py`。不做编码和解码。

## CLI

```text
re-sound info FILE...                          版本、各段、数量、读不懂的内容
re-sound media FILE... [--id N]                音频清单
re-sound events FILE... [--id N] [--media N]   事件与音频的对应关系，两个方向都能查
re-sound objects BANK [--kind K]               对象清单，不解析内容
re-sound object BANK ID [--index N] [--trace]  单个对象或按文件顺序显示字段和剩余字节
re-sound extract FILE... --out DIR [--id N]
re-sound replace FILE... --media ID[:LANG]=NEW.wem ... --out DIR
re-sound edit BANK --edits EDITS.json --out DIR
re-sound index PCK --out FILE                  完整 pck 生成只有表的 pck
re-sound wem info FILE...
re-sound wem fix IN OUT [--loop START:END]     END 不含
```

- 加 `--json` 输出一个 JSON 对象；失败时 `{"error":{"code","message"}}`，退出码非 0。`EDITS.json` 是 `[{"object":ID,"edits":[..]}]`，格式与 `Edit` 一致。
- 每次查询、替换都能只取需要的部分，调用方不必拿到整个 bank。
- 输出写到新目录，已有同名文件时报错；中途失败删除写了一半的文件。

## 错误

- 库的错误带位置：文件、段或对象 ID、偏移、字段名、原因。
- 只有三类情况让整个操作失败：文件不是 bnk/pck、要改的目标不存在或读不出、写盘失败。其余进结果里的 `problems`。

## 怎么保证正确

| 手段 | 查什么 |
|---|---|
| `tools/oracle.py` | 用随机字节让 wwiser 和本库同时解析，逐字段比名字、顺序和值。覆盖每个版本、两种字节序、每种对象，不需要游戏样本 |
| 真实样本 | 不改动时逐字节一致；每个对象都读完；插入再删除一个属性能还原 |
| 坏数据 | HIRC 截断、内容随机时，音频仍能列出、替换、保存，HIRC 段字节不变 |

24 个版本、23 种对象及大小端的 1104 种组合各有可读完的基础用例，复杂分支未穷举。真实样本覆盖 v140、v145。

没有证明的：改动后的 bank 在游戏里能否正常播放，要进游戏试。
