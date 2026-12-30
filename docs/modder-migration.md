# 第 5 批计划：mhws-sound-modder

本批待用户确认。本次只在 re-sound 记录方案，调用方仍使用原依赖。迁移时单独开工作区，保留用户已有的 `MixPreviewCanvas.tsx` 变更，不合并旧的音乐切换实验分支。

## 数据边界

1. 在调用方的 Rust 后端锁定已复审的 re-sound 修订，关闭默认特性并开启 `serde`。把 `src-tauri/src/command.rs` 中的 `bnk_load_file` 和 `pck_load_basic_data` 改为打开一组输入，只返回会话句柄、文件清单、段目录、媒体清单及局部错误。后端持有 `Workspace` 和输入句柄。移除整份 bank 序列化以及筛掉 `SectionPayload::Data` 的过程。工作区关闭时释放文件，重开后旧句柄失效。
2. 对象列表按需调用 `Bank::objects`。以文件序号、对象序号定位 `ObjectRef`，用 ID 和类型验证选择仍有效。按 ID 搜索时返回全部匹配项。只有打开属性页或播放路径需要时才调用 `workspace::decode`。损坏的对象显示已读字段、`gap` 和剩余长度。HIRC 索引无法读取时保留媒体列表和导出、替换入口。
3. `bnk_extract_data`、`pck_extract_data` 通过条目读取器流式导出选中音频。预取条目提示只有开头，预览优先找配套完整包。事件关系视图按需调用 `Workspace::events`。前端只缓存当前所需的对象和关系。
4. 前端维护有序改动列表，包括目标对象及 `Edit` 数组、替换源路径、媒体 ID 和语言。保存时后端从相同输入建立临时工作区，校验目标，先应用对象改动，再统一替换媒体并同步最终引用。取消或失败丢弃临时工作区，保留前端待保存改动。用 `Workspace::save` 输出到新目录，返回实际文件路径、缺失的配套文件和各项问题。删除旧的 `update_bnk_data` 重建流程。原输入保持只读。

## 保留音乐切换

`Object::child_ids()` 提供子节点。`Object::analysis(&ctx)` 提供 `bank_version`、`child_ids`、`continue_playback`、`tree_depth`、`arguments`、`tree_data_size`、`mode` 和 `paths`，与 `src/models/bnk/hirc/music_switch_container.ts` 对齐。参数保留组 ID 和类型，路径保留值序列、音频节点、权重和概率。分析失败时单独显示原因，仍可查子节点。修改路径用 `Edit::SetDecision`，由库重算索引和长度。

## 验收顺序

- 后端用合成样本测试 HIRC 截断、重复 ID、分离引用、预取和同名索引。对损坏 HIRC 的 bank 完成打开、换音频、保存、重开，验证未编辑字节一致。覆盖已存在目标、替换源消失及第二个文件写入失败。
- 前端更新命令类型和工作区状态，检查首次打开的响应没有 DATA 或完整字段树。扩展 `src/libs/workspaceCore/treePlayback.test.ts`，覆盖切换路径、默认分支、连播、撤销、保存后重开和分析失败回退。
- 用本机 v145 样本核对音乐切换子节点和路径，比较迁移前后播放选择和导出文件。记录无法验证的游戏内效果。复审后再切换依赖和移除旧适配代码。
