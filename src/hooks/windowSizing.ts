import { clampScale } from "../app/preferences";

interface Point { x: number; y: number }
interface Size { width: number; height: number }
interface WorkArea { position: Point; size: Size }

const COMPACT_SIZE: Size = { width: 228, height: 34 };
const EXPANDED_SIZE: Size = { width: 300, height: 380 };

export function windowPhysicalSize(expanded: boolean, scale: number): Size {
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

export async function resizeCapsuleWindow(expanded: boolean, scale: number): Promise<void> {
  if (!("__TAURI_INTERNALS__" in globalThis)) return;
  try {
    const { PhysicalPosition, PhysicalSize } = await import("@tauri-apps/api/dpi");
    const { currentMonitor, getCurrentWindow } = await import("@tauri-apps/api/window");
    const appWindow = getCurrentWindow();
    const size = windowPhysicalSize(expanded, scale);
    const [position, monitor] = await Promise.all([appWindow.outerPosition(), currentMonitor()]);
    await appWindow.setSize(new PhysicalSize(size.width, size.height));
    if (monitor) {
      const clamped = clampWindowPosition(position, size, monitor.workArea);
      if (clamped.x !== position.x || clamped.y !== position.y) {
        await appWindow.setPosition(new PhysicalPosition(clamped.x, clamped.y));
      }
    }
  } catch {
    // Window API availability varies by host; keep failures non-sensitive and non-fatal.
  }
}
