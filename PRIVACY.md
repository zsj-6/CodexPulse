# Codex Pulse 隐私说明

```text
Reads: %USERPROFILE%\.codex\sessions\**\*.jsonl
Never reads: %USERPROFILE%\.codex\auth.json
Stores in this phase: accent color and UI scale only
Uploads: nothing
Telemetry: none
```

解析器只在内存中读取 `token_count` 记录的时间戳、额度窗口和 token 计数。未知字段会被忽略；prompts、responses、code、cookies、access tokens 和项目文件名不会被复制到应用状态、日志或持久化存储。

文件发现严格限制在 `%USERPROFILE%\.codex\sessions` 下的 `.jsonl` 文件，并拒绝非 JSONL、越界路径和符号链接绕行。应用启动时目录不存在，会每 5 秒只检查该固定目录是否出现；目录出现后才建立事件驱动的递归监听，不会忙循环扫描，也不会扩大到 `.codex` 里的其他文件。

当前用量快照只保存在进程内存中。数据采样时间超过 15 分钟会在界面标记为过期；这项判断仅使用本机时钟。唯一持久化内容是 WebView `localStorage` 中的强调色和 UI 缩放。

当前阶段没有 SQLite 历史、云同步、网络上传、遥测、OpenAI API provider、实际费用或价值估算。未来若加入 API 功能，凭据必须进入 Windows Credential Manager，实际费用和估算值必须严格分开展示，并同步更新本说明。
