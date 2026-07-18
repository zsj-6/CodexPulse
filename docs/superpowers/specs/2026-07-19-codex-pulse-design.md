# Codex Pulse — Windows Desktop Usage Monitor Design

Date: 2026-07-19
Status: Approved design

## 1. Product goal

Codex Pulse is an open-source Windows desktop utility that keeps Codex usage visible without occupying meaningful screen space. It displays the active ChatGPT/Codex allowance, reset time, token totals, optional OpenAI API usage and costs, and an explicitly labeled API-equivalent value estimate for subscription usage.

The product is local-first. It does not require a Codex Pulse account or backend service, and it does not upload Codex activity.

## 2. MVP scope

The Windows MVP includes:

- A compact always-on-top capsule that expands into a detail card.
- Dynamic support for any allowance window returned by Codex, including five-hour, weekly, or simultaneous primary and secondary windows.
- Local Codex token and allowance monitoring from session JSONL records.
- Optional OpenAI API Usage and Costs integration when the user supplies an eligible administrative key.
- API-equivalent subscription value estimates with configurable pricing and currency.
- A system tray menu, optional start-at-login behavior, notifications, themes, custom accent colors, opacity, and UI scaling.
- Local aggregate history and a one-click history reset.
- Chinese and English UI strings, with Chinese as the initial development language and automatic system-language selection.

The MVP excludes:

- Cookie or browser-session extraction.
- Web scraping. A provider interface may be reserved for a future opt-in experimental reader, but no scraper ships in v1.
- Cloud sync, user accounts, telemetry, or a hosted service.
- Complex charts and team dashboards.

## 3. Platform and technology

- Desktop shell: Tauri.
- UI: React and TypeScript.
- Native core: Rust.
- Local persistence: SQLite for aggregates and JSON/TOML-style application preferences where appropriate.
- Secrets: Windows Credential Manager; API keys must never be written to ordinary configuration or logs.
- Initial platform: Windows 10/11. Architecture must avoid Windows-specific assumptions in domain models so a later macOS/Linux port remains possible.

React owns rendering and interaction. Rust owns file discovery and watching, parsing, aggregation, pricing, persistence, credentials, notifications, tray integration, start-at-login, and window control. Communication uses typed Tauri commands and events.

## 4. Data sources

### 4.1 Local Codex source

The primary source watches `%USERPROFILE%\.codex\sessions\**\*.jsonl` and reads only records required for usage monitoring. It must never read `.codex\auth.json`.

Known relevant fields include:

- `rate_limits.plan_type`
- `rate_limits.limit_name`
- `rate_limits.primary.used_percent`
- `rate_limits.primary.window_minutes`
- `rate_limits.primary.resets_at`
- Equivalent secondary-window fields when present
- `rate_limits.credits.balance`, `has_credits`, and `unlimited`
- Last and total token usage, including input, cached input, output, reasoning output, and total tokens

The parser must tolerate missing fields, new fields, truncated last lines, malformed records, and schema changes. It tails new content rather than repeatedly rescanning all history. On first run it discovers recent sessions, finds the newest valid allowance snapshot, and builds token aggregates without copying prompt or response content.

### 4.2 OpenAI API source

This optional provider calls official organization Usage and Costs endpoints. It is disabled until the user stores an eligible key in Windows Credential Manager. API data is labeled “OpenAI API” and remains visually separate from subscription estimates.

Default refresh interval is 60 seconds, with manual refresh, exponential backoff, and a visible last-success timestamp. A delayed or unavailable API must not block local Codex monitoring.

### 4.3 Provider boundary

Every source implements a common provider contract that reports:

- Provider identity and health
- Allowance windows
- Credit balance, if available
- Token deltas or aggregates
- Actual costs, if available
- Observation timestamp and source freshness

Provider failures remain isolated. The aggregate service combines only valid, fresh records and keeps actual API cost distinct from estimated subscription value.

## 5. Allowance and token calculations

The application must not hard-code a five-hour allowance.

For every returned window:

- Remaining percent is `clamp(100 - used_percent, 0, 100)`.
- `window_minutes` supplies a friendly label, such as “5 小时” for 300 or “每周” for 10080. Unknown durations use a generated duration label.
- `resets_at` is converted from Unix time to the user’s local time and also shown as a live countdown.
- If multiple windows exist, the expanded card shows all of them. The collapsed capsule shows the window that is currently more constrained, using remaining percentage first and time-to-reset as a tie-breaker.

Token totals are deduplicated by stable session/task identity and event position. Cached input and reasoning output are shown as detail fields. Reasoning output is not added again when it is already included in output-token totals.

## 6. Value estimation

The value estimate is informational and is always labeled “API 等值估算” / “API-equivalent estimate.” It is never described as a bill, refund, saving guaranteed by OpenAI, or official subscription value.

For a known model:

`estimate = (uncached_input × input_rate) + (cached_input × cached_rate) + (output × output_rate)`

where `uncached_input = max(input_tokens - cached_input_tokens, 0)`.

Prices are stored per million tokens with a source/update date. Users can override model mapping and rates. Unknown models produce “无法估算” until the user selects a mapping or custom rate; the application must not silently guess. Currency conversion uses a user-configurable exchange rate in v1 so the application does not depend on a third-party finance service.

The detail card can show today, week, and lifetime estimates. Actual API Costs data is presented in a separate section.

## 7. Window interaction and appearance

### 7.1 Collapsed capsule

- Base size at 100% UI scale: approximately 228 × 34 logical pixels.
- Contents: short window label, thin progress bar, remaining percentage, and compact reset countdown.
- No product title or monetary value in collapsed mode.
- Borderless, draggable, optionally always-on-top, and restored to the last valid monitor position.
- Clicking expands the detail card.

### 7.2 Expanded card

- Base size at 100% UI scale: approximately 300 × 230 logical pixels, allowed to grow vertically when a second allowance window or API section is present.
- Shows all allowance windows, precise reset time, token summary, API-equivalent estimate, source freshness, detailed-statistics entry, and settings entry.
- After the pointer leaves, a 1000 ms timer collapses the card. Re-entering cancels the timer. Opening settings or another child surface suspends auto-collapse.
- Escape collapses the card. Keyboard focus must not be discarded by automatic collapse.

### 7.3 Color and scaling

- Theme modes: follow system, light, and dark.
- Accent colors: presets plus a color picker and HEX input.
- UI scaling: 75% to 150%, live preview, and reset-to-default.
- Window dimensions, typography, spacing, and hit targets scale together.
- Text color switches automatically for contrast. Insufficient custom contrast triggers a warning and offers automatic correction.
- Normal, warning, and critical states use icons and text in addition to color. Users may disable semantic status colors.

### 7.4 Status thresholds and notifications

- Normal: remaining above 50%.
- Warning: 20% through 50%.
- Critical: below 20%.
- Optional notifications at 20%, 10%, limit reset, and provider failure/recovery.
- Notifications are edge-triggered and deduplicated per allowance window.

### 7.5 Tray behavior

The tray menu provides show/hide, refresh, settings, start-at-login, and exit. Closing the floating window hides it; explicit Exit terminates the application.

## 8. Settings

Settings are grouped into:

- General: language, always-on-top, auto-collapse, notifications, start-at-login.
- Appearance: theme, accent, opacity, scaling, semantic colors, live preview.
- Data: detected Codex path, local-provider health, optional API connection, refresh status, clear history.
- Estimate: currency, exchange rate, model mapping, rates, and pricing update date.
- Privacy/About: exactly what is read and stored, export diagnostics without content, version, licenses, and project links.

## 9. Persistence and privacy

SQLite stores aggregate observations only: timestamps, provider ID, model ID, token counts, allowance snapshots, value estimates, actual API costs, and provider health. It does not store prompts, responses, code, filenames from user projects, cookies, access tokens, or account credentials.

Diagnostics redact user names and absolute paths by default. Users can clear history from settings. The README and first-run screen clearly document local files accessed and why.

## 10. Error handling

- No Codex data: show a neutral setup state with path detection guidance.
- Stale data: retain the last valid snapshot, mark it stale, and show the last successful update.
- Malformed/truncated JSONL: ignore the incomplete record and resume when completed.
- Unknown schema: report unavailable fields rather than displaying zero as if it were real.
- Invalid API key/permissions: disable only the API provider and explain the required permission without exposing the key.
- Network failure: back off, retain last confirmed API values with stale labeling, and allow manual retry.
- Database failure: keep the current in-memory snapshot when possible, surface a recoverable error, and never delete or recreate storage without explicit user action.
- Off-screen window after monitor changes: clamp the window into the nearest active work area.

## 11. Testing and acceptance criteria

### Rust tests

- Parse current and fixture variants of allowance/token records.
- Handle primary-only, primary-plus-secondary, credits, missing fields, malformed lines, and file truncation.
- Deduplicate token events and compute daily/weekly/lifetime aggregates.
- Verify remaining percentage, window selection, reset countdown, pricing, cached-token math, and unknown-model behavior.
- Test provider isolation, freshness, retry/backoff, SQLite migrations, and credential abstraction.

### UI tests

- Capsule/card transitions, one-second collapse cancellation, keyboard focus, settings suspension, and Escape.
- Theme, custom colors, contrast correction, 75–150% scaling, dynamic second window, stale/error states, and localization.
- Notification threshold deduplication and tray commands.

### Windows verification

- Windows 10 and 11 smoke tests.
- 100%, 125%, and 150% OS display scaling.
- Multiple monitors, monitor removal, taskbar work areas, start-at-login, install/update/uninstall, and clean exit.
- Idle CPU and memory are measured while Codex is inactive; the watcher must not continuously rescan the session tree.

The MVP is acceptable when it can install on a clean Windows machine, detect local Codex usage without credentials, update a valid allowance within one second of a new local record, display dynamic windows accurately, preserve privacy boundaries, and remain unobtrusive in collapsed mode.

## 12. Open-source repository

The repository will include an OSI-compatible license selected before public release, contribution guidelines, issue templates, architecture notes, privacy documentation, sample sanitized fixtures, and GitHub Actions for formatting, linting, tests, and Windows builds. Generated installers are published through tagged releases after CI signing and release setup are defined.

## 13. Source notes

- OpenAI’s current Codex pricing page describes plan-dependent usage and no longer guarantees one universal five-hour window: https://learn.chatgpt.com/docs/pricing
- OpenAI API Usage and Costs documentation: https://platform.openai.com/docs/api-reference/usage
- The local field list was verified against current Codex session records on 2026-07-19; it remains an internal file format and therefore must be parsed defensively.
