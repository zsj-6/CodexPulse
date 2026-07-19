# Codex Pulse

Codex Pulse 是一个 Windows 本地桌面悬浮窗，用紧凑胶囊实时显示 Codex Plus/Pro 额度。它默认折叠，点击后展开全部额度窗口；鼠标离开 1 秒后收起。胶囊会显示受限程度最高的窗口、剩余比例和每秒更新的重置倒计时。

当前版本只读取本机 Codex session JSONL，不需要 Codex Pulse 账号、API key 或网络服务。额度窗口完全由记录里的 `window_minutes` 决定，不会硬编码为 5 小时。

## 验证清单

在 Windows PowerShell 中运行：

```powershell
npm.cmd install
npm.cmd test
npm.cmd run build
cargo test --manifest-path src-tauri/Cargo.toml
npm.cmd run tauri dev
```

## 当前能力

- 默认 228 × 34 逻辑像素，点击展开全部额度窗口。
- 折叠态选择剩余比例最低的窗口；比例相同时选择更早重置的窗口。
- 重置倒计时每秒更新；展开态保留精确的本地重置时间。
- 数据采样超过 15 分钟时标记为“已过期”，即使没有新的文件事件也会自动更新状态。
- 启动时 sessions 目录尚不存在也可以正常启动，并以 5 秒低频重试等待 Codex 创建目录。
- 支持 75%–150% 缩放、自定义强调色、键盘焦点保护、Escape 收起和独立原生拖动手柄。
- 当前阶段不显示花费、OpenAI API 实际费用或 API-equivalent estimate。

## 开发环境

需要 Node.js/npm、Rust stable MSVC、C++ Build Tools 和 WebView2。参见 [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/)。

安装依赖并启动：

```powershell
npm.cmd install
npm.cmd run tauri dev
```

## 隐私

完整边界见 [PRIVACY.md](PRIVACY.md)。应用不读取 `auth.json`、不上传数据、没有遥测。

## 后续路线

1. 桌面体验：托盘、开机启动、原生设置持久化、多显示器位置恢复、通知、SQLite 聚合历史和中英文国际化。
2. API 与价值：Windows Credential Manager、OpenAI Usage/Costs、API-equivalent estimate 和 provider health/backoff。
3. 发布：GitHub Actions、Windows 安装包、许可证、贡献文档、签名和版本发布。
