# Codex Pulse Desktop Experience Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add a reliable Windows tray lifecycle, opt-in autostart, native settings persistence, and DPI-safe multi-monitor window position restoration.

**Architecture:** Rust owns settings, tray events, autostart state, window visibility, and position persistence. React owns the existing appearance controls and synchronizes through narrow Tauri commands/events. Official Tauri Store and Autostart plugins provide persistence and OS integration.

**Tech Stack:** Tauri 2/Rust, `tauri-plugin-store`, `tauri-plugin-autostart`, React 19/TypeScript, Vitest, Tokio.

## Global Constraints

- Windows is the primary platform; desktop-only code must be guarded with `#[cfg(desktop)]` where required.
- Autostart defaults to `false` and changes only after an explicit user action.
- Tray left-click toggles the main window; the right-click menu contains exactly `显示悬浮窗`, `开机启动`, `设置`, and `退出`.
- Settings persist in app-data `settings.json` with `schemaVersion: 1`.
- Settings carry a persisted monotonic `revision`; every successful mutation increments it and delayed lower revisions are ignored.
- Accent accepts only `#RRGGBB`; scale clamps to `0.75..1.5`.
- Saved `x`/`y` are logical offsets relative to the named monitor work area, converted using that monitor's DPI.
- Missing monitors fall back to the primary monitor's top-right with a 16-logical-pixel margin.
- Position writes debounce for 300 ms; only the latest move is persisted.
- Every Tauri error returned to the frontend is fixed text and contains no local path, display name, Store contents, or OS error detail.
- Never read `%USERPROFILE%\.codex\auth.json`; never store prompts, responses, code, cookies, access tokens, or project filenames.
- No uploads, telemetry, API cost display, notifications, history database, updater, or localization work in this plan.
- Preserve the 228×34 compact window, 1-second collapse, dynamic allowance windows, privacy boundary, and existing 40 frontend/27 Rust tests.

---

### Task 1: Add the versioned native settings store

**Files:**
- Create: `src-tauri/src/settings/mod.rs`
- Create: `src-tauri/src/settings/model.rs`
- Create: `src-tauri/src/settings/store.rs`
- Create: `src-tauri/src/settings/commands.rs`
- Modify: `src-tauri/src/lib.rs`
- Modify: `src-tauri/Cargo.toml`
- Modify: `src-tauri/Cargo.lock`
- Modify: `src-tauri/capabilities/default.json`
- Modify: `package.json`
- Modify: `package-lock.json`

**Interfaces:**
- Produces: `AppSettings`, `AppearanceSettings`, `DesktopSettings`, `SavedWindowPosition`, `MigrationState`, `SettingsState`.
- Produces commands: `get_settings`, `migrate_legacy_appearance`, `update_appearance`.
- Produces event constant: `SETTINGS_CHANGED_EVENT = "settings://changed"`.

- [ ] **Step 1: Write failing model and repository tests**

In `settings/model.rs`, add tests before production types:

```rust
#[test]
fn invalid_settings_are_sanitized_to_v1_defaults() {
    let raw = serde_json::json!({
        "schemaVersion": 99,
        "appearance": { "accent": "secret", "scale": 99 },
        "desktop": { "autostart": true }
    });
    let value = AppSettings::from_value(raw);
    assert_eq!(value.schema_version, 1);
    assert_eq!(value.appearance.accent, "#818CF8");
    assert_eq!(value.appearance.scale, 1.5);
    assert!(value.desktop.autostart);
    assert!(!value.migrations.local_storage_appearance);
}

#[tokio::test]
async fn legacy_appearance_is_applied_only_once() {
    let backend = Arc::new(MemorySettingsStore::default());
    let state = SettingsState::new(backend.clone()).await.unwrap();
    let first = state.migrate_legacy(Some("#12abef"), Some(1.25)).await.unwrap();
    let second = state.migrate_legacy(Some("#FFFFFF"), Some(0.75)).await.unwrap();
    assert_eq!(first.appearance.accent, "#12ABEF");
    assert_eq!(second.appearance, first.appearance);
    assert!(second.migrations.local_storage_appearance);
    assert_eq!(backend.save_count(), 1);
}
```

- [ ] **Step 2: Run the focused Rust tests and verify RED**

Run:

```powershell
cargo test --manifest-path src-tauri/Cargo.toml settings::
```

Expected: FAIL because the `settings` module and types do not exist.

- [ ] **Step 3: Add official Store dependencies and minimum permissions**

Add to `src-tauri/Cargo.toml`:

```toml
tauri-plugin-store = "2"
```

Add to `package.json` dependencies and regenerate the lockfile with `npm.cmd install`:

```json
"@tauri-apps/plugin-store": "^2"
```

Add only these Store permissions to `src-tauri/capabilities/default.json`:

```json
"store:allow-load",
"store:allow-get",
"store:allow-set",
"store:allow-save"
```

- [ ] **Step 4: Implement the settings model**

Use these exact serialized names and defaults in `settings/model.rs`:

```rust
pub const SETTINGS_SCHEMA_VERSION: u32 = 1;
pub const DEFAULT_ACCENT: &str = "#818CF8";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AppSettings {
    pub schema_version: u32,
    pub revision: u64,
    pub appearance: AppearanceSettings,
    pub desktop: DesktopSettings,
    pub migrations: MigrationState,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AppearanceSettings { pub accent: String, pub scale: f64 }

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct DesktopSettings {
    pub autostart: bool,
    pub window_position: Option<SavedWindowPosition>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedWindowPosition { pub monitor_name: String, pub x: f64, pub y: f64 }

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct MigrationState { pub local_storage_appearance: bool }
```

`AppSettings::from_value` must deserialize with defaults, force `schema_version = 1`, uppercase only valid six-digit accents, clamp finite scale to `0.75..1.5`, and drop non-finite position coordinates.
Every successful mutation must persist `revision + 1`; failed saves do not increment it.

- [ ] **Step 5: Implement a testable Store boundary and state**

In `settings/store.rs`, define:

```rust
pub trait SettingsStore: Send + Sync {
    fn load(&self) -> Result<Option<serde_json::Value>, SettingsError>;
    fn save(&self, settings: &AppSettings) -> Result<(), SettingsError>;
}

#[derive(Clone)]
pub struct SettingsState {
    current: Arc<RwLock<AppSettings>>,
    backend: Arc<dyn SettingsStore>,
}
```

Production `TauriSettingsStore` wraps the `settings.json` Store returned by `StoreExt`. Tests use `MemorySettingsStore`. `update_appearance` and `migrate_legacy` must validate, save, then replace in-memory state; a save failure leaves the old state unchanged.

- [ ] **Step 6: Implement commands and event emission**

In `settings/commands.rs`, expose fixed error text only:

```rust
pub const SETTINGS_CHANGED_EVENT: &str = "settings://changed";

#[tauri::command]
pub async fn get_settings(state: State<'_, SettingsState>) -> Result<AppSettings, String>;

#[tauri::command]
pub async fn migrate_legacy_appearance(
    app: AppHandle,
    state: State<'_, SettingsState>,
    accent: Option<String>,
    scale: Option<f64>,
) -> Result<AppSettings, String>;

#[tauri::command]
pub async fn update_appearance(
    app: AppHandle,
    state: State<'_, SettingsState>,
    accent: String,
    scale: f64,
) -> Result<AppSettings, String>;
```

Both mutations emit the full sanitized `AppSettings` only after persistence succeeds.

- [ ] **Step 7: Initialize Store before existing usage setup**

In `lib.rs`, register `tauri_plugin_store::Builder::default().build()`, open `settings.json` during setup, construct/manage `SettingsState`, and add the three commands without changing the usage watcher lifecycle.

- [ ] **Step 8: Verify and commit Task 1**

Run:

```powershell
cargo test --manifest-path src-tauri/Cargo.toml settings::
cargo test --manifest-path src-tauri/Cargo.toml
cargo check --manifest-path src-tauri/Cargo.toml
cargo fmt --manifest-path src-tauri/Cargo.toml -- --check
git diff --check
```

Expected: settings tests and all existing 27 Rust tests pass; check/fmt/diff exit 0.

Commit:

```powershell
git add src-tauri package.json package-lock.json
git commit -m "feat: persist native desktop settings"
```

### Task 2: Move the React appearance flow from localStorage to native settings

**Files:**
- Create: `src/model/settings.ts`
- Create: `src/hooks/useAppSettings.ts`
- Create: `src/hooks/useAppSettings.test.tsx`
- Modify: `src/app/preferences.ts`
- Modify: `src/app/preferences.test.ts`
- Modify: `src/app/App.tsx`
- Modify: `src/app/App.test.tsx`

**Interfaces:**
- Consumes commands/events from Task 1.
- Produces `useAppSettings(): { settings, updateAppearance, error }`.

- [ ] **Step 1: Write failing hook tests**

Use deferred Tauri mocks to assert this exact lifecycle:

```ts
it("subscribes before loading and applies only newer native settings", async () => {
  const { result } = renderHook(() => useAppSettings());
  expect(listen).toHaveBeenCalledWith("settings://changed", expect.any(Function));
  expect(invoke).not.toHaveBeenCalledWith("get_settings");
  await resolveListener();
  expect(invoke).toHaveBeenCalledWith("get_settings");
  emitSettings(NATIVE_SETTINGS);
  resolveGetSettings(OLDER_SETTINGS);
  await waitFor(() => expect(result.current.settings).toEqual(NATIVE_SETTINGS));
});

it("migrates localStorage once and deletes it only after success", async () => {
  localStorage.setItem("codex-pulse.appearance", JSON.stringify({ accent: "#12abef", scale: 1.25 }));
  mockGetSettings({ ...DEFAULT_SETTINGS, migrations: { localStorageAppearance: false } });
  renderHook(() => useAppSettings());
  await waitFor(() => expect(invoke).toHaveBeenCalledWith("migrate_legacy_appearance", {
    accent: "#12ABEF", scale: 1.25,
  }));
  expect(localStorage.getItem("codex-pulse.appearance")).toBeNull();
});
```

- [ ] **Step 2: Run focused tests and verify RED**

Run `npm.cmd test -- src/hooks/useAppSettings.test.tsx`.

Expected: FAIL because the hook and settings DTO do not exist.

- [ ] **Step 3: Add the TypeScript mirror**

In `src/model/settings.ts`, mirror Rust exactly:

```ts
export interface AppSettings {
  schemaVersion: 1;
  revision: number;
  appearance: { accent: string; scale: number };
  desktop: {
    autostart: boolean;
    windowPosition: { monitorName: string; x: number; y: number } | null;
  };
  migrations: { localStorageAppearance: boolean };
}
```

- [ ] **Step 4: Implement listener-first native settings synchronization**

`useAppSettings` must register `settings://changed`, then invoke `get_settings`, and accept only a setting whose `revision` is greater than the current revision. If migration is incomplete, parse the old key with existing validators, call `migrate_legacy_appearance` even when the old key is absent, and remove the key only after success. `updateAppearance` calls the native command and retains the prior value on rejection. Cleanup must unlisten even when listener setup resolves after unmount.

- [ ] **Step 5: Replace App localStorage ownership**

`App.tsx` must derive CSS variables and scale from `useAppSettings`. Appearance controls call `updateAppearance`; no render/effect calls `savePreferences`. Keep the old parsing helpers only for migration, and display a fixed Chinese settings error with `role="status"` after native update failure.

- [ ] **Step 6: Verify and commit Task 2**

Run:

```powershell
npm.cmd test -- src/hooks/useAppSettings.test.tsx src/app/App.test.tsx src/app/preferences.test.ts
npm.cmd test
npm.cmd run build
git diff --check
```

Expected: new hook tests and all existing 40 frontend tests pass; build/diff exit 0.

Commit:

```powershell
git add src
git commit -m "feat: synchronize appearance with native settings"
```

### Task 3: Persist and restore DPI-safe multi-monitor window position

**Files:**
- Create: `src-tauri/src/desktop/mod.rs`
- Create: `src-tauri/src/desktop/position.rs`
- Create: `src-tauri/src/desktop/window.rs`
- Modify: `src-tauri/src/lib.rs`
- Modify: `src/hooks/windowSizing.ts`
- Modify: `src/hooks/windowSizing.test.ts`

**Interfaces:**
- Consumes: `SettingsState` and `SavedWindowPosition`.
- Produces: `MonitorGeometry`, `logical_offset_from_physical`, `restore_physical_position`, `start_position_persistence`, `show_main_window`.

- [ ] **Step 1: Write failing pure position tests**

Cover mixed DPI and missing monitors:

```rust
#[test]
fn restores_relative_logical_offset_on_a_scaled_named_monitor() {
    let saved = SavedWindowPosition { monitor_name: "DISPLAY2".into(), x: 100.0, y: 40.0 };
    let monitor = monitor("DISPLAY2", 1.5, rect(1920, 0, 2560, 1440), false);
    assert_eq!(restore_physical_position(&saved, &[monitor], size(342, 51)), point(2070, 60));
}

#[test]
fn missing_monitor_falls_back_to_primary_top_right_with_margin() {
    let saved = SavedWindowPosition { monitor_name: "REMOVED".into(), x: 10.0, y: 10.0 };
    let primary = monitor("DISPLAY1", 1.25, rect(0, 0, 1920, 1040), true);
    assert_eq!(restore_physical_position(&saved, &[primary], size(285, 43)), point(1615, 20));
}
```

- [ ] **Step 2: Run focused Rust tests and verify RED**

Run `cargo test --manifest-path src-tauri/Cargo.toml desktop::position`.

Expected: FAIL because the desktop position module does not exist.

- [ ] **Step 3: Implement unit-safe geometry**

`MonitorGeometry` stores physical work-area coordinates and `scale_factor`. Saving subtracts the work-area physical origin and divides by DPI. Restoring finds the named monitor, multiplies logical offsets by its DPI, adds the work-area origin, and clamps the entire physical window. Missing names select the primary monitor and use `16.0 * scale_factor` physical margin from top/right.

- [ ] **Step 4: Add the debounced move listener**

`start_position_persistence` listens for `WindowEvent::Moved`, sends a capacity-1/coalesced signal, and persists the latest relative logical position after 300 ms. It queries the current monitor only after the debounce, updates `SettingsState` under its single write path, and keeps fixed error text. Retain the listener/task guard in managed desktop state and flush the latest position on normal exit.

- [ ] **Step 5: Restore and revalidate before showing**

During setup, restore the main window after Store load. `show_main_window` re-queries monitors, restores/clamps using current window size, then calls `show` and `set_focus`. If monitor APIs fail, show without moving.

- [ ] **Step 6: Remove competing frontend position writes**

Keep `windowSizing.ts` responsible only for `LogicalSize`. Delete its `outerPosition/currentMonitor/setPosition` calls and the corresponding position permission usage from frontend tests. Rust is now the single owner of position.

- [ ] **Step 7: Verify and commit Task 3**

Run:

```powershell
cargo test --manifest-path src-tauri/Cargo.toml desktop::position
cargo test --manifest-path src-tauri/Cargo.toml
npm.cmd test -- src/hooks/windowSizing.test.ts
npm.cmd test
npm.cmd run build
git diff --check
```

Expected: geometry, Rust, frontend, and build checks pass.

Commit:

```powershell
git add src src-tauri
git commit -m "feat: restore multi-monitor capsule position"
```

### Task 4: Add opt-in autostart with rollback-safe state

**Files:**
- Create: `src-tauri/src/desktop/autostart.rs`
- Modify: `src-tauri/src/settings/commands.rs`
- Modify: `src-tauri/src/lib.rs`
- Modify: `src-tauri/Cargo.toml`
- Modify: `src-tauri/Cargo.lock`
- Modify: `src-tauri/capabilities/default.json`
- Modify: `package.json`
- Modify: `package-lock.json`
- Modify: `src/hooks/useAppSettings.ts`
- Modify: `src/hooks/useAppSettings.test.tsx`
- Modify: `src/app/App.tsx`
- Modify: `src/app/App.test.tsx`

**Interfaces:**
- Produces command: `set_autostart(enabled: bool) -> AppSettings`.
- Produces test seam: `AutostartPort { is_enabled, enable, disable }`.

- [ ] **Step 1: Write failing rollback tests**

```rust
#[tokio::test]
async fn failed_enable_keeps_persisted_autostart_false() {
    let port = FakeAutostart::failing_enable();
    let state = settings_state(AppSettings::default());
    let error = set_autostart_with(&port, &state, true).await.unwrap_err();
    assert_eq!(error.to_string(), "autostart operation failed");
    assert!(!state.current().await.desktop.autostart);
}

#[tokio::test]
async fn startup_reconciles_store_to_real_system_state() {
    let port = FakeAutostart::enabled();
    let state = settings_state(AppSettings::default());
    reconcile_autostart(&port, &state).await.unwrap();
    assert!(state.current().await.desktop.autostart);
}
```

- [ ] **Step 2: Run focused tests and verify RED**

Run `cargo test --manifest-path src-tauri/Cargo.toml desktop::autostart`.

Expected: FAIL because the port/controller do not exist.

- [ ] **Step 3: Add official Autostart dependencies and exact permissions**

Add `tauri-plugin-autostart = "2"`, `@tauri-apps/plugin-autostart: "^2"`, initialize the plugin with `MacosLauncher::LaunchAgent` and no extra arguments, and add only:

```json
"autostart:allow-is-enabled",
"autostart:allow-enable",
"autostart:allow-disable"
```

- [ ] **Step 4: Implement apply-then-persist semantics**

`set_autostart_with` calls the OS port first. Only after success does it persist `desktop.autostart` and emit `settings://changed`. On Store save failure, best-effort reverse the OS change and return fixed text. Startup calls `is_enabled` and reconciles Store to the actual system state. It never enables autostart because a file says `true`.

- [ ] **Step 5: Add the UI control and failure state**

Add a labeled checkbox `开机启动` in the expanded appearance section. `useAppSettings.setAutostart` invokes the native command and retains the prior checkbox on rejection. App tests assert default unchecked, explicit click invocation, success update, and rejection rollback/status text.

- [ ] **Step 6: Verify and commit Task 4**

Run:

```powershell
cargo test --manifest-path src-tauri/Cargo.toml desktop::autostart
cargo test --manifest-path src-tauri/Cargo.toml
npm.cmd test -- src/hooks/useAppSettings.test.tsx src/app/App.test.tsx
npm.cmd test
npm.cmd run build
cargo check --manifest-path src-tauri/Cargo.toml
cargo fmt --manifest-path src-tauri/Cargo.toml -- --check
git diff --check
```

Expected: autostart rollback/reconciliation tests, all Rust/frontend tests, build, check, fmt, and diff pass. Then commit:

```powershell
git add src src-tauri package.json package-lock.json
git commit -m "feat: add opt-in desktop autostart"
```

### Task 5: Add the native tray lifecycle

**Files:**
- Create: `src-tauri/src/desktop/tray.rs`
- Modify: `src-tauri/src/desktop/mod.rs`
- Modify: `src-tauri/src/lib.rs`
- Modify: `src-tauri/Cargo.toml`
- Modify: `src/app/App.tsx`
- Modify: `src/app/App.test.tsx`

**Interfaces:**
- Produces tray IDs: `show`, `autostart`, `settings`, `quit`.
- Produces event: `window://open-settings`.
- Consumes `show_main_window`, `set_autostart_with`, and managed settings state.

- [ ] **Step 1: Write failing tray action tests**

Keep platform APIs behind a reducer/port:

```rust
#[test]
fn left_click_toggles_visibility_and_never_exits() {
    assert_eq!(tray_action(TrayInput::LeftClick, false), TrayAction::Show);
    assert_eq!(tray_action(TrayInput::LeftClick, true), TrayAction::Hide);
}

#[test]
fn menu_ids_map_to_exact_actions() {
    assert_eq!(tray_action(TrayInput::Menu("show"), false), TrayAction::Show);
    assert_eq!(tray_action(TrayInput::Menu("settings"), false), TrayAction::OpenSettings);
    assert_eq!(tray_action(TrayInput::Menu("quit"), true), TrayAction::Quit);
}
```

- [ ] **Step 2: Run focused tests and verify RED**

Run `cargo test --manifest-path src-tauri/Cargo.toml desktop::tray`.

Expected: FAIL because tray state/actions do not exist.

- [ ] **Step 3: Enable and build the exact native tray menu**

Enable `tauri = { version = "2", features = ["tray-icon"] }`. Build one tray from the app default icon. Set `show_menu_on_left_click(false)`. Create exactly these items in order:

```text
显示悬浮窗
开机启动  (check item)
设置
退出
```

Left-button release toggles visibility. Right click opens the native menu. `显示悬浮窗` calls the same show path as left-click. `设置` shows the window and emits `window://open-settings`. `退出` flushes pending position persistence before `app.exit(0)`.

- [ ] **Step 4: Keep menu state synchronized**

After `settings://changed`, update the tray check item from `desktop.autostart`. A failed autostart toggle restores the previous check state. Menu labels and IDs are constants; no display name/path enters logs or errors.

- [ ] **Step 5: Handle open-settings in React**

Subscribe once to `window://open-settings`, set `expanded = true`, cancel any old collapse timer, and focus the appearance section. Add a delayed-listener cleanup test and an event test that expands from collapsed state.

- [ ] **Step 6: Verify and commit Task 5**

Run:

```powershell
cargo test --manifest-path src-tauri/Cargo.toml desktop::tray
cargo test --manifest-path src-tauri/Cargo.toml
npm.cmd test
npm.cmd run build
cargo check --manifest-path src-tauri/Cargo.toml
cargo fmt --manifest-path src-tauri/Cargo.toml -- --check
git diff --check
```

Commit:

```powershell
git add src src-tauri
git commit -m "feat: add native tray lifecycle"
```

### Task 6: Document, manually verify, and publish the desktop experience branch

**Files:**
- Modify: `README.md`
- Modify: `PRIVACY.md`
- Modify: `docs/superpowers/specs/2026-07-19-desktop-experience-design.md` only for confirmed implementation corrections.

**Interfaces:**
- Consumes all verified behavior from Tasks 1–5.
- Produces public setup/privacy/acceptance documentation.

- [ ] **Step 1: Update public documentation**

README must document tray actions, opt-in autostart, `settings.json`, localStorage migration, multi-monitor restore/fallback, and the exact development commands. PRIVACY must add:

```text
Stores: accent color, UI scale, autostart state, monitor name, and relative window position
```

It must continue to state uploads/telemetry are absent and `auth.json` is never read.

- [ ] **Step 2: Run the complete automated gate**

```powershell
npm.cmd test
npm.cmd run build
cargo test --manifest-path src-tauri/Cargo.toml
cargo check --manifest-path src-tauri/Cargo.toml
cargo fmt --manifest-path src-tauri/Cargo.toml -- --check
git diff --check
git status --short
```

Expected: all commands before status exit 0; status shows only intended docs/implementation changes before commit.

- [ ] **Step 3: Run bounded Tauri smoke and Windows acceptance**

Run `npm.cmd run tauri dev` and verify:

1. Tray left-click hides/shows the capsule.
2. Right-click shows exactly four required items.
3. Hidden window continues receiving usage updates.
4. Autostart starts unchecked; enabling survives app restart; disabling removes it.
5. Accent/scale migrate once from the old key and survive restart through `settings.json`.
6. Dragging persists position after restart.
7. Removing the saved display returns the capsule to primary top-right.
8. Exit leaves no Codex Pulse process.

Terminate the exact dev process tree after the bounded smoke. If GUI inspection is unavailable, report these items as manual acceptance still required; do not claim them verified.

- [ ] **Step 4: Commit docs and run final whole-branch review**

```powershell
git add README.md PRIVACY.md docs
git commit -m "docs: document desktop lifecycle settings"
```

Generate a full `main..HEAD` review package, fix every Critical/Important finding in one fix wave, rerun the complete gate, and push `codex/desktop-experience` only after the final review says ready.
