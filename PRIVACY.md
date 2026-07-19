# CodexPulse 隐私说明

## 明确边界

```text
Reads: %USERPROFILE%\.codex\sessions\**\*.jsonl
Never reads: %USERPROFILE%\.codex\auth.json
Stores in this phase: accent color and UI scale only
Uploads: nothing
Telemetry: none
```

CodexPulse 当前只提供本地 Plus/Pro 用量监控。它在内存中只映射额度窗口（rate-limit）和 `token_count` 中的 token 计数字段；未知字段会被忽略。应用不会把 prompts、responses、code、cookies、access tokens 或项目文件名复制到自己的存储中。

应用的文件发现范围固定在 `%USERPROFILE%\.codex\sessions` 下的 `.jsonl` 文件，并拒绝非 JSONL、越出该目录的路径和符号链接绕行。因此，位于 `%USERPROFILE%\.codex\auth.json` 的认证数据不在读取范围内。

当前唯一持久化内容是 accent color 和 UI scale，它们保存在本机 WebView 的 `localStorage`。用量快照仅保留在进程内存中；当前阶段没有 SQLite 历史库、云同步、网络上传、遥测、OpenAI API provider 或费用/价值估算。

路线图中的 OpenAI API actual cost 和 API-equivalent estimate 均未实现，也不在本阶段显示。未来若加入，API 凭据须存入 Windows Credential Manager，实际费用和估算值须保持严格分离，并另行更新本文档说明新增的数据访问与存储边界。
