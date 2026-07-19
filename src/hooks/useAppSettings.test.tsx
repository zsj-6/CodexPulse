import { act, cleanup, renderHook, waitFor } from "@testing-library/react";
import type { Event, UnlistenFn } from "@tauri-apps/api/event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { AppSettings } from "../model/settings";
import { useAppSettings } from "./useAppSettings";

const { invoke, listen } = vi.hoisted(() => ({
  invoke: vi.fn(),
  listen: vi.fn(),
}));

vi.mock("@tauri-apps/api/core", () => ({ invoke }));
vi.mock("@tauri-apps/api/event", () => ({ listen }));

const DEFAULT_SETTINGS: AppSettings = {
  schemaVersion: 1,
  revision: 0,
  appearance: { accent: "#818CF8", scale: 1 },
  desktop: { autostart: false, windowPosition: null },
  migrations: { localStorageAppearance: true },
};

const NATIVE_SETTINGS: AppSettings = {
  ...DEFAULT_SETTINGS,
  revision: 2,
  appearance: { accent: "#12ABEF", scale: 1.25 },
};

function deferred<T>() {
  let resolve!: (value: T) => void;
  let reject!: (reason?: unknown) => void;
  const promise = new Promise<T>((resolvePromise, rejectPromise) => {
    resolve = resolvePromise;
    reject = rejectPromise;
  });
  return { promise, resolve, reject };
}

describe("useAppSettings", () => {
  let eventHandler: ((event: Event<AppSettings>) => void) | undefined;

  beforeEach(() => {
    localStorage.clear();
    invoke.mockReset();
    listen.mockReset();
    eventHandler = undefined;
  });

  afterEach(cleanup);

  it("subscribes before loading and applies only newer native settings", async () => {
    const listener = deferred<UnlistenFn>();
    const getSettings = deferred<AppSettings>();
    listen.mockImplementation((_event, handler) => {
      eventHandler = handler;
      return listener.promise;
    });
    invoke.mockImplementation((command) => {
      if (command === "get_settings") return getSettings.promise;
      throw new Error(`Unexpected command: ${command}`);
    });

    const { result } = renderHook(() => useAppSettings());

    expect(listen).toHaveBeenCalledWith("settings://changed", expect.any(Function));
    expect(invoke).not.toHaveBeenCalledWith("get_settings");

    listener.resolve(vi.fn());
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("get_settings"));
    act(() => eventHandler?.({ payload: NATIVE_SETTINGS } as Event<AppSettings>));
    getSettings.resolve({ ...DEFAULT_SETTINGS, revision: 1 });

    await waitFor(() => expect(result.current.settings).toEqual(NATIVE_SETTINGS));
  });

  it("migrates localStorage once and deletes it only after success", async () => {
    localStorage.setItem(
      "codex-pulse.appearance",
      JSON.stringify({ accent: "#12abef", scale: 1.25 }),
    );
    listen.mockResolvedValue(vi.fn());
    invoke.mockImplementation((command) => {
      if (command === "get_settings") {
        return Promise.resolve({
          ...DEFAULT_SETTINGS,
          migrations: { localStorageAppearance: false },
        });
      }
      if (command === "migrate_legacy_appearance") {
        return Promise.resolve({ ...NATIVE_SETTINGS, revision: 1 });
      }
      throw new Error(`Unexpected command: ${command}`);
    });

    renderHook(() => useAppSettings());

    await waitFor(() => expect(invoke).toHaveBeenCalledWith("migrate_legacy_appearance", {
      accent: "#12ABEF",
      scale: 1.25,
    }));
    expect(localStorage.getItem("codex-pulse.appearance")).toBeNull();
  });

  it("persists migration completion with null values when no legacy key exists", async () => {
    listen.mockResolvedValue(vi.fn());
    invoke.mockImplementation((command) => {
      if (command === "get_settings") {
        return Promise.resolve({
          ...DEFAULT_SETTINGS,
          migrations: { localStorageAppearance: false },
        });
      }
      if (command === "migrate_legacy_appearance") return Promise.resolve(NATIVE_SETTINGS);
      throw new Error(`Unexpected command: ${command}`);
    });

    renderHook(() => useAppSettings());

    await waitFor(() => expect(invoke).toHaveBeenCalledWith("migrate_legacy_appearance", {
      accent: null,
      scale: null,
    }));
  });

  it("keeps legacy storage after a rejected migration so the next launch can retry", async () => {
    localStorage.setItem(
      "codex-pulse.appearance",
      JSON.stringify({ accent: "#12abef", scale: 1.25 }),
    );
    listen.mockResolvedValue(vi.fn());
    invoke.mockImplementation((command) => {
      if (command === "get_settings") {
        return Promise.resolve({
          ...DEFAULT_SETTINGS,
          migrations: { localStorageAppearance: false },
        });
      }
      if (command === "migrate_legacy_appearance") return Promise.reject(new Error("private"));
      throw new Error(`Unexpected command: ${command}`);
    });

    renderHook(() => useAppSettings());

    await waitFor(() => expect(invoke).toHaveBeenCalledWith("migrate_legacy_appearance", {
      accent: "#12ABEF",
      scale: 1.25,
    }));
    expect(localStorage.getItem("codex-pulse.appearance")).not.toBeNull();
  });

  it("removes legacy storage when migration succeeds after unmount", async () => {
    const migration = deferred<AppSettings>();
    localStorage.setItem(
      "codex-pulse.appearance",
      JSON.stringify({ accent: "#12abef", scale: 1.25 }),
    );
    listen.mockResolvedValue(vi.fn());
    invoke.mockImplementation((command) => {
      if (command === "get_settings") {
        return Promise.resolve({
          ...DEFAULT_SETTINGS,
          migrations: { localStorageAppearance: false },
        });
      }
      if (command === "migrate_legacy_appearance") return migration.promise;
      throw new Error(`Unexpected command: ${command}`);
    });
    const { unmount } = renderHook(() => useAppSettings());
    await waitFor(() => expect(invoke).toHaveBeenCalledWith("migrate_legacy_appearance", {
      accent: "#12ABEF",
      scale: 1.25,
    }));

    unmount();
    migration.resolve(NATIVE_SETTINGS);

    await waitFor(() => expect(localStorage.getItem("codex-pulse.appearance")).toBeNull());
  });

  it("retains prior appearance and exposes fixed status after a native update failure", async () => {
    listen.mockResolvedValue(vi.fn());
    invoke.mockImplementation((command) => {
      if (command === "get_settings") return Promise.resolve(NATIVE_SETTINGS);
      if (command === "update_appearance") return Promise.reject(new Error("private path"));
      throw new Error(`Unexpected command: ${command}`);
    });
    const { result } = renderHook(() => useAppSettings());
    await waitFor(() => expect(result.current.settings).toEqual(NATIVE_SETTINGS));

    await act(() => result.current.updateAppearance({ accent: "#FFFFFF", scale: 1.5 }));

    expect(invoke).toHaveBeenCalledWith("update_appearance", {
      accent: "#FFFFFF",
      scale: 1.5,
    });
    expect(result.current.settings).toEqual(NATIVE_SETTINGS);
    expect(result.current.error).toBe("设置无法保存，请重试。");
  });

  it("revision-gates command responses and clears an earlier update error on success", async () => {
    const update = deferred<AppSettings>();
    listen.mockImplementation((_event, handler) => {
      eventHandler = handler;
      return Promise.resolve(vi.fn());
    });
    invoke.mockImplementation((command) => {
      if (command === "get_settings") return Promise.resolve(NATIVE_SETTINGS);
      if (command === "update_appearance") return update.promise;
      throw new Error(`Unexpected command: ${command}`);
    });
    const { result } = renderHook(() => useAppSettings());
    await waitFor(() => expect(result.current.settings).toEqual(NATIVE_SETTINGS));

    let request!: Promise<void>;
    act(() => {
      request = result.current.updateAppearance({ accent: "#FFFFFF", scale: 1.5 });
    });
    const newer = { ...NATIVE_SETTINGS, revision: 4, appearance: { accent: "#000000", scale: 1 } };
    act(() => eventHandler?.({ payload: newer } as Event<AppSettings>));
    update.resolve({ ...NATIVE_SETTINGS, revision: 3, appearance: { accent: "#FFFFFF", scale: 1.5 } });
    await act(() => request);

    expect(result.current.settings).toEqual(newer);
    expect(result.current.error).toBeNull();
  });

  it("unlistens when listener setup resolves after unmount", async () => {
    const listener = deferred<UnlistenFn>();
    const unlisten = vi.fn();
    listen.mockReturnValue(listener.promise);
    const { unmount } = renderHook(() => useAppSettings());

    unmount();
    listener.resolve(unlisten);

    await waitFor(() => expect(unlisten).toHaveBeenCalledOnce());
    expect(invoke).not.toHaveBeenCalledWith("get_settings");
  });
});
