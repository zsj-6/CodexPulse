import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useEffect, useMemo, useState } from "react";
import { isSnapshotStale, type UsageSnapshot } from "../model/usage";

export function useUsageSnapshot(): UsageSnapshot | null {
  const [snapshot, setSnapshot] = useState<UsageSnapshot | null>(null);
  const [nowSeconds, setNowSeconds] = useState(() => Date.now() / 1_000);

  useEffect(() => {
    let active = true;
    let unlisten: (() => void) | undefined;

    const updateSnapshot = (value: UsageSnapshot | null) => {
      if (!active || !value) return;
      setSnapshot((current) =>
        !current || value.observedAt > current.observedAt ? value : current,
      );
    };

    void (async () => {
      try {
        const stopListening = await listen<UsageSnapshot>("usage://snapshot", ({ payload }) => {
          updateSnapshot(payload);
        });
        if (active) unlisten = stopListening;
        else stopListening();
      } catch {
        // A host without the event API can still supply the command snapshot.
      }
      if (!active) return;
      try {
        updateSnapshot(await invoke<UsageSnapshot | null>("get_usage_snapshot"));
      } catch {
        // Keep the last event value and never expose host error details.
      }
    })();

    const freshnessTimer = globalThis.setInterval(
      () => setNowSeconds(Date.now() / 1_000),
      1_000,
    );

    return () => {
      active = false;
      unlisten?.();
      globalThis.clearInterval(freshnessTimer);
    };
  }, []);

  return useMemo(() => {
    if (!snapshot) return null;
    const stale = snapshot.stale || isSnapshotStale(snapshot.observedAt, nowSeconds);
    return stale === snapshot.stale ? snapshot : { ...snapshot, stale };
  }, [nowSeconds, snapshot]);
}
