# Codex Pulse 隐私说明

```text
Reads: %USERPROFILE%\.codex\sessions\**\*.jsonl 的 token_count 记录（按下列两条本地解析路径）
Never reads: %USERPROFILE%\.codex\auth.json、API key、prompt、response、code、项目文件名
Stores: accent color、UI scale、autostart state、monitor name 和 relative window position
Uploads: nothing
Telemetry: none
```

## 本地数据处理

Codex Pulse 当前只面向 Codex Plus / Pro 的本地 Codex sessions。它在 `%USERPROFILE%\.codex\sessions` 下发现 `.jsonl` 文件，并有两条独立的本地解析路径：

- **历史扫描器**从 session JSONL 的 `token_count` 记录提取 `timestamp`、`payload.type` 和 `total_token_usage.total_tokens`，仅用于按 session 流计算本地 delta 历史。
- **实时快照解析器**从最新有效的 `token_count` 记录读取 `timestamp`、`payload.type`、`total_token_usage` 的 `input_tokens`、`cached_input_tokens`、`output_tokens`、`reasoning_output_tokens`、`total_tokens`，以及 `rate_limits` 的 `used_percent`、`window_minutes`、`resets_at`，仅用于当前 session Token 快照与原生额度窗口。

两条路径都不读取或保留 `auth.json`、API key、prompt、response、code 或项目文件名，也不会将这些内容复制到应用状态、日志或持久化存储；未知或无效记录会跳过。

文件发现限制在固定 sessions 根目录及其 JSONL 后代，拒绝越界路径和符号链接绕行。扫描有文件数与字节数上限：达到上限时结果标记为 partial（不完整），而非宣称得到完整历史。

Token 历史是本地估算，而不是账户历史总量。每个 session 流的累计计数器单独计算，只累计正向 delta，并把该 delta 归属到后一个观测记录时间所在的本地日。因此跨午夜的 delta 归入后一个 observed timestamp 所在日。当前 session 数字也只是该 session 的值，并非账户历史总量。

## 周期、内存与不可用状态

历史周期仅在原生 session 快照给出 `window_minutes = 10080` 时可用，并以该周窗口的 `resets_at` 为锚点。应用在内存中计算当前周期及向前的 12 个七天周期；不会把 Token 历史写入 SQLite、文件或云端。重启会重新读取本地 sessions 并计算。

如果 sessions 不可用，或没有原生 10080 分钟周窗口，历史功能不可用；后一种情况显示 session-only，且不会用日历周或其他猜测值替代原生周边界。

## 网络与未来 API 模式

当前应用不上传任何数据，也没有 telemetry、云同步、网络后端、API-key 流程、Windows Credential Manager 凭据流程或 OpenAI Admin Usage API 调用。API-key / Admin Usage API 模式仍为 deferred，尚未实现；若未来加入，将先更新此说明并明确区分 API 数据、实际费用和本地估算。

## 本地设置

原生 `settings.json` 仅保存 accent color、UI scale、autostart state、monitor name 和相对窗口位置，以及设置结构版本等技术元数据；不保存 Token 历史或会话内容。
