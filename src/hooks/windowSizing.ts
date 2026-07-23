import { clampScale } from "../app/preferences";
import { LogicalSize } from "@tauri-apps/api/dpi";
import { getCurrentWindow } from "@tauri-apps/api/window";

interface Size { width: number; height: number }
export type ExpandedView = "overview" | "trend" | "heatmap";
type ResizeOperation = (expanded: boolean, scale: number, view?: ExpandedView, contentHeight?: number) => Promise<void>;

const COMPACT_SIZE: Size = { width: 228, height: 40 };
const EXPANDED_SIZES: Record<ExpandedView, Size> = {
  overview: { width: 280, height: 330 },
  trend: { width: 280, height: 350 },
  heatmap: { width: 280, height: 368 },
};

export function windowLogicalSize(
  expanded: boolean,
  scale: number,
  view: ExpandedView = "overview",
  contentHeight?: number,
): Size {
  const base = expanded ? EXPANDED_SIZES[view] : COMPACT_SIZE;
  const logicalHeight = expanded && Number.isFinite(contentHeight) && (contentHeight as number) > 0
    ? Math.max(base.height, Math.ceil(contentHeight as number))
    : base.height;
  const safeScale = clampScale(scale);
  return {
    width: Math.round(base.width * safeScale),
    height: Math.round(logicalHeight * safeScale),
  };
}

export function createLatestWindowResizer(operation: ResizeOperation): ResizeOperation {
  let latestGeneration = 0;
  let queue: Promise<void> = Promise.resolve();

  return (expanded, scale, view = "overview", contentHeight) => {
    const generation = ++latestGeneration;
    const scheduled = queue.then(async () => {
      if (generation !== latestGeneration) return;
      await operation(expanded, scale, view, contentHeight);
    });
    queue = scheduled.catch(() => undefined);
    return scheduled;
  };
}

async function applyNativeWindowSize(
  expanded: boolean,
  scale: number,
  view: ExpandedView = "overview",
  contentHeight?: number,
): Promise<void> {
  if (!("__TAURI_INTERNALS__" in globalThis)) return;
  try {
    const appWindow = getCurrentWindow();
    const size = windowLogicalSize(expanded, scale, view, contentHeight);
    const logicalSize = new LogicalSize(size.width, size.height);
    await appWindow.setSize(logicalSize);
  } catch {
    // Window API availability varies by host; keep failures non-sensitive and non-fatal.
  }
}

export const resizeCapsuleWindow = createLatestWindowResizer(applyNativeWindowSize);
