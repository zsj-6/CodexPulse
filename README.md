# Codex Pulse

Codex Pulse 是一个 Windows 本地桌面悬浮窗，用紧凑胶囊实时显示 Codex Plus/Pro 额度。它默认折叠，点击后展开全部额度窗口；鼠标离开 1 秒后收起。胶囊会显示受限程度最高的窗口、剩余比例和每秒更新的重置倒计时。

当前版本只读取本机 Codex session JSONL，不需要 Codex Pulse 账号、API key 或网络服务。额度窗口完全由记录里的 `window_minutes` 决定，不会硬编码为 5 小时。

## 当前能力

- 默认 228 × 34 逻辑像素，点击展开全部额度窗口。
- 折叠态选择剩余比例最低的窗口；比例相同时选择更早重置的窗口。
- 重置倒计时每秒更新；展开态保留精确的本地重置时间。
- 数据采样超过 15 分钟时标记为“已过期”，即使没有新的文件事件也会自动更新状态。
- 启动时 sessions 目录尚不存在也可以正常启动，并以 5 秒低频重试等待 Codex 创建目录。
- 支持 75%–150% 缩放、自定义强调色、键盘焦点保护、Escape 收起和独立原生拖动手柄。
- 当前阶段不显示花费、OpenAI API 实际费用或 API-equivalent estimate。

## 托盘与窗口生命周期

Codex Pulse 隐藏后仍在后台监听本地用量；只有托盘菜单的“退出”会结束进程。关闭悬浮窗也会将它隐藏到托盘。

- 左键单击托盘图标：切换悬浮窗的显示/隐藏。
- “显示悬浮窗”：显示并聚焦悬浮窗，同时将越界位置修正回可见工作区。
- “开机启动”：切换 Windows 开机启动，默认关闭。
- “设置”：显示悬浮窗并展开现有设置区域。
- “退出”：保存最新窗口位置，然后结束 Codex Pulse。

开机启动只会在用户主动勾选后修改系统启动项。应用每次启动都会查询 Windows 的实际开机启动状态，以该状态校准界面并尝试持久化到 `settings.json`，不会仅凭配置文件自行启用。如果磁盘暂时无法写入，系统真实状态仍是准确信息来源，并在后续启动时再次校准。启用或关闭失败时，界面和托盘会恢复到系统真实状态并显示简短错误，不会把失败操作显示成成功。

## 设置与位置恢复

原生设置保存在操作系统分配给 Codex Pulse 的应用数据目录中的 `settings.json`，包括强调色、UI 缩放、开机启动状态、显示器名称和相对窗口位置。

从旧版本升级时，应用会把 WebView `localStorage` 中的强调色和 UI 缩放迁移到 `settings.json`。迁移只执行一次；只有原生设置保存成功后才删除旧值，失败时会在下次启动重试。

拖动或改变窗口尺寸后，位置会在 300 ms 防抖后保存。坐标相对当前显示器的工作区记录，并按该显示器 DPI 在逻辑坐标和物理坐标之间转换：

- 同名显示器仍存在时，在该显示器上恢复并将整个窗口限制在可见工作区内。
- 原显示器已移除时，回到主显示器右上角，保留 16 个逻辑像素边距。
- 系统无法提供主显示器信息时，不强行移动窗口，保留 Tauri 的默认位置。
- 每次从托盘重新显示前都会再次校验，适应运行期间的显示器插拔。

## 开发与自动化验证

Windows 开发需要 Node.js/npm、Rust stable MSVC、C++ Build Tools 和 WebView2。参见 [Tauri prerequisites](https://v2.tauri.app/start/prerequisites/)。

在 Windows PowerShell 中安装依赖并运行开发版：

```powershell
npm.cmd install
npm.cmd run tauri dev
```

运行完整自动化门禁：

```powershell
npm.cmd test
npm.cmd run build
cargo test --manifest-path src-tauri/Cargo.toml
cargo check --manifest-path src-tauri/Cargo.toml
cargo fmt --manifest-path src-tauri/Cargo.toml -- --check
git diff --check
git status --short
```

## 平台与发布限制

- Windows 是当前首要支持平台；托盘、开机启动和多显示器/DPI 行为以 Windows 为主要验证目标。
- macOS/Linux 尚未完成等价的桌面验收。
- 仓库当前提供开发构建流程；尚未承诺经过签名和发布验收的 Windows 安装包、自动更新或稳定版本发布。
- 当前没有通知、SQLite 历史、云同步、中英文切换或网络后端。

## 隐私

完整边界见 [PRIVACY.md](PRIVACY.md)。应用不读取 `auth.json`、不上传数据、没有遥测。

## 后续路线

1. 桌面增强：通知、SQLite 聚合历史和中英文国际化。
2. API 与价值：Windows Credential Manager、OpenAI Usage/Costs、API-equivalent estimate 和 provider health/backoff。
3. 发布：GitHub Actions、Windows 安装包、许可证、贡献文档、签名和版本发布。
