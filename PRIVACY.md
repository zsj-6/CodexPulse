# Codex Pulse 隐私说明

```text
Reads: %USERPROFILE%\.codex\sessions\**\*.jsonl
Never reads: %USERPROFILE%\.codex\auth.json
Stores: accent color, UI scale, autostart state, monitor name, and relative window position
Uploads: nothing
Telemetry: none
```

解析器只在内存中读取 `token_count` 记录的时间戳、额度窗口和 token 计数。未知字段会被忽略；prompts、responses、code、cookies、access tokens 和项目文件名不会被复制到应用状态、日志或持久化存储。

文件发现严格限制在 `%USERPROFILE%\.codex\sessions` 下的 `.jsonl` 文件，并拒绝非 JSONL、越界路径和符号链接绕行。应用启动时目录不存在，会每 5 秒只检查该固定目录是否出现；目录出现后才建立事件驱动的递归监听，不会忙循环扫描，也不会扩大到 `.codex` 里的其他文件。应用绝不读取 `%USERPROFILE%\.codex\auth.json`。

当前用量快照只保存在进程内存中。数据采样时间超过 15 分钟会在界面标记为过期；这项判断仅使用本机时钟。

原生设置保存在操作系统分配给 Codex Pulse 的应用数据目录中的 `settings.json`。持久化的用户设置字段仅包括强调色、UI 缩放、开机启动状态、显示器名称和相对显示器工作区的窗口位置；文件另含设置结构版本、单调递增的修订号和旧设置迁移完成标记等技术元数据。旧版本 WebView `localStorage` 中的强调色和 UI 缩放会一次性迁移到该文件；原生保存成功后才清理旧值。设置中不保存 prompts、responses、code、cookies、access tokens、项目文件名或用量历史。

当前阶段没有 SQLite 历史、云同步、网络上传、遥测、OpenAI API provider、实际费用或价值估算。未来若加入 API 功能，凭据必须进入 Windows Credential Manager，实际费用和估算值必须严格分开展示，并同步更新本说明。
