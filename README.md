# CodexPulse

## 验证清单

在 Windows PowerShell 中依次运行：

```powershell
npm.cmd install
npm.cmd test
npm.cmd run build
cargo test --manifest-path src-tauri/Cargo.toml
npm.cmd run tauri dev
```

## 当前版本

CodexPulse 是一个面向 Windows 的本地 Codex 用量悬浮窗。当前阶段专注于本地 Plus/Pro 用量监控：应用读取 Codex 已写入本机的 session JSONL，在内存中提取额度窗口和 token 计数，并通过常驻置顶的小胶囊展示结果。它不需要 CodexPulse 账户、API key 或网络服务。

额度窗口是动态数据，不固定为 5 小时。后端按记录中实际返回的 `window_minutes` 处理 primary/secondary 窗口；展开卡片显示所有完整窗口，折叠胶囊选择剩余比例最低的窗口，比例相同时选择更早重置的窗口。

当前交互与外观能力：

- 启动时默认折叠，点击胶囊展开；指针离开展开区域后 1 秒收起，重新进入或焦点仍在内部会取消收起；按 `Escape` 也可收起。
- 展开后可调整 accent color 和 UI scale；缩放范围为 75%–150%，两项设置只保存在本机 WebView 的 `localStorage`。
- 窗口会随折叠/展开和 UI scale 调整尺寸，并限制在当前显示器工作区内。
- 无有效记录时显示等待状态，不用虚假的 `0%` 代替缺失数据。

本阶段不显示任何费用。OpenAI API 实际用量/费用，以及把订阅 token 按 API 价格换算的“API-equivalent estimate”，都只是后续路线图；未来实现时二者必须清晰分开，估算不得表述为实际账单、退款或官方价值。

详细数据边界见 [PRIVACY.md](PRIVACY.md)。

## 开发环境

需要 Node.js/npm，以及 Rust stable MSVC toolchain、C++ Build Tools 和 WebView2。Tauri 官方安装说明与各 Windows 版本要求见 [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/)。

安装依赖并启动桌面开发模式：

```powershell
npm.cmd install
npm.cmd run tauri dev
```

如果 `cargo` 不在 `PATH`，可将上面的 Rust 命令替换为显式路径，例如：

```powershell
& "$env:USERPROFILE\.cargo\bin\cargo.exe" test --manifest-path src-tauri/Cargo.toml
```

## 测试

提交前的完整 vertical-slice 检查：

```powershell
npm.cmd test
npm.cmd run build
cargo test --manifest-path src-tauri/Cargo.toml
cargo fmt --manifest-path src-tauri/Cargo.toml -- --check
git diff --check
git status --short
```

## 路线图

以下内容尚未在当前阶段交付，并且只会在核心本地监控通过自动化测试和 Windows 手工验收后开始：

1. Desktop experience：托盘菜单、开机启动、原生持久化设置、多显示器位置恢复、语义通知、SQLite 聚合历史、中英文国际化和完整设置窗口。
2. API and value：Windows Credential Manager、OpenAI Usage/Costs provider、API-equivalent model pricing、自定义汇率，以及 provider health/backoff；实际 API 费用与估算值始终严格分离。
3. Release：GitHub Actions、Windows installer targets、许可证与贡献文档、脱敏 fixture 规范、性能测量、发布签名和 tag artifacts。
