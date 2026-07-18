# Codex Pulse Core Local Monitor Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build a runnable Windows Tauri application that discovers local Codex session records, parses dynamic allowance windows and token usage, and displays them in a compact capsule that expands into a detail card.

**Architecture:** A Rust core discovers and tails Codex JSONL files, converts relevant records into a stable domain snapshot, and emits typed Tauri events. A React/TypeScript frontend renders the snapshot and owns only presentation state. This first vertical slice deliberately excludes API Costs, SQLite history, notifications, autostart, and release packaging; those are independent follow-on plans after the local monitor is proven.

**Tech Stack:** Tauri 2, Rust stable MSVC, React, TypeScript, Vite, Vitest, Testing Library, Serde, Tokio, notify, thiserror

## Global Constraints

- Development root is `D:\Tools\CodexPulse`.
- Windows 10/11 is the initial target.
- Never read `%USERPROFILE%\.codex\auth.json`.
- Never store prompts, responses, code, cookies, access tokens, or project filenames.
- Do not hard-code a five-hour window; render every valid window dynamically.
- Collapsed base size at 100% UI scale is 228 × 34 logical pixels.
- Expanded base size is approximately 300 × 230 logical pixels and may grow for extra windows.
- Pointer leave collapses after 1000 ms; re-entry and keyboard focus cancel collapse.
- UI scale is configurable from 75% through 150%.
- Every unavailable or stale value must be labeled; never replace missing data with a misleading zero.
- Use `npm.cmd` in PowerShell because the local execution policy blocks `npm.ps1`.
- Rust is currently absent; install stable MSVC and verify the Microsoft C++ build tools before compiling Tauri.

---

## Planned file structure

```text
CodexPulse/
├── package.json                         # frontend scripts and pinned dependency ranges
├── vite.config.ts                       # Vite/Vitest configuration
├── src/
│   ├── app/App.tsx                      # window-level snapshot and expansion orchestration
│   ├── app/App.test.tsx                 # capsule/card behavior tests
│   ├── components/AllowanceBar.tsx      # one dynamic allowance window
│   ├── components/Capsule.tsx           # 228×34 collapsed presentation
│   ├── components/DetailCard.tsx        # expanded allowance/token presentation
│   ├── hooks/useAutoCollapse.ts          # one-second cancellable collapse state
│   ├── hooks/useUsageSnapshot.ts         # Tauri initial query and event subscription
│   ├── model/usage.ts                    # TypeScript mirror of Rust DTOs
│   ├── styles/tokens.css                 # color, scale, sizing custom properties
│   ├── styles/window.css                 # transparent capsule/card window styling
│   └── test/setup.ts                     # DOM test matchers and Tauri mocks
└── src-tauri/
    ├── Cargo.toml                        # Rust dependencies
    ├── tauri.conf.json                   # transparent always-on-top window definition
    ├── capabilities/default.json         # minimum Tauri permissions
    └── src/
        ├── lib.rs                        # application setup and managed state
        ├── commands.rs                   # typed get_usage_snapshot command
        └── usage/
            ├── mod.rs                    # module exports
            ├── model.rs                  # stable DTOs and selection rules
            ├── parser.rs                 # content-free JSONL record parsing
            ├── discovery.rs              # safe session-tree discovery
            ├── watcher.rs                # initial load and filesystem tailing
            └── fixtures/
                ├── primary_only.jsonl    # sanitized current-format fixture
                ├── dual_window.jsonl     # primary + secondary fixture
                └── malformed_tail.jsonl  # incomplete final record fixture
```

### Task 1: Bootstrap a verified Tauri/React test baseline

**Files:**
- Create: `package.json`
- Create: `vite.config.ts`
- Create: `src/test/setup.ts`
- Create: `src-tauri/Cargo.toml`
- Create: `src-tauri/tauri.conf.json`
- Create: `src-tauri/capabilities/default.json`
- Modify generated: `src-tauri/src/lib.rs`
- Test: `src/smoke.test.ts`

**Interfaces:**
- Consumes: Rust stable MSVC, Node.js, Microsoft C++ Build Tools, WebView2.
- Produces: `npm.cmd test`, `npm.cmd run build`, `cargo test --manifest-path src-tauri/Cargo.toml`, and `npm.cmd run tauri dev` as the canonical commands.

- [ ] **Step 1: Verify or install Windows prerequisites**

Run:

```powershell
winget install --id Rustlang.Rustup --exact
rustup default stable-msvc
rustc --version
cargo --version
```

Expected: `rustc` and `cargo` report stable versions with an `-msvc` host. If compilation later reports missing `link.exe`, install Visual Studio Build Tools with the “Desktop development with C++” workload before continuing. WebView2 is normally present on supported Windows 10/11 systems.

- [ ] **Step 2: Scaffold Tauri 2 with the React TypeScript template without replacing docs or `.git`**

Run from `D:\Tools\CodexPulse`:

```powershell
npm.cmd create tauri-app@latest .scaffold -- --template react-ts --manager npm --identifier io.github.codexpulse.desktop --yes
Get-ChildItem -LiteralPath '.scaffold' -Force | Move-Item -Destination '.'
Remove-Item -LiteralPath '.scaffold'
npm.cmd install
```

Expected: `package.json`, `src/`, and `src-tauri/` exist beside `docs/`; the existing Git history and design documents remain unchanged.

- [ ] **Step 3: Add frontend test dependencies and scripts**

Run:

```powershell
npm.cmd install --save-dev vitest jsdom @testing-library/react @testing-library/jest-dom @testing-library/user-event
```

Set the scripts in `package.json` to:

```json
{
  "scripts": {
    "dev": "vite",
    "build": "tsc && vite build",
    "test": "vitest run",
    "test:watch": "vitest",
    "tauri": "tauri"
  }
}
```

- [ ] **Step 4: Write the failing frontend smoke test**

Create `src/smoke.test.ts`:

```ts
import { describe, expect, it } from "vitest";

describe("test baseline", () => {
  it("runs in jsdom", () => {
    expect(document.createElement("div").tagName).toBe("DIV");
  });
});
```

Configure `vite.config.ts`:

```ts
import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  server: { port: 1420, strictPort: true, watch: { ignored: ["**/src-tauri/**"] } },
  test: { environment: "jsdom", setupFiles: ["./src/test/setup.ts"] },
});
```

Create `src/test/setup.ts`:

```ts
import "@testing-library/jest-dom/vitest";
```

- [ ] **Step 5: Run baseline verification**

Run:

```powershell
npm.cmd test
npm.cmd run build
cargo test --manifest-path src-tauri/Cargo.toml
```

Expected: one frontend smoke test passes, the frontend production build succeeds, and the generated Rust tests pass.

- [ ] **Step 6: Commit the baseline**

```powershell
git add package.json package-lock.json vite.config.ts src src-tauri
git commit -m "build: bootstrap Tauri React application"
```

### Task 2: Define stable usage DTOs and dynamic-window selection

**Files:**
- Create: `src-tauri/src/usage/mod.rs`
- Create: `src-tauri/src/usage/model.rs`
- Modify: `src-tauri/src/lib.rs`

**Interfaces:**
- Produces: `UsageSnapshot`, `AllowanceWindow`, `TokenUsage`, and `UsageSnapshot::most_constrained_window() -> Option<&AllowanceWindow>`.
- Consumes: no file-format types; domain DTOs remain independent of raw Codex JSON.

- [ ] **Step 1: Write failing model tests**

Add to `src-tauri/src/usage/model.rs` under `#[cfg(test)]`:

```rust
#[test]
fn remaining_percent_is_clamped() {
    assert_eq!(AllowanceWindow::remaining_from_used(-5.0), 100.0);
    assert_eq!(AllowanceWindow::remaining_from_used(6.0), 94.0);
    assert_eq!(AllowanceWindow::remaining_from_used(120.0), 0.0);
}

#[test]
fn selects_lowest_remaining_window() {
    let snapshot = UsageSnapshot::for_test(vec![
        AllowanceWindow::for_test("primary", 300, 75.0, 2_000),
        AllowanceWindow::for_test("secondary", 10_080, 20.0, 3_000),
    ]);
    assert_eq!(snapshot.most_constrained_window().unwrap().id, "secondary");
}
```

- [ ] **Step 2: Run tests to verify failure**

Run: `cargo test --manifest-path src-tauri/Cargo.toml usage::model`

Expected: FAIL because the domain types and constructors do not exist.

- [ ] **Step 3: Implement serializable domain types and selection**

Implement the public shape in `model.rs`:

```rust
use serde::Serialize;

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AllowanceWindow {
    pub id: String,
    pub used_percent: f64,
    pub remaining_percent: f64,
    pub window_minutes: u64,
    pub resets_at: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TokenUsage {
    pub input_tokens: u64,
    pub cached_input_tokens: u64,
    pub output_tokens: u64,
    pub reasoning_output_tokens: u64,
    pub total_tokens: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageSnapshot {
    pub windows: Vec<AllowanceWindow>,
    pub tokens: TokenUsage,
    pub observed_at: i64,
    pub stale: bool,
}

impl AllowanceWindow {
    pub fn remaining_from_used(used: f64) -> f64 { (100.0 - used).clamp(0.0, 100.0) }
}

impl UsageSnapshot {
    pub fn most_constrained_window(&self) -> Option<&AllowanceWindow> {
        self.windows.iter().min_by(|a, b| {
            a.remaining_percent.total_cmp(&b.remaining_percent)
                .then_with(|| a.resets_at.cmp(&b.resets_at))
        })
    }
}
```

Test-only constructors may live inside the test module rather than the production API.

- [ ] **Step 4: Run model tests**

Run: `cargo test --manifest-path src-tauri/Cargo.toml usage::model`

Expected: both tests PASS.

- [ ] **Step 5: Commit domain types**

```powershell
git add src-tauri/src/usage src-tauri/src/lib.rs
git commit -m "feat: define usage snapshot domain model"
```

### Task 3: Parse sanitized Codex token-count records defensively

**Files:**
- Create: `src-tauri/src/usage/parser.rs`
- Create: `src-tauri/src/usage/fixtures/primary_only.jsonl`
- Create: `src-tauri/src/usage/fixtures/dual_window.jsonl`
- Create: `src-tauri/src/usage/fixtures/malformed_tail.jsonl`
- Modify: `src-tauri/src/usage/mod.rs`

**Interfaces:**
- Consumes: one JSONL line as `&str`.
- Produces: `pub fn parse_usage_line(line: &str) -> Result<Option<UsageSnapshot>, ParseUsageError>`.
- Privacy contract: raw prompt/response values are never copied into returned types or errors.

- [ ] **Step 1: Add parser dependencies**

Add to `src-tauri/Cargo.toml`:

```toml
serde = { version = "1", features = ["derive"] }
serde_json = "1"
thiserror = "2"
```

- [ ] **Step 2: Add sanitized fixtures and failing tests**

Use a single representative fixture line shaped as follows, with no conversational content:

```json
{"timestamp":"2026-07-19T00:00:00Z","type":"event_msg","payload":{"type":"token_count","info":{"total_token_usage":{"input_tokens":1200,"cached_input_tokens":200,"output_tokens":300,"reasoning_output_tokens":100,"total_tokens":1500}},"rate_limits":{"primary":{"used_percent":6.0,"window_minutes":10080,"resets_at":1784998189},"secondary":null}}}
```

Add tests:

```rust
#[test]
fn parses_primary_allowance_and_tokens() {
    let line = include_str!("fixtures/primary_only.jsonl").trim();
    let snapshot = parse_usage_line(line).unwrap().unwrap();
    assert_eq!(snapshot.windows[0].window_minutes, 10_080);
    assert_eq!(snapshot.windows[0].remaining_percent, 94.0);
    assert_eq!(snapshot.tokens.cached_input_tokens, 200);
}

#[test]
fn ignores_unrelated_records_and_rejects_malformed_tail() {
    assert!(parse_usage_line(r#"{"type":"session_meta"}"#).unwrap().is_none());
    assert!(parse_usage_line(r#"{"type":"event_msg""#).is_err());
}
```

- [ ] **Step 3: Run parser tests to verify failure**

Run: `cargo test --manifest-path src-tauri/Cargo.toml usage::parser`

Expected: FAIL because `parse_usage_line` and `ParseUsageError` are undefined.

- [ ] **Step 4: Implement narrow raw structs and conversion**

Use private `Deserialize` structs that include only `type`, `payload.type`, token fields, and rate-limit fields. Implement:

```rust
#[derive(Debug, thiserror::Error)]
pub enum ParseUsageError {
    #[error("invalid Codex JSONL record")]
    InvalidJson(#[from] serde_json::Error),
}

pub fn parse_usage_line(line: &str) -> Result<Option<UsageSnapshot>, ParseUsageError> {
    let raw: RawEnvelope = serde_json::from_str(line)?;
    if raw.payload.as_ref().and_then(|p| p.kind.as_deref()) != Some("token_count") {
        return Ok(None);
    }
    Ok(raw.try_into_snapshot())
}
```

Conversion requirements: omit windows missing any of `used_percent`, `window_minutes`, or `resets_at`; accept primary-only or dual windows; default missing token subfields to zero only when a token-count record exists; set `observed_at` from the envelope timestamp; never include raw JSON in an error.

- [ ] **Step 5: Run parser and full Rust tests**

Run:

```powershell
cargo test --manifest-path src-tauri/Cargo.toml usage::parser
cargo test --manifest-path src-tauri/Cargo.toml
```

Expected: parser fixtures and all domain tests PASS.

- [ ] **Step 6: Commit the parser**

```powershell
git add src-tauri/Cargo.toml src-tauri/src/usage
git commit -m "feat: parse local Codex usage records"
```

### Task 4: Discover recent sessions and load the newest valid snapshot

**Files:**
- Create: `src-tauri/src/usage/discovery.rs`
- Modify: `src-tauri/src/usage/mod.rs`
- Test: unit tests in `src-tauri/src/usage/discovery.rs`

**Interfaces:**
- Produces: `pub fn session_root(home: &Path) -> PathBuf`, `pub fn recent_jsonl_files(root: &Path, limit: usize) -> Result<Vec<PathBuf>, DiscoveryError>`, and `pub fn newest_snapshot(files: &[PathBuf]) -> Result<Option<UsageSnapshot>, DiscoveryError>`.
- Consumes: `parse_usage_line` from Task 3.

- [ ] **Step 1: Write failing temporary-directory tests**

Add `tempfile = "3"` under `[dev-dependencies]`, then test that discovery:

```rust
#[test]
fn returns_newest_valid_snapshot_and_ignores_auth_json() {
    let temp = tempfile::tempdir().unwrap();
    write_fixture(temp.path().join("sessions/2026/07/old.jsonl"), OLD_FIXTURE);
    write_fixture(temp.path().join("sessions/2026/07/new.jsonl"), NEW_FIXTURE);
    write_fixture(temp.path().join("auth.json"), r#"{"access_token":"secret"}"#);
    let files = recent_jsonl_files(&temp.path().join("sessions"), 20).unwrap();
    assert_eq!(files.len(), 2);
    assert_eq!(newest_snapshot(&files).unwrap().unwrap().observed_at, NEW_TIMESTAMP);
}
```

- [ ] **Step 2: Verify the discovery test fails**

Run: `cargo test --manifest-path src-tauri/Cargo.toml usage::discovery`

Expected: FAIL because discovery functions are undefined.

- [ ] **Step 3: Implement bounded discovery and reverse line scanning**

Implementation rules:

```rust
pub const DEFAULT_DISCOVERY_LIMIT: usize = 40;

pub fn session_root(home: &Path) -> PathBuf {
    home.join(".codex").join("sessions")
}
```

Walk only beneath the supplied `sessions` root, retain `.jsonl` files, sort by modified time descending, and truncate to `limit`. Read each candidate from the end until the newest valid token-count record is found. A malformed final line is skipped without discarding earlier complete lines.

- [ ] **Step 4: Run discovery and full Rust tests**

Run:

```powershell
cargo test --manifest-path src-tauri/Cargo.toml usage::discovery
cargo test --manifest-path src-tauri/Cargo.toml
```

Expected: all tests PASS and no test opens a path outside its temporary `sessions` directory.

- [ ] **Step 5: Commit discovery**

```powershell
git add src-tauri/Cargo.toml src-tauri/src/usage
git commit -m "feat: discover recent Codex session usage"
```

### Task 5: Expose managed usage state through Tauri and refresh on filesystem changes

**Files:**
- Create: `src-tauri/src/usage/watcher.rs`
- Create: `src-tauri/src/commands.rs`
- Modify: `src-tauri/src/lib.rs`
- Modify: `src-tauri/Cargo.toml`

**Interfaces:**
- Produces: `UsageState(Arc<RwLock<Option<UsageSnapshot>>>)`, command `get_usage_snapshot() -> Option<UsageSnapshot>`, and frontend event `usage://snapshot` whose payload is `UsageSnapshot`.
- Consumes: Task 4 discovery and Task 3 parsing.

- [ ] **Step 1: Write a failing watcher state test**

```rust
#[tokio::test]
async fn replacing_state_keeps_only_latest_snapshot() {
    let state = UsageState::default();
    state.replace(snapshot_at(10)).await;
    state.replace(snapshot_at(20)).await;
    assert_eq!(state.current().await.unwrap().observed_at, 20);
}
```

- [ ] **Step 2: Run the test to verify failure**

Run: `cargo test --manifest-path src-tauri/Cargo.toml usage::watcher`

Expected: FAIL because `UsageState` does not exist.

- [ ] **Step 3: Implement state, command, and debounced refresh**

Add dependencies:

```toml
notify = "8"
tokio = { version = "1", features = ["rt-multi-thread", "sync", "time"] }
```

Implement the state contract:

```rust
#[derive(Clone, Default)]
pub struct UsageState(pub Arc<tokio::sync::RwLock<Option<UsageSnapshot>>>);

impl UsageState {
    pub async fn current(&self) -> Option<UsageSnapshot> { self.0.read().await.clone() }
    pub async fn replace(&self, snapshot: UsageSnapshot) { *self.0.write().await = Some(snapshot); }
}
```

The watcher observes only the resolved sessions directory, debounces bursts for 150 ms, reloads the affected JSONL file, replaces state only with a valid newer snapshot, and emits `usage://snapshot`. It logs paths only after replacing the user-profile prefix with `%USERPROFILE%`.

Expose in `commands.rs`:

```rust
#[tauri::command]
pub async fn get_usage_snapshot(state: tauri::State<'_, UsageState>) -> Result<Option<UsageSnapshot>, String> {
    Ok(state.current().await)
}
```

- [ ] **Step 4: Wire startup in `lib.rs`**

Manage one `UsageState`, register the command, start initial discovery in `setup`, and keep the watcher alive for the application lifetime. If the sessions directory is absent, start with `None` and do not fail application startup.

- [ ] **Step 5: Run Rust tests and check compilation**

Run:

```powershell
cargo test --manifest-path src-tauri/Cargo.toml
cargo check --manifest-path src-tauri/Cargo.toml
```

Expected: all tests PASS and `cargo check` completes without warnings introduced by this task.

- [ ] **Step 6: Commit the backend vertical slice**

```powershell
git add src-tauri
git commit -m "feat: stream Codex usage snapshots to Tauri"
```

### Task 6: Render the compact capsule and dynamic detail card

**Files:**
- Create: `src/model/usage.ts`
- Create: `src/hooks/useUsageSnapshot.ts`
- Create: `src/components/AllowanceBar.tsx`
- Create: `src/components/Capsule.tsx`
- Create: `src/components/DetailCard.tsx`
- Create: `src/app/App.tsx`
- Create: `src/app/App.test.tsx`
- Modify: `src/main.tsx`

**Interfaces:**
- Consumes: Tauri command `get_usage_snapshot` and event `usage://snapshot`.
- Produces: `UsageWindow`, `UsageSnapshot`, `useUsageSnapshot()`, `<Capsule />`, and `<DetailCard />`.

- [ ] **Step 1: Define the TypeScript mirror**

Create `src/model/usage.ts`:

```ts
export interface UsageWindow {
  id: string;
  usedPercent: number;
  remainingPercent: number;
  windowMinutes: number;
  resetsAt: number;
}

export interface TokenUsage {
  inputTokens: number;
  cachedInputTokens: number;
  outputTokens: number;
  reasoningOutputTokens: number;
  totalTokens: number;
}

export interface UsageSnapshot {
  windows: UsageWindow[];
  tokens: TokenUsage;
  observedAt: number;
  stale: boolean;
}
```

- [ ] **Step 2: Write failing UI tests for primary-only and dual-window snapshots**

In `App.test.tsx`, mock `useUsageSnapshot` and assert:

```tsx
it("shows the constrained window in the capsule and all windows when expanded", async () => {
  mockSnapshot(DUAL_WINDOW_SNAPSHOT);
  render(<App />);
  expect(screen.getByTestId("capsule-window")).toHaveTextContent("20%");
  await userEvent.click(screen.getByRole("button", { name: "展开额度详情" }));
  expect(screen.getAllByTestId("allowance-window")).toHaveLength(2);
});

it("labels missing data instead of showing zero", () => {
  mockSnapshot(null);
  render(<App />);
  expect(screen.getByText("等待 Codex 用量数据")).toBeInTheDocument();
  expect(screen.queryByText("0%")).not.toBeInTheDocument();
});
```

- [ ] **Step 3: Run UI tests to verify failure**

Run: `npm.cmd test -- src/app/App.test.tsx`

Expected: FAIL because the app components and hook do not exist.

- [ ] **Step 4: Implement the Tauri hook**

`useUsageSnapshot` invokes once, subscribes once, updates state, and unlistens on cleanup:

```ts
export function useUsageSnapshot(): UsageSnapshot | null {
  const [snapshot, setSnapshot] = useState<UsageSnapshot | null>(null);
  useEffect(() => {
    let active = true;
    let unlisten: (() => void) | undefined;
    invoke<UsageSnapshot | null>("get_usage_snapshot").then((value) => active && setSnapshot(value));
    listen<UsageSnapshot>("usage://snapshot", ({ payload }) => setSnapshot(payload)).then((fn) => {
      if (active) unlisten = fn; else fn();
    });
    return () => { active = false; unlisten?.(); };
  }, []);
  return snapshot;
}
```

- [ ] **Step 5: Implement capsule and detail components**

The capsule is a semantic button with `aria-expanded`, chooses the same constrained-window rule as Rust for presentation consistency, renders a four-pixel progress bar, and formats 300 minutes as `5h`, 10080 as `周`, otherwise a compact duration. DetailCard maps every window to `AllowanceBar`, shows exact local reset time, token totals, freshness, and no monetary estimate in this phase.

- [ ] **Step 6: Run frontend tests and build**

Run:

```powershell
npm.cmd test
npm.cmd run build
```

Expected: all UI tests PASS and Vite produces the production bundle.

- [ ] **Step 7: Commit the rendered local monitor**

```powershell
git add src
git commit -m "feat: render compact Codex usage monitor"
```

### Task 7: Add one-second collapse, theme color, and 75–150% scaling

**Files:**
- Create: `src/hooks/useAutoCollapse.ts`
- Create: `src/hooks/useAutoCollapse.test.ts`
- Create: `src/styles/tokens.css`
- Create: `src/styles/window.css`
- Modify: `src/app/App.tsx`
- Modify: `src/app/App.test.tsx`
- Modify: `src/main.tsx`
- Modify: `src-tauri/tauri.conf.json`

**Interfaces:**
- Produces: `useAutoCollapse({ delayMs, enabled, onCollapse })` and CSS variables `--ui-scale`, `--accent`, `--surface`, `--text`.
- Consumes: capsule/card components from Task 6.

- [ ] **Step 1: Write failing fake-timer tests**

```ts
it("collapses 1000 ms after pointer leave", () => {
  vi.useFakeTimers();
  const onCollapse = vi.fn();
  const { result } = renderHook(() => useAutoCollapse({ delayMs: 1000, enabled: true, onCollapse }));
  act(() => result.current.onPointerLeave());
  act(() => vi.advanceTimersByTime(999));
  expect(onCollapse).not.toHaveBeenCalled();
  act(() => vi.advanceTimersByTime(1));
  expect(onCollapse).toHaveBeenCalledOnce();
});

it("cancels collapse when the pointer returns", () => {
  vi.useFakeTimers();
  const onCollapse = vi.fn();
  const { result } = renderHook(() => useAutoCollapse({ delayMs: 1000, enabled: true, onCollapse }));
  act(() => result.current.onPointerLeave());
  act(() => result.current.onPointerEnter());
  act(() => vi.advanceTimersByTime(1000));
  expect(onCollapse).not.toHaveBeenCalled();
});
```

- [ ] **Step 2: Run tests to verify failure**

Run: `npm.cmd test -- src/hooks/useAutoCollapse.test.ts`

Expected: FAIL because the hook is undefined.

- [ ] **Step 3: Implement the cancellable timeout**

```ts
export function useAutoCollapse({ delayMs, enabled, onCollapse }: Options) {
  const timer = useRef<number>();
  const cancel = useCallback(() => { if (timer.current) window.clearTimeout(timer.current); timer.current = undefined; }, []);
  const onPointerLeave = useCallback(() => {
    cancel();
    if (enabled) timer.current = window.setTimeout(onCollapse, delayMs);
  }, [cancel, delayMs, enabled, onCollapse]);
  useEffect(() => cancel, [cancel]);
  return { onPointerEnter: cancel, onPointerLeave, onFocusCapture: cancel };
}
```

Also collapse on Escape and do not collapse while focus remains inside the card.

- [ ] **Step 4: Implement sizing and appearance tokens**

Use CSS variables:

```css
:root {
  --ui-scale: 1;
  --accent: #818cf8;
  --surface: #0f172a;
  --text: #ffffff;
}

.capsule {
  width: calc(228px * var(--ui-scale));
  height: calc(34px * var(--ui-scale));
  border-radius: 999px;
  background: var(--surface);
  color: var(--text);
}

.detail-card {
  width: calc(300px * var(--ui-scale));
  min-height: calc(230px * var(--ui-scale));
}
```

Clamp loaded scale to `0.75–1.5`; validate custom accent as `#RRGGBB`; compute black or white foreground from relative luminance. Persist these two preferences to `localStorage` in this phase, with migration to the settings store in the desktop-experience plan.

- [ ] **Step 5: Configure the transparent window**

In `tauri.conf.json`, configure one undecorated transparent window, initial size 228×34, resizable false, shadow false, always-on-top true, and visible true. Update physical size through Tauri when expansion or scale changes; clamp to the monitor work area.

- [ ] **Step 6: Run frontend and Rust verification**

Run:

```powershell
npm.cmd test
npm.cmd run build
cargo test --manifest-path src-tauri/Cargo.toml
cargo check --manifest-path src-tauri/Cargo.toml
```

Expected: tests pass, the production bundle builds, and Rust compiles.

- [ ] **Step 7: Manually verify the vertical slice**

Run: `npm.cmd run tauri dev`

Expected: a compact 228×34 capsule appears; it displays the active local Codex allowance, expands on click, lists every returned window, collapses one second after pointer exit, remains open while focused, responds to Escape, and respects 75%, 100%, and 150% scaling.

- [ ] **Step 8: Commit the completed core monitor**

```powershell
git add src src-tauri
git commit -m "feat: complete local Codex usage capsule"
```

### Task 8: Document privacy, setup, and follow-on boundaries

**Files:**
- Create: `README.md`
- Create: `PRIVACY.md`
- Create: `.gitignore`
- Modify: `docs/superpowers/specs/2026-07-19-codex-pulse-design.md` only if implementation reveals a confirmed contradiction.

**Interfaces:**
- Consumes: the verified behavior from Tasks 1–7.
- Produces: public setup, data-access, privacy, testing, and roadmap documentation.

- [ ] **Step 1: Write README verification checklist before prose**

Include these exact runnable commands:

```powershell
npm.cmd install
npm.cmd test
npm.cmd run build
cargo test --manifest-path src-tauri/Cargo.toml
npm.cmd run tauri dev
```

State that Rust stable MSVC, C++ Build Tools, and WebView2 are prerequisites, linking to `https://v2.tauri.app/start/prerequisites/`.

- [ ] **Step 2: Document the privacy boundary**

`PRIVACY.md` must explicitly list:

```text
Reads: %USERPROFILE%\.codex\sessions\**\*.jsonl
Never reads: %USERPROFILE%\.codex\auth.json
Stores in this phase: accent color and UI scale only
Uploads: nothing
Telemetry: none
```

Explain that only rate-limit and token-count fields are parsed in memory and that prompts, responses, code, cookies, access tokens, and project filenames are not copied.

- [ ] **Step 3: Add generated-file ignores**

`.gitignore` must contain:

```gitignore
node_modules/
dist/
src-tauri/target/
*.log
.idea/
.vscode/
```

- [ ] **Step 4: Run final vertical-slice verification**

Run:

```powershell
npm.cmd test
npm.cmd run build
cargo test --manifest-path src-tauri/Cargo.toml
cargo fmt --manifest-path src-tauri/Cargo.toml -- --check
git diff --check
git status --short
```

Expected: every command before `git status` succeeds; status shows only the intended documentation and ignore-file changes.

- [ ] **Step 5: Commit documentation**

```powershell
git add README.md PRIVACY.md .gitignore docs
git commit -m "docs: document local monitor setup and privacy"
```

## Follow-on plans after this vertical slice

1. **Desktop experience plan:** tray menu, start-at-login, native persisted settings, multi-monitor position restoration, semantic notifications, SQLite aggregate history, Chinese/English localization, and a full settings window.
2. **API and value plan:** Windows Credential Manager integration, OpenAI Usage/Costs provider, API-equivalent model pricing, custom exchange rate, provider health/backoff, and strict separation of actual cost from estimates.
3. **Release plan:** GitHub Actions, Windows installer targets, licenses and contribution files, sanitized fixture policy, performance measurements, release signing, and tagged artifacts.

Each follow-on plan starts only after the core local monitor passes its automated tests and Windows manual acceptance check.
