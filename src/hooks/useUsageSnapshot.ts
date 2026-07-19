import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useEffect, useState } from "react";
import type { UsageSnapshot } from "../model/usage";

export function useUsageSnapshot(): UsageSnapshot | null {
  const [snapshot, setSnapshot] = useState<UsageSnapshot | null>(null);

  useEffect(() => {
    let active = true;
    let unlisten: (() => void) | undefined;

    const updateSnapshot = (value: UsageSnapshot | null) => {
      if (!active || !value) return;
      setSnapshot((current) =>
        !current || value.observedAt > current.observedAt ? value : current,
      );
    };

    void invoke<UsageSnapshot | null>("get_usage_snapshot")
      .then(updateSnapshot)
      .catch(() => {});

    void listen<UsageSnapshot>("usage://snapshot", ({ payload }) => {
      updateSnapshot(payload);
    })
      .then((stopListening) => {
        if (active) unlisten = stopListening;
        else stopListening();
      })
      .catch(() => {});

    return () => {
      active = false;
      unlisten?.();
    };
  }, []);

  return snapshot;
}
