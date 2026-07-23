# Codex Pulse Token History and Compact Redesign

**Date:** 2026-07-20  
**Status:** Approved design, pending implementation plan

## Scope

This iteration improves the existing Plus/Pro desktop experience. It does not add an OpenAI Admin API integration or require an API key. A later iteration may support API-key Codex users by reusing the token-history model without an allowance window.

The iteration delivers:

- long-press dragging from the compact and expanded surfaces;
- a smaller, light, consumer-style expanded card based on visual direction C v5;
- unambiguous current-session and today token totals;
- a seven-point trend aligned to the actual Codex weekly allowance cycle;
- an original twelve-cycle rounded-square heatmap;
- local-only aggregation from Codex session JSONL.

## Compact Capsule

- Keep the compact width at 228 logical pixels at 100% UI scale.
- Increase its logical height from 34 to approximately 40 pixels.
- Remove the `1周`/`7天` duration label.
- Show, in order: status dot, remaining percentage, remaining-percentage bar, reset countdown, expand/collapse affordance.
- Format the countdown as `6days 16h`, with lowercase `days` and `h`.
- Use tabular numerals and restrained letter spacing. Normal Chinese text must not use wide tracking.
- Continue to display the official remaining percentage. For example, `used_percent = 92` is displayed as `8%` remaining.

## Drag Interaction

- A primary-button press held for 200 ms on any non-control area starts native window dragging.
- This works in both compact and expanded states.
- A short click continues to expand or collapse the card.
- After a drag begins, the resulting click must not also toggle expansion.
- Color, scale, autostart, tabs, and other interactive controls never initiate a drag.
- Remove the separate three-dot drag target; the whole usable surface is the drag target.
- Native dragging uses Tauri `startDragging` and keeps the existing minimum capability.

## Expanded Card

Use the approved C v5 direction:

- light warm-neutral surface over the existing dark compact capsule;
- target approximately 280 × 330 logical pixels before user scale, growing only when content requires it;
- larger readable typography (roughly 11–19 logical pixels) with reduced empty space;
- rounded 18 px outer card, 10–14 px inner cards, subtle borders, and restrained shadow;
- purple/indigo is the data accent, derived from or harmonized with the user accent setting;
- three tabs: `概览`, `本周趋势`, and `热力图`.

### Overview

- Show the remaining allowance prominently.
- Show `当前会话 Token` and `今日消耗 Token` side by side.
- `当前会话 Token` is the latest active session's cumulative `total_token_usage`.
- `今日消耗 Token` is the sum of positive session-token deltas from the computer's local-calendar midnight to now.
- Do not call either number the account's total historical usage.

### Weekly Trend

- The week is the Codex allowance cycle, not a rolling seven-day window and not a Monday–Sunday calendar week.
- Derive the current cycle as `[resets_at - 10,080 minutes, resets_at)` from the latest valid weekly allowance window.
- Derive the preceding eleven cycles by subtracting exact seven-day intervals from that anchor.
- Display seven points for cycle days 1–7.
- Future days in the active cycle remain visually empty rather than showing zero consumption.
- Show cycle start/end timestamps and the cycle-to-date token total.

### Twelve-Cycle Heatmap

- Show twelve allowance cycles as columns and cycle days 1–7 as rows.
- Use fixed-size 14 × 14 logical-pixel rounded squares with a 4 px radius and fixed gaps, so cells never overlap at supported UI scales.
- Use an original neutral-to-purple intensity scale, not GitHub's green palette or copied layout.
- Outline the active cycle. Future cells are empty.
- Hover/focus reveals the local date, cycle day, and formatted token total.
- Include a compact low-to-high legend and the twelve-cycle aggregate.

## Local Token Aggregation

### Source and privacy boundary

- Read only `.codex/sessions/**/*.jsonl` under the validated local sessions root.
- Never read `auth.json`, API keys, prompts, responses, code, cookies, or project filenames.
- Parse only record timestamp, `payload.type`, `total_token_usage`, and allowance-window numeric fields.
- Do not upload data or add telemetry.
- Do not persist raw records or session identifiers.

### Calculation

1. Stream eligible JSONL files in a background task. Skip lines that cannot be token-count records before attempting JSON deserialization.
2. Treat each validated JSONL file as one internal session stream.
3. Sort token-count observations in timestamp order per stream.
4. For a nondecreasing counter, attribute `current_total - previous_total` to the later observation timestamp.
5. For a first observation in a new session segment, attribute its total from a zero baseline. If a counter decreases, start a new segment from zero.
6. Bucket positive deltas by local calendar date for `今日消耗 Token` and by allowance-cycle day for the weekly views.
7. Keep the derived twelve-cycle history in memory only. Recompute it at startup and update the active buckets from watcher events.

Because usage is observed at token-count record times, a delta that spans midnight is attributed to the later observation. The UI describes the result as a local estimate and shows a partial-data state when source history is incomplete.

### Bounded work

- Restrict startup history work to the twelve target cycles plus enough preceding observations to establish the oldest baseline.
- Stream rather than load whole files into memory.
- Apply explicit file/byte limits. If a limit is reached, return partial aggregates with a fixed, non-sensitive diagnostic instead of silently claiming completeness.
- Run aggregation off the UI thread. Overview renders immediately; history tabs show a skeleton until ready.

## State and Errors

- Extend the native usage payload with a separate optional history snapshot; do not overload allowance windows.
- Preserve the latest valid allowance display while history is loading or unavailable.
- A malformed or inaccessible history file is skipped with fixed diagnostics. No source line or path is surfaced to React.
- If no weekly allowance window exists, hide allowance-cycle views for this iteration and show the current-session token data only. This is the extension seam for future API-key support.
- Missing historical files produce an honest partial-data badge rather than zero-filled past weeks.

## Testing and Acceptance

### Automated

- long press at 199 ms does not drag; 200 ms does;
- compact and expanded non-control surfaces drag;
- short click toggles without dragging;
- controls never drag;
- a completed drag suppresses the toggle click;
- weekly duration label is absent and countdown renders lowercase `days`;
- current-session total is not labeled as account total;
- per-session cumulative records are differenced rather than summed;
- counters that reset create a new segment;
- today uses local midnight;
- cycle boundaries derive from the real reset anchor;
- future cycle days remain empty;
- twelve cycles × seven cells render without overlap at 75%, 100%, and 150% UI scales;
- malformed, symlinked, escaped, oversized, or incomplete sources do not leak content and produce partial/fixed errors;
- full frontend, Rust, build, format, and privacy-contract suites remain green.

### Manual Windows acceptance

- drag from multiple compact and expanded blank areas;
- verify short click and every settings control still work;
- verify the card is materially smaller and text more readable than the current expanded view;
- compare today and cycle totals against a controlled local session;
- inspect heatmap at 75%, 100%, and 150% and at mixed Windows DPI scales;
- restart and confirm recomputed history is stable without adding persisted history files.

## Deferred

- organization-wide OpenAI Usage API integration;
- Admin API key collection or storage;
- arbitrary API calls made outside Codex sessions;
- API-user cost estimates;
- persisted token-history databases or cloud sync.
