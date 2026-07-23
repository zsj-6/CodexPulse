# Codex Pulse

Codex Pulse 是 Windows 上的本地悬浮窗，用于查看 **Codex Plus / Pro** 的本地 session 用量快照与本地 Token 历史估算。当前版本只使用本机 Codex sessions JSONL；它不是 Codex 账户历史、账单或组织用量的完整视图。

## 当前实现范围

- 读取 `%USERPROFILE%\.codex\sessions\**\*.jsonl` 中的本地 Codex session 数据；解析分为两条本地路径：
  - **历史扫描器**只从 `token_count` 记录提取 `timestamp`、`payload.type` 和 `total_token_usage.total_tokens`，用于计算每个 session 流的 delta 历史。
  - **实时快照解析器**从最新有效的 `token_count` 记录读取 `total_token_usage` 的 `input_tokens`、`cached_input_tokens`、`output_tokens`、`reasoning_output_tokens` 和 `total_tokens`，以及 `rate_limits` 的 `used_percent`、`window_minutes`、`resets_at`，用于当前 session Token 与原生额度窗口。
- 历史图表是本地估算：对每个 session 流分别比较连续的累计 `token_count`，只累计正向 delta；每个 delta 归属到**后一个**观测记录时间所在的本地日。因此，跨越本地午夜的增长归入后一个观测时间所在的日期。
- 周期边界不由日历推测。只有原生额度快照提供 `window_minutes = 10080` 的周窗口时，才使用该窗口的 `resets_at` 作为锚点，计算当前周及向前的 12 个七天周期。
- 这 12 个周期及其每日合计只保留在进程内存中；不会写入 SQLite、文件或云端。重启后会从本地 session 重新计算。
- 扫描受文件数和字节数上限保护。达到上限时，历史会标为 partial（不完整）；它不是完整账户历史的保证。
- sessions 目录不可用时历史不可用；没有原生 10080 分钟周窗口时，界面保持 session-only，不显示“今日”或周历史，也不会用日历周替代原生周期。

## 尚未实现

当前没有 API-key 模式、Windows Credential Manager 凭据流程或 OpenAI Admin Usage API 集成；这些模式均为 deferred，未包含在本版本中。应用也不把本地估算解释为 API 实际费用或账户总使用量。

## 隐私边界

历史扫描器和实时快照解析器都不读取或保存 `auth.json`、API key、prompt、response、code 或项目文件名；也不上传数据、不包含 telemetry。完整说明见 [PRIVACY.md](PRIVACY.md)。

## 开发与自动化门禁

Windows 开发需要 Node.js/npm、Rust stable MSVC、C++ Build Tools 和 WebView2。参见 [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/)。

```powershell
npm.cmd install
npm.cmd run tauri dev
```

运行自动化门禁：

```powershell
npm.cmd test -- --run
# package.json 没有 typecheck script：
npx.cmd tsc --noEmit
npm.cmd run build
cargo test --manifest-path src-tauri/Cargo.toml
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
cargo check --manifest-path src-tauri/Cargo.toml
cargo fmt --manifest-path src-tauri/Cargo.toml -- --check
git diff --check
git status --short
```

生成实际 standalone custom-protocol release 可执行文件：

```powershell
cargo build --release --features tauri/custom-protocol --manifest-path src-tauri/Cargo.toml
```

构建产物位于 `src-tauri/target/release/codex-pulse.exe`。发布前还需要独立的 Windows GUI、拖拽和 DPI 验收；自动化门禁本身不替代该人工验收。

## 平台与发布状态

Windows 是当前验证目标。仓库提供开发和 release 构建流程，但尚未承诺已签名安装包、自动更新或正式稳定版发布。
