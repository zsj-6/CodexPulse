import { clampScale } from "../app/preferences";
import { LogicalSize } from "@tauri-apps/api/dpi";
import { getCurrentWindow } from "@tauri-apps/api/window";

interface Size { width: number; height: number }
type ResizeOperation = (expanded: boolean, scale: number) => Promise<void>;

const COMPACT_SIZE: Size = { width: 228, height: 34 };
const EXPANDED_SIZE: Size = { width: 300, height: 380 };

export function windowLogicalSize(expanded: boolean, scale: number): Size {
  const base = expanded ? EXPANDED_SIZE : COMPACT_SIZE;
  const safeScale = clampScale(scale);
  return {
    width: Math.round(base.width * safeScale),
    height: Math.round(base.height * safeScale),
  };
}

export function createLatestWindowResizer(operation: ResizeOperation): ResizeOperation {
  let latestGeneration = 0;
  let queue: Promise<void> = Promise.resolve();

  return (expanded, scale) => {
    const generation = ++latestGeneration;
    const scheduled = queue.then(async () => {
      if (generation !== latestGeneration) return;
      await operation(expanded, scale);
    });
    queue = scheduled.catch(() => undefined);
    return scheduled;
  };
}

async function applyNativeWindowSize(expanded: boolean, scale: number): Promise<void> {
  if (!("__TAURI_INTERNALS__" in globalThis)) return;
  try {
    const appWindow = getCurrentWindow();
    const size = windowLogicalSize(expanded, scale);
    const logicalSize = new LogicalSize(size.width, size.height);
    await appWindow.setSize(logicalSize);
  } catch {
    // Window API availability varies by host; keep failures non-sensitive and non-fatal.
  }
}

export const resizeCapsuleWindow = createLatestWindowResizer(applyNativeWindowSize);
