import { clampScale } from "../app/preferences";

interface Point { x: number; y: number }
interface Size { width: number; height: number }
interface WorkArea { position: Point; size: Size }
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

export function clampWindowPosition(position: Point, size: Size, workArea: WorkArea): Point {
  const maxX = Math.max(workArea.position.x, workArea.position.x + workArea.size.width - size.width);
  const maxY = Math.max(workArea.position.y, workArea.position.y + workArea.size.height - size.height);
  return {
    x: Math.min(maxX, Math.max(workArea.position.x, position.x)),
    y: Math.min(maxY, Math.max(workArea.position.y, position.y)),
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
    const { LogicalSize, PhysicalPosition } = await import("@tauri-apps/api/dpi");
    const { currentMonitor, getCurrentWindow } = await import("@tauri-apps/api/window");
    const appWindow = getCurrentWindow();
    const size = windowLogicalSize(expanded, scale);
    const logicalSize = new LogicalSize(size.width, size.height);
    const [position, monitor] = await Promise.all([appWindow.outerPosition(), currentMonitor()]);
    await appWindow.setSize(logicalSize);
    if (monitor) {
      const physicalSize = logicalSize.toPhysical(monitor.scaleFactor);
      const clamped = clampWindowPosition(position, physicalSize, monitor.workArea);
      if (clamped.x !== position.x || clamped.y !== position.y) {
        await appWindow.setPosition(new PhysicalPosition(clamped.x, clamped.y));
      }
    }
  } catch {
    // Window API availability varies by host; keep failures non-sensitive and non-fatal.
  }
}

export const resizeCapsuleWindow = createLatestWindowResizer(applyNativeWindowSize);
