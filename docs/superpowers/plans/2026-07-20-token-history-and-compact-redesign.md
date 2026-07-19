# Codex Pulse Token History and Compact Redesign Implementation Plan

**Goal:** Deliver whole-surface long-press dragging, the approved compact/expanded visual redesign, and accurate local current-session/today/12-cycle token history for Plus and Pro accounts.

**Architecture:** Keep allowance polling and local history as separate native concerns. Rust scans only validated Codex session JSONL token-count records, converts cumulative counters into positive deltas, and exposes a bounded in-memory snapshot. React consumes that snapshot through a dedicated hook and renders the overview, cycle trend, and original rounded-square heatmap. API-key usage remains deferred, but the history model does not depend on subscription billing.

**Tech stack:** Tauri 2, Rust, React 19, TypeScript, Vitest/Testing Library, CSS, SVG.

**Source design:** `docs/superpowers/specs/2026-07-20-token-history-and-compact-redesign.md`

## Global constraints

- Preserve the current official remaining-allowance value while history loads or fails.
- Read only token-count fields from the validated sessions root. Never expose paths, prompts, responses, code, project names, credentials, or raw JSONL lines.
- Keep derived history in memory; do not create a database or telemetry.
- Use test-first changes and commit after each task is green.
- Build the standalone desktop executable with `tauri/custom-protocol`; a plain Cargo release build is not a valid acceptance artifact.

### Task 1: Complete whole-surface drag and compact copy

**Files:**
- Modify: `src/app/App.tsx`
- Modify: `src/app/App.css`
- Modify: `src/app/App.test.tsx`
- Modify: `src/model/usage.ts`
- Modify: `src/model/usage.test.ts`
- Modify: `src/components/DetailCard.tsx`

**Step 1: Finish the failing interaction tests**

Cover these exact cases with fake timers and a mocked `startDragging`:

- 199 ms press does not drag; 200 ms press does.
- Compact and expanded non-control surfaces both drag.
- A short primary click toggles expansion.
- Buttons, tabs, inputs, labels, links, and elements inside `[data-no-drag]` never start dragging.
- Pointer release/cancel clears the timer.
- The click following a completed drag is suppressed.
- The old three-dot drag control is absent.
- Compact mode contains no `1周` or `7天`; countdown renders `6days 16h`.
- The detail label is `当前会话 Token`, not `总令牌`.

Run: `npm test -- --run src/app/App.test.tsx src/model/usage.test.ts`

Expected before completion: at least one assertion fails for an unfinished behavior.

**Step 2: Implement the gesture as one state machine**

Use refs for the 200 ms timer, pointer id, drag-started flag, and click-suppression flag. Start only for the primary button and a non-interactive target. Call Tauri `startDragging()` after 200 ms. Clear all state on release, cancel, unmount, and rejected targets. Do not duplicate separate compact and expanded handlers.

Update formatters so compact countdown uses lowercase `days` and tabular numerals. Keep weekly duration formatting available only where the expanded view needs it.

**Step 3: Apply compact dimensions and typography**

Set the 100% logical compact target to approximately 228 × 40 px, remove the dedicated drag handle, and prevent wide letter-spacing on normal Chinese copy.

**Step 4: Verify and commit**

Run:

```powershell
npm test -- --run src/app/App.test.tsx src/model/usage.test.ts
npm run typecheck
git diff --check
```

Commit: `feat: improve floating window interaction`

### Task 2: Add the pure Rust token-history aggregation model

**Files:**
- Create: `src-tauri/src/history.rs`
- Modify: `src-tauri/src/lib.rs`

**Step 1: Write unit tests first**

Add table-driven Rust tests for:

- cumulative observations `10, 25, 40` becoming deltas `10, 15, 15`, never `75`;
- a decrease starting a new segment from zero;
- separate session streams never sharing baselines;
- local-midnight today bucketing;
- current cycle `[resets_at - 10080 minutes, resets_at)`;
- eleven previous cycles spaced by exact seven-day intervals;
- future active-cycle days represented as `None`, not zero;
- the returned history containing exactly 12 cycles × 7 days;
- checked arithmetic near numeric limits.

Run: `cargo test history --manifest-path src-tauri/Cargo.toml`

Expected: compilation fails because the new model is not implemented.

**Step 2: Implement pure domain types and aggregation**

Define serializable camelCase payloads equivalent to:

```rust
struct DailyTokenTotal { start_at: i64, tokens: Option<u64> }
struct TokenCycle { start_at: i64, end_at: i64, days: Vec<DailyTokenTotal>, total_tokens: u64 }
struct TokenHistorySnapshot { today_tokens: u64, cycles: Vec<TokenCycle>, observed_at: i64, partial: bool }
struct TokenObservation { observed_at: i64, total_tokens: u64 }
```

Implement a pure `aggregate_token_history` function. Sort observations within each session, difference each cumulative counter, treat the first value and post-reset value as deltas from zero, discard zero deltas, and bucket positive deltas by supplied local-day boundaries and allowance-cycle boundaries. Never infer local midnight inside Rust from a server timezone; receive the frontend-computed local midnight timestamp.

**Step 3: Verify and commit**

Run:

```powershell
cargo test history --manifest-path src-tauri/Cargo.toml
cargo fmt --manifest-path src-tauri/Cargo.toml -- --check
git diff --check
```

Commit: `feat: aggregate local token history`

### Task 3: Build a bounded, capability-safe history scanner

**Files:**
- Create: `src-tauri/src/history_source.rs`
- Modify: `src-tauri/src/lib.rs`
- Modify: `src-tauri/src/security.rs`

**Step 1: Add scanner security tests**

Use temporary fixtures to prove:

- only `.jsonl` descendants of `TrustedSessionsRoot` are considered;
- symlinks/reparse points and canonical paths escaping the root are rejected;
- malformed lines and unrelated event types are skipped;
- no returned error contains a path, JSON source line, prompt, or response;
- file-count and byte limits set `partial = true` with a fixed diagnostic;
- an observation immediately before the oldest target cycle is retained as the baseline;
- data older than that baseline is not retained in memory.

**Step 2: Implement streaming and limits**

Define `HistoryLimits { max_files, max_bytes }` with conservative defaults (`2048`, `1_073_741_824`) and `HistoryLoad { sessions, partial }`. Stream with buffered reads, prefilter for token-count markers before deserializing, and extract only timestamp, `payload.type`, and `total_token_usage`. Use checked counters and fixed non-sensitive errors. Run blocking filesystem work outside the UI thread.

**Step 3: Verify and commit**

Run:

```powershell
cargo test history_source --manifest-path src-tauri/Cargo.toml
cargo test security --manifest-path src-tauri/Cargo.toml
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
```

Commit: `feat: scan local token history safely`

### Task 4: Add managed history state and the Tauri command

**Files:**
- Create: `src-tauri/src/history_state.rs`
- Modify: `src-tauri/src/lib.rs`
- Modify: `src-tauri/src/main.rs`
- Modify: `src-tauri/capabilities/default.json`

**Step 1: Write state and command tests**

Cover initial loading, cache reuse, watcher invalidation, concurrent request coalescing, scan failure preserving allowance state, and absence of a valid weekly window returning an unavailable history result rather than invented calendar cycles.

**Step 2: Implement the runtime seam**

Add a managed `TokenHistoryState` containing the last snapshot, source fingerprint/invalidation generation, and one in-flight refresh. Register `get_token_history(today_start_at)`; it must select the latest valid 10,080-minute allowance window from native state so React cannot provide a fake reset anchor. Extend the existing watcher to invalidate only affected history state. Keep the prior snapshot visible while refreshing and never overload the allowance payload.

Add only the minimum capability needed for the new command.

**Step 3: Verify and commit**

Run:

```powershell
cargo test --manifest-path src-tauri/Cargo.toml
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
git diff --check
```

Commit: `feat: expose token history snapshot`

### Task 5: Add the frontend history contract and hook

**Files:**
- Create: `src/model/history.ts`
- Create: `src/model/history.test.ts`
- Create: `src/hooks/useTokenHistory.ts`
- Create: `src/hooks/useTokenHistory.test.tsx`
- Modify: `src/app/App.tsx`

**Step 1: Write contract and hook tests**

Test camelCase payload validation, exactly 12 cycles and 7 day slots, `null`/missing future values, local-midnight conversion across DST boundaries, loading/partial/error states, refresh after allowance updates, and stale async responses not replacing newer state.

**Step 2: Implement minimal types and hook**

Mirror the Rust snapshot types. Compute the current local midnight in the browser and invoke `get_token_history` without passing a reset timestamp. Return a discriminated state (`loading`, `ready`, `unavailable`, `error`) plus `refreshing`; sanitize command errors into fixed user copy.

**Step 3: Verify and commit**

Run:

```powershell
npm test -- --run src/model/history.test.ts src/hooks/useTokenHistory.test.tsx
npm run typecheck
git diff --check
```

Commit: `feat: load token history in the desktop UI`

### Task 6: Implement the approved overview, trend, and heatmap UI

**Files:**
- Modify: `src/components/DetailCard.tsx`
- Modify: `src/components/DetailCard.test.tsx`
- Create: `src/components/TokenOverview.tsx`
- Create: `src/components/TokenOverview.test.tsx`
- Create: `src/components/WeeklyTokenTrend.tsx`
- Create: `src/components/WeeklyTokenTrend.test.tsx`
- Create: `src/components/TokenHeatmap.tsx`
- Create: `src/components/TokenHeatmap.test.tsx`
- Modify: `src/app/App.css`
- Modify: `src/app/App.tsx`

**Step 1: Write accessible component tests**

Assert:

- tabs are `概览`, `本周趋势`, and `热力图` with keyboard navigation;
- current-session and today totals are side by side and correctly labelled;
- the trend has seven allowance-cycle points and accessible text equivalents;
- future days are empty, not rendered as zero;
- the heatmap has 84 focusable/described cells, 12 cycle columns, and 7 day rows;
- the active cycle is identified without color alone;
- partial/loading/unavailable states are honest;
- interactive tab/tooltip/settings regions carry the no-drag contract.

**Step 2: Implement the C v5 visual direction**

Build small focused components. Use SVG for the seven-point line chart and CSS grid for the heatmap. Use original neutral-to-indigo intensity bins, fixed 14 × 14 logical-pixel cells, 4 px corner radius, and fixed gaps. Keep all cells in normal layout so 75%, 100%, and 150% scaling cannot overlap. Provide hover and focus tooltips with local date, cycle day, and formatted token total.

Target approximately 280 × 330 logical px before scale, warm light surface, 18 px outer radius, 10–14 px inner radii, restrained borders/shadow, and readable 11–19 px type. Let content increase height only when necessary.

**Step 3: Integrate window sizing and full-surface dragging**

Update expanded dimensions after tab changes without moving the window off-screen. Keep long-press dragging available on non-control areas in every tab and settings panel.

**Step 4: Verify and commit**

Run:

```powershell
npm test -- --run
npm run typecheck
npm run build
git diff --check
```

Commit: `feat: add token trend and heatmap views`

### Task 7: Documentation, release build, and Windows acceptance

**Files:**
- Modify: `README.md`
- Modify: `PRIVACY.md`
- Modify: `.gitignore` only if a generated artifact needs exclusion

**Step 1: Document truthfully**

Document Plus/Pro scope, local-estimate semantics, midnight attribution, allowance-cycle anchoring, 12-cycle memory-only history, partial-data behavior, and the deferred API-key mode. State the privacy boundary explicitly.

**Step 2: Run the complete automated gate**

```powershell
npm test -- --run
npm run typecheck
npm run build
cargo test --manifest-path src-tauri/Cargo.toml
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
cargo check --manifest-path src-tauri/Cargo.toml
cargo fmt --manifest-path src-tauri/Cargo.toml -- --check
git diff --check
git status --short
```

Build the actual standalone artifact:

```powershell
cargo build --release --features tauri/custom-protocol --manifest-path src-tauri/Cargo.toml
```

Launch `src-tauri/target/release/codex-pulse.exe` without Vite running and confirm it loads bundled assets.

**Step 3: Complete manual Windows acceptance**

At 75%, 100%, and 150% UI scale, verify compact and expanded blank-area drag, short-click toggle, every interactive control, readable typography, stable window bounds, non-overlapping heatmap cells, correct current-session/today labels, and restart-stable recomputation. Test at least two Windows DPI settings if available.

**Step 4: Review, commit, and publish**

Review the diff against the approved design and privacy contract. Commit documentation with `docs: explain local token history`, then push the feature branch and update Draft PR #1 only after every gate and manual check passes.

## Completion criteria

- All automated commands above pass from a clean working tree.
- The custom-protocol release executable launches standalone.
- Manual drag, sizing, DPI, history, partial-data, and privacy acceptance passes.
- No API credential flow or Admin Usage API code is introduced.
- PR #1 describes the exact implemented behavior and remaining API-mode deferral.
