# re-sound

Rust 库和命令行工具，分块读写 Wwise SoundBank、File Package 和 WEM 文件头。bank 定义以 [wwiser](THIRD_PARTY.md) 为参照，覆盖 v112–176 的版本分支。支持大小端。真实游戏样本验证过 v140、v145，其他版本主要由合成数据对照。

## 从 0.3.x 升级

0.4.0 有破坏性变更。先在副本上验证读取、导出、替换和重新打开，再更新调用方。

- **Rust**：将 `bnk::Bnk` 和 `pck::Pck` 改为 `container::Bank` 和 `container::Package`。用索引定位媒体和对象，按需调用 `workspace::decode`，跨文件修改用 `Workspace`。开发版的 `BnkRaw`、`BnkDeep` 和 `catalog` 也已移除。默认特性从 `serde` 改为 `cli`（包含 `serde`）。只需要带序列化的库时使用 `re-sound = { version = "0.4", default-features = false, features = ["serde"] }`。
- **命令行**：v0.3.2 标签只提供库。用过开发版 CLI 的脚本需把 `list` 拆为 `media` 和 `objects`，将 `export INPUT DIR` 改为 `extract INPUT --out DIR`。替换使用 `replace INPUT --media 123=new.wem --out DIR`，编辑使用 `edit BANK --edits edits.json --out DIR`。旧的 `verify`、`pack`、`prefetch`、`add`、`remove` 没有同名子命令。写出到新位置，已有目标文件不会被覆盖。
- **JSON**：旧结构体的序列化结果无法直接沿用。按命令解析 `--json` 输出，例如 `info` 读 `files`，`media` 读 `media`，`objects` 读 `objects`，`object` 查看 `fields`、`gap` 和 `remaining`。替换按 `reports` 核对每个 ID 和语言，按 `written` 获取实际输出。退出码非零时也要检查 `error.code`，`partial` 表示部分成功，不能直接重试整批。

## 读写范围

定义覆盖 v112 到 v176 的 24 个版本分支。**v173 起可以读取，但不支持替换 bank 音频**，因为 DIDX 新增字段的含义尚未确认。更早的版本可在支持的容器和对象上编辑、写回；字段对照不保证所有游戏变体均能修改。真实游戏样本仅验证了 v140、v145，未验证游戏内播放。

## 选择接口

- 只需要媒体时用 `container::Bank` 或 `Package`。打开后按需读取索引、媒体、HIRC 对象或其他段。媒体支持替换、新增、删除。底层替换不会解析 HIRC，也不会更新引用。
- 需要一起改多个文件时用 `workspace::Workspace`。显式传入媒体 bank、引用 bank、流式 pck 和配套索引。相同 ID 的 bank 媒体都会被替换，语言参数用于筛选 pck。请只传入属于同一组的文件。
- 查看或编辑单个对象时用 `workspace::decode`、`Object::apply` 或 `Workspace::edit`。字段按文件顺序保留。解析中断时，`gap` 给出版本、类型、ID、层级、对象内和文件内偏移以及原因，`rest` 保留剩余字节。未完整读出的对象限制为可安全写回的等长编辑。
- `wem` 读取音频信息和修正 Wwise Vorbis 头，不含编码器或解码器。

旧的 `bnk`、`pck`、`catalog` 接口已经移除。见[架构](docs/architecture.md)和[调用方迁移计划](docs/modder-migration.md)。仅使用库可关闭默认特性，按需启用 `serde`。默认特性 `cli` 启用命令行及 JSON。

```rust
use re_sound::workspace::Workspace;
use std::path::Path;

fn replace() -> std::io::Result<()> {
    let mut ws = Workspace::open(&["media.bnk", "events.bnk", "music.pck"])?;
    let report = ws.replace_media(123, 0, Path::new("new.wem"))?;
    eprintln!("{report:?}");
    ws.save(Path::new("out"))?;
    Ok(())
}
```

检查返回的 `problems`、`missing_stream` 和 `missing_references`。单个损坏对象不会阻止保存成功的媒体替换。预取数据保留原长度，必要时延长到包含首个音频包，最多取新文件长度。工作区读取 Sound 和 MusicTrack 的引用类型，即使旧的预取内容恰好是完整短音频，换成长音频也会保留预取方式并按实际存入的长度同步引用。修改内嵌或预取音源 ID 时必须给出 `memory_size`。先换短音频再换长音频时，预取段以短音频的长度为准，只有不足以容纳首包时才会加长，不会恢复最初的长度。v173 起 DIDX 新字段语义未确认，拒绝修改该索引中的媒体。

`Bank::media` 跳过越界及重复 ID，扫描后用 `media_problems()` 查看详情。另存其他媒体时保留异常条目与原 DATA，如果扩展 DATA 会让越界条目变成有效引用则拒绝保存。包中嵌套的 bank 仅由 `Package::entries(Table::Bank)`、`read` 和 `replace` 按整条处理。工作区清单、事件和替换结果在 `problems` 中报告未检查的数量，不递归更新。

文件来源按需读取，请在保存结束前保留原文件及替换文件。未修改部分从输入流直接复制。写文件使用 `container::save_new` 或 `Workspace::save`，已有同名文件（包括输入本身）会报错。命令行同样使用临时文件完成写入后再发布。批量输出失败时尝试撤销本次已发布的文件。直接向 `Write` 保存时由调用方管理目标流。

## 命令行

用 Rust 2024 工具链在项目目录运行 `cargo build --release --locked`。可执行文件名为 `re-sound`。所有命令都支持 `--json`，失败返回非零状态和含 `error.code`、`error.message` 的 JSON 对象。

```text
re-sound info FILE...
re-sound media FILE... [--id N]
re-sound events FILE... [--id N] [--media N]
re-sound objects BANK [--kind K]
re-sound object BANK ID [--index N] [--trace]
re-sound extract FILE... --out DIR [--id N]
re-sound replace FILE... [--manifest LIST.json] [--media ID[:LANG]=NEW.wem ...] --out DIR
re-sound edit BANK --edits EDITS.json --out DIR
re-sound index PCK --out FILE
re-sound wem info FILE...
re-sound wem fix IN OUT [--loop START:END]
```

`events` 可按事件或媒体反查所在文件。`object --trace` 按文件顺序列出偏移、字段路径、类型、字节和值，最后显示中断原因与剩余字节。有重名对象时使用 `objects` 返回的索引消歧。`index` 从完整包生成仅含表的文件。`wem fix` 的循环范围以样本计，右端不包含在内。

批量替换可重复传 `--media`，也可用 `--manifest` 传入 UTF-8 JSON 数组，避免命令行长度限制。至少提供一条替换。语言默认值为 0，清单内相对路径从清单所在目录解析。先执行清单，再依次执行命令行条目。

```json
[{"id":123,"language":1,"wem":"voice/a.wem"},{"id":456,"wem":"b.wem"}]
```

库的 `Workspace::replace_many(&[(id, language, path)])` 每批只扫描一次引用，按输入顺序返回逐项结果。每项报告包含 `id` 和 `language`。同一 ID 和语言重复时，以最后一次成功替换为准，前一项的 `problems` 标明被谁覆盖。不同语言共用同一 bank 条目时，该 ID 的请求全部失败。完整包或索引中存在该 ID 却没有请求语言时，该项列出可用语言并跳过所有文件。单条失败不撤销其他成功替换。CLI 在部分成功时写出成功项，返回非零退出码和 `error.code = "partial"`，详情见 `reports` 和 `written`。输出文件写入失败仍按整批回退。

`events` 的 `loops` 只取播放对象自身的 Loop，0 表示无限，Sound 没有该属性或播放对象为 MusicTrack 时返回 null。`wem info` 对 Wwise Opus（0x3041）按 48 kHz 报告样本数和 `duration_ms`，字段位置参考 [vgmstream 的 Wwise 解析器](https://github.com/vgmstream/vgmstream/blob/master/src/meta/wwise.c)。

例如，给 ID 为 3 的 Sound 设置循环和音量，将以下内容保存到 `edits.json` 并运行 `re-sound edit music.bnk --edits edits.json --out out`。

```json
[{"object":3,"edits":[{"op":"set_loop","count":2},{"op":"set_prop","prop":"Volume","value":-6}]}]
```

其他操作见 [Edit](src/edit.rs)，包括音源、音乐分段时长、提示点和决策路径。重复 ID 可在 `object` 同级指定 `index`。

## 验证

`cargo test --locked` 使用自造样本。将环境变量 `RE_SOUND_SAMPLES` 设为本机文件或目录列表（按系统 PATH 分隔符连接），再运行 `cargo test --locked --test samples -- --nocapture` 检查真实文件的逐字节往返、属性增删和变长替换。缺少样本时明确跳过。请勿提交游戏文件。

用 wwiser 提交 `bf30258` 做字段对照，第二个命令传入其仓库根目录。

```sh
cargo run --locked --example oracle_cases -- 40 > cases.txt
python -B tools/oracle.py /path/to/wwiser cases.txt
```

对照为 24 个版本、23 种对象、两种字节序的每种组合提供至少一个完整用例，主要使用零值，不代表所有条件分支都已验证。解析失败的随机输入仅比较可共同读取的前缀。文件可以重新解析不代表游戏内播放已验证。

## 许可

本项目采用 [MIT 许可证](LICENSE)，移植自 wwiser 的部分保留 [ISC 声明](THIRD_PARTY.md)。
