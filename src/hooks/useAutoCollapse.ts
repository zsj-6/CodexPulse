import { useCallback, useEffect, useRef } from "react";

interface Options {
  delayMs: number;
  enabled: boolean;
  onCollapse: () => void;
}

export function useAutoCollapse({ delayMs, enabled, onCollapse }: Options) {
  const timer = useRef<number | undefined>(undefined);

  const cancel = useCallback(() => {
    if (timer.current !== undefined) window.clearTimeout(timer.current);
    timer.current = undefined;
  }, []);

  const onPointerLeave = useCallback(() => {
    cancel();
    if (enabled) {
      timer.current = window.setTimeout(() => {
        timer.current = undefined;
        onCollapse();
      }, delayMs);
    }
  }, [cancel, delayMs, enabled, onCollapse]);

  useEffect(() => {
    if (!enabled) cancel();
  }, [cancel, enabled]);

  useEffect(() => cancel, [cancel]);

  return {
    cancel,
    onPointerEnter: cancel,
    onPointerLeave,
    onFocusCapture: cancel,
  };
}
