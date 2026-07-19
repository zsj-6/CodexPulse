import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useEffect, useState } from "react";
import type { UsageSnapshot } from "../model/usage";

export function useUsageSnapshot(): UsageSnapshot | null {
  const [snapshot, setSnapshot] = useState<UsageSnapshot | null>(null);

  useEffect(() => {
    let active = true;
    let unlisten: (() => void) | undefined;

    void invoke<UsageSnapshot | null>("get_usage_snapshot").then((value) => {
      if (active) setSnapshot(value);
    });

    void listen<UsageSnapshot>("usage://snapshot", ({ payload }) => {
      if (active) setSnapshot(payload);
    }).then((stopListening) => {
      if (active) unlisten = stopListening;
      else stopListening();
    });

    return () => {
      active = false;
      unlisten?.();
    };
  }, []);

  return snapshot;
}
