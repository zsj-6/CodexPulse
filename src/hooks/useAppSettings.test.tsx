import { act, cleanup, render, renderHook, waitFor } from "@testing-library/react";
import type { Event, UnlistenFn } from "@tauri-apps/api/event";
import { StrictMode } from "react";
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
  let settingsEventHandler: ((event: Event<AppSettings>) => void) | undefined;
  let autostartFailureHandler: ((event: Event<void>) => void) | undefined;

  beforeEach(() => {
    localStorage.clear();
    invoke.mockReset();
    listen.mockReset();
    settingsEventHandler = undefined;
    autostartFailureHandler = undefined;
  });

  afterEach(cleanup);

  it("subscribes before loading and applies only newer native settings", async () => {
    const listener = deferred<UnlistenFn>();
    const getSettings = deferred<AppSettings>();
    listen.mockImplementation((event, handler) => {
      if (event === "settings://changed") {
        settingsEventHandler = handler;
        return listener.promise;
      }
      autostartFailureHandler = handler;
      return Promise.resolve(vi.fn());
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
    act(() => settingsEventHandler?.({ payload: NATIVE_SETTINGS } as Event<AppSettings>));
    getSettings.resolve({ ...DEFAULT_SETTINGS, revision: 1 });

    await waitFor(() => expect(result.current.settings).toEqual(NATIVE_SETTINGS));
  });

  it("still loads settings when the optional tray failure listener is unavailable", async () => {
    listen.mockImplementation((event) => {
      if (event === "settings://changed") return Promise.resolve(vi.fn());
      return Promise.reject(new Error("event unavailable"));
    });
    invoke.mockImplementation((command) => {
      if (command === "get_settings") return Promise.resolve(NATIVE_SETTINGS);
      throw new Error(`Unexpected command: ${command}`);
    });

    const { result } = renderHook(() => useAppSettings());

    await waitFor(() => expect(result.current.settings).toEqual(NATIVE_SETTINGS));
  });

  it("accepts the first native revision zero and rejects later equal revisions", async () => {
    const revisionZero = {
      ...DEFAULT_SETTINGS,
      revision: 0,
      appearance: { accent: "#123456", scale: 1.25 },
    };
    listen.mockImplementation((event, handler) => {
      if (event === "settings://changed") settingsEventHandler = handler;
      else autostartFailureHandler = handler;
      return Promise.resolve(vi.fn());
    });
    invoke.mockImplementation((command) => {
      if (command === "get_settings") return Promise.resolve(revisionZero);
      throw new Error(`Unexpected command: ${command}`);
    });
    const { result } = renderHook(() => useAppSettings());

    await waitFor(() => expect(result.current.settings).toEqual(revisionZero));
    act(() => settingsEventHandler?.({
      payload: { ...revisionZero, appearance: { accent: "#FFFFFF", scale: 1.5 } },
    } as Event<AppSettings>));

    expect(result.current.settings).toEqual(revisionZero);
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
    listen.mockImplementation((event, handler) => {
      if (event === "settings://changed") settingsEventHandler = handler;
      else autostartFailureHandler = handler;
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
    act(() => settingsEventHandler?.({ payload: newer } as Event<AppSettings>));
    update.resolve({ ...NATIVE_SETTINGS, revision: 3, appearance: { accent: "#FFFFFF", scale: 1.5 } });
    await act(() => request);

    expect(result.current.settings).toEqual(newer);
    expect(result.current.error).toBeNull();
  });

  it("merges rapid field patches before either native update resolves", async () => {
    const accentUpdate = deferred<AppSettings>();
    const scaleUpdate = deferred<AppSettings>();
    let updateCall = 0;
    listen.mockResolvedValue(vi.fn());
    invoke.mockImplementation((command) => {
      if (command === "get_settings") return Promise.resolve(NATIVE_SETTINGS);
      if (command === "update_appearance") {
        updateCall += 1;
        return updateCall === 1 ? accentUpdate.promise : scaleUpdate.promise;
      }
      throw new Error(`Unexpected command: ${command}`);
    });
    const { result } = renderHook(() => useAppSettings());
    await waitFor(() => expect(result.current.settings).toEqual(NATIVE_SETTINGS));

    let accentRequest!: Promise<void>;
    let scaleRequest!: Promise<void>;
    act(() => {
      accentRequest = result.current.updateAppearance({ accent: "#FFFFFF" });
      scaleRequest = result.current.updateAppearance({ scale: 1.5 });
    });

    await waitFor(() => expect(invoke).toHaveBeenNthCalledWith(2, "update_appearance", {
      accent: "#FFFFFF",
      scale: 1.5,
    }));
    expect(invoke).toHaveBeenCalledTimes(2);

    accentUpdate.resolve({
      ...NATIVE_SETTINGS,
      revision: 3,
      appearance: { accent: "#FFFFFF", scale: 1.25 },
    });
    await act(() => accentRequest);

    await waitFor(() => expect(invoke).toHaveBeenNthCalledWith(3, "update_appearance", {
      accent: "#FFFFFF",
      scale: 1.5,
    }));

    scaleUpdate.resolve({
      ...NATIVE_SETTINGS,
      revision: 4,
      appearance: { accent: "#FFFFFF", scale: 1.5 },
    });
    await act(() => scaleRequest);

    expect(result.current.settings.appearance).toEqual({ accent: "#FFFFFF", scale: 1.5 });
  });

  it("serializes rapid appearance writes so native execution cannot reverse user intent", async () => {
    const accentUpdate = deferred<AppSettings>();
    const scaleUpdate = deferred<AppSettings>();
    const nextUpdate = deferred<AppSettings>();
    const updates = [accentUpdate, scaleUpdate, nextUpdate];
    let updateCall = 0;
    listen.mockResolvedValue(vi.fn());
    invoke.mockImplementation((command) => {
      if (command === "get_settings") return Promise.resolve(NATIVE_SETTINGS);
      if (command === "update_appearance") {
        const update = updates[updateCall];
        updateCall += 1;
        return update.promise;
      }
      throw new Error(`Unexpected command: ${command}`);
    });
    const { result } = renderHook(() => useAppSettings());
    await waitFor(() => expect(result.current.settings).toEqual(NATIVE_SETTINGS));

    let accentRequest!: Promise<void>;
    let scaleRequest!: Promise<void>;
    act(() => {
      accentRequest = result.current.updateAppearance({ accent: "#FFFFFF" });
      scaleRequest = result.current.updateAppearance({ scale: 1.5 });
    });

    await waitFor(() => expect(invoke).toHaveBeenCalledTimes(2));
    scaleUpdate.resolve({
      ...NATIVE_SETTINGS,
      revision: 4,
      appearance: { accent: "#FFFFFF", scale: 1.5 },
    });
    accentUpdate.resolve({
      ...NATIVE_SETTINGS,
      revision: 3,
      appearance: { accent: "#FFFFFF", scale: 1.25 },
    });
    await act(() => accentRequest);

    await waitFor(() => expect(invoke).toHaveBeenCalledTimes(3));
    expect(invoke).toHaveBeenNthCalledWith(3, "update_appearance", {
      accent: "#FFFFFF",
      scale: 1.5,
    });
    await act(() => scaleRequest);

    let nextRequest!: Promise<void>;
    act(() => {
      nextRequest = result.current.updateAppearance({ accent: "#111111" });
    });
    await waitFor(() => expect(invoke).toHaveBeenCalledTimes(4));
    expect(invoke).toHaveBeenNthCalledWith(4, "update_appearance", {
      accent: "#111111",
      scale: 1.5,
    });
    nextUpdate.resolve({
      ...NATIVE_SETTINGS,
      revision: 5,
      appearance: { accent: "#111111", scale: 1.5 },
    });
    await act(() => nextRequest);

    expect(result.current.settings.appearance).toEqual({ accent: "#111111", scale: 1.5 });
  });

  it("serializes same-field requests and keeps the newest successful draft", async () => {
    const firstAccent = deferred<AppSettings>();
    const latestAccent = deferred<AppSettings>();
    const scaleUpdate = deferred<AppSettings>();
    const updates = [firstAccent, latestAccent, scaleUpdate];
    let updateCall = 0;
    listen.mockResolvedValue(vi.fn());
    invoke.mockImplementation((command) => {
      if (command === "get_settings") return Promise.resolve(NATIVE_SETTINGS);
      if (command === "update_appearance") {
        const update = updates[updateCall];
        updateCall += 1;
        return update.promise;
      }
      throw new Error(`Unexpected command: ${command}`);
    });
    const { result } = renderHook(() => useAppSettings());
    await waitFor(() => expect(result.current.settings).toEqual(NATIVE_SETTINGS));

    let firstRequest!: Promise<void>;
    let latestRequest!: Promise<void>;
    act(() => {
      firstRequest = result.current.updateAppearance({ accent: "#111111" });
      latestRequest = result.current.updateAppearance({ accent: "#222222" });
    });
    firstAccent.resolve({
      ...NATIVE_SETTINGS,
      revision: 3,
      appearance: { accent: "#111111", scale: 1.25 },
    });
    await act(() => firstRequest);
    await waitFor(() => expect(invoke).toHaveBeenCalledTimes(3));
    latestAccent.resolve({
      ...NATIVE_SETTINGS,
      revision: 4,
      appearance: { accent: "#222222", scale: 1.25 },
    });
    await act(() => latestRequest);

    let scaleRequest!: Promise<void>;
    act(() => {
      scaleRequest = result.current.updateAppearance({ scale: 1.5 });
    });
    await waitFor(() => expect(invoke).toHaveBeenNthCalledWith(4, "update_appearance", {
      accent: "#222222",
      scale: 1.5,
    }));

    scaleUpdate.resolve({
      ...NATIVE_SETTINGS,
      revision: 5,
      appearance: { accent: "#222222", scale: 1.5 },
    });
    await act(() => scaleRequest);
  });

  it("reports the latest queued update failure after an earlier success", async () => {
    const first = deferred<AppSettings>();
    const latest = deferred<AppSettings>();
    let updateCall = 0;
    listen.mockResolvedValue(vi.fn());
    invoke.mockImplementation((command) => {
      if (command === "get_settings") return Promise.resolve(NATIVE_SETTINGS);
      if (command === "update_appearance") {
        updateCall += 1;
        return updateCall === 1 ? first.promise : latest.promise;
      }
      throw new Error(`Unexpected command: ${command}`);
    });
    const { result } = renderHook(() => useAppSettings());
    await waitFor(() => expect(result.current.settings).toEqual(NATIVE_SETTINGS));

    let firstRequest!: Promise<void>;
    let latestRequest!: Promise<void>;
    act(() => {
      firstRequest = result.current.updateAppearance({ accent: "#FFFFFF" });
      latestRequest = result.current.updateAppearance({ scale: 1.5 });
    });
    first.resolve({
      ...NATIVE_SETTINGS,
      revision: 3,
      appearance: { accent: "#FFFFFF", scale: 1.25 },
    });
    await act(() => firstRequest);
    latest.reject(new Error("latest private failure"));
    await act(() => latestRequest);

    expect(result.current.error).toBe("设置无法保存，请重试。");
  });

  it("continues the queue after an earlier failure and keeps the latest success", async () => {
    const first = deferred<AppSettings>();
    const latest = deferred<AppSettings>();
    let updateCall = 0;
    listen.mockResolvedValue(vi.fn());
    invoke.mockImplementation((command) => {
      if (command === "get_settings") return Promise.resolve(NATIVE_SETTINGS);
      if (command === "update_appearance") {
        updateCall += 1;
        return updateCall === 1 ? first.promise : latest.promise;
      }
      throw new Error(`Unexpected command: ${command}`);
    });
    const { result } = renderHook(() => useAppSettings());
    await waitFor(() => expect(result.current.settings).toEqual(NATIVE_SETTINGS));

    let firstRequest!: Promise<void>;
    let latestRequest!: Promise<void>;
    act(() => {
      firstRequest = result.current.updateAppearance({ accent: "#FFFFFF" });
      latestRequest = result.current.updateAppearance({ scale: 1.5 });
    });
    first.reject(new Error("earlier private failure"));
    await act(() => firstRequest);
    latest.resolve({
      ...NATIVE_SETTINGS,
      revision: 3,
      appearance: { accent: "#FFFFFF", scale: 1.5 },
    });
    await act(() => latestRequest);

    expect(result.current.error).toBeNull();
  });

  it("ignores update completion after unmount", async () => {
    const update = deferred<AppSettings>();
    listen.mockResolvedValue(vi.fn());
    invoke.mockImplementation((command) => {
      if (command === "get_settings") return Promise.resolve(NATIVE_SETTINGS);
      if (command === "update_appearance") return update.promise;
      throw new Error(`Unexpected command: ${command}`);
    });
    const { result, unmount } = renderHook(() => useAppSettings());
    await waitFor(() => expect(result.current.settings).toEqual(NATIVE_SETTINGS));
    const request = result.current.updateAppearance({ accent: "#FFFFFF" });

    unmount();
    update.resolve({
      ...NATIVE_SETTINGS,
      revision: 3,
      appearance: { accent: "#FFFFFF", scale: 1.25 },
    });
    await request;

    expect(result.current.settings).toEqual(NATIVE_SETTINGS);
    expect(result.current.error).toBeNull();
  });

  it("handles StrictMode effect replay with per-effect subscription cleanup and one migration", async () => {
    localStorage.setItem(
      "codex-pulse.appearance",
      JSON.stringify({ accent: "#12abef", scale: 1.25 }),
    );
    const unlisteners = [vi.fn(), vi.fn(), vi.fn(), vi.fn()];
    listen
      .mockResolvedValueOnce(unlisteners[0])
      .mockResolvedValueOnce(unlisteners[1])
      .mockResolvedValueOnce(unlisteners[2])
      .mockResolvedValueOnce(unlisteners[3]);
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
    function HookProbe() {
      useAppSettings();
      return null;
    }

    const { unmount } = render(<StrictMode><HookProbe /></StrictMode>);

    await waitFor(() => expect(listen).toHaveBeenCalledTimes(4));
    await waitFor(() => expect(unlisteners[0]).toHaveBeenCalledOnce());
    await waitFor(() => expect(unlisteners[1]).toHaveBeenCalledOnce());
    await waitFor(() => expect(invoke).toHaveBeenCalledTimes(2));
    expect(invoke).toHaveBeenCalledWith("get_settings");
    expect(invoke).toHaveBeenCalledWith("migrate_legacy_appearance", {
      accent: "#12ABEF",
      scale: 1.25,
    });
    expect(localStorage.getItem("codex-pulse.appearance")).toBeNull();

    unmount();
    expect(unlisteners[2]).toHaveBeenCalledOnce();
    expect(unlisteners[3]).toHaveBeenCalledOnce();
  });

  it("unlistens both delayed listeners when setup resolves after unmount", async () => {
    const settingsListener = deferred<UnlistenFn>();
    const failureListener = deferred<UnlistenFn>();
    const settingsUnlisten = vi.fn();
    const failureUnlisten = vi.fn();
    listen
      .mockReturnValueOnce(settingsListener.promise)
      .mockReturnValueOnce(failureListener.promise);
    const { unmount } = renderHook(() => useAppSettings());

    unmount();
    settingsListener.resolve(settingsUnlisten);
    failureListener.resolve(failureUnlisten);

    await waitFor(() => expect(settingsUnlisten).toHaveBeenCalledOnce());
    await waitFor(() => expect(failureUnlisten).toHaveBeenCalledOnce());
    expect(invoke).not.toHaveBeenCalledWith("get_settings");
  });

  it("invokes native autostart and applies the successful settings response", async () => {
    const enabled = {
      ...NATIVE_SETTINGS,
      revision: 3,
      desktop: { ...NATIVE_SETTINGS.desktop, autostart: true },
    };
    listen.mockResolvedValue(vi.fn());
    invoke.mockImplementation((command) => {
      if (command === "get_settings") return Promise.resolve(NATIVE_SETTINGS);
      if (command === "set_autostart") return Promise.resolve(enabled);
      throw new Error(`Unexpected command: ${command}`);
    });
    const { result } = renderHook(() => useAppSettings());
    await waitFor(() => expect(result.current.settings).toEqual(NATIVE_SETTINGS));

    await act(() => result.current.setAutostart(true));

    expect(invoke).toHaveBeenCalledWith("set_autostart", { enabled: true });
    expect(result.current.settings).toEqual(enabled);
    expect(result.current.error).toBeNull();
  });

  it("retains the prior autostart state and exposes fixed text after rejection", async () => {
    listen.mockResolvedValue(vi.fn());
    invoke.mockImplementation((command) => {
      if (command === "get_settings") return Promise.resolve(NATIVE_SETTINGS);
      if (command === "set_autostart") return Promise.reject(new Error("private registry detail"));
      throw new Error(`Unexpected command: ${command}`);
    });
    const { result } = renderHook(() => useAppSettings());
    await waitFor(() => expect(result.current.settings).toEqual(NATIVE_SETTINGS));

    await act(() => result.current.setAutostart(true));

    expect(result.current.settings.desktop.autostart).toBe(false);
    expect(result.current.error).toBe("开机启动设置失败，请重试。");
    expect(result.current.error).not.toContain("registry");
  });

  it("shows fixed text and retains system truth after a native tray autostart failure", async () => {
    listen.mockImplementation((event, handler) => {
      if (event === "settings://changed") settingsEventHandler = handler;
      else if (event === "autostart://failed") autostartFailureHandler = handler;
      return Promise.resolve(vi.fn());
    });
    invoke.mockImplementation((command) => {
      if (command === "get_settings") return Promise.resolve(NATIVE_SETTINGS);
      throw new Error(`Unexpected command: ${command}`);
    });
    const { result } = renderHook(() => useAppSettings());
    await waitFor(() => expect(result.current.settings).toEqual(NATIVE_SETTINGS));

    act(() => autostartFailureHandler?.({ payload: undefined } as Event<void>));

    expect(result.current.settings.desktop.autostart).toBe(false);
    expect(result.current.error).toBe("开机启动设置失败，请重试。");
  });

  it("clears a tray failure only after newer settings change autostart truth", async () => {
    listen.mockImplementation((event, handler) => {
      if (event === "settings://changed") settingsEventHandler = handler;
      else if (event === "autostart://failed") autostartFailureHandler = handler;
      return Promise.resolve(vi.fn());
    });
    invoke.mockImplementation((command) => {
      if (command === "get_settings") return Promise.resolve(NATIVE_SETTINGS);
      throw new Error(`Unexpected command: ${command}`);
    });
    const { result } = renderHook(() => useAppSettings());
    await waitFor(() => expect(result.current.settings).toEqual(NATIVE_SETTINGS));
    act(() => autostartFailureHandler?.({ payload: undefined } as Event<void>));
    expect(result.current.error).toBe("开机启动设置失败，请重试。");

    act(() => settingsEventHandler?.({
      payload: {
        ...NATIVE_SETTINGS,
        revision: 3,
        appearance: { ...NATIVE_SETTINGS.appearance, accent: "#FFFFFF" },
      },
    } as Event<AppSettings>));
    expect(result.current.error).toBe("开机启动设置失败，请重试。");

    act(() => settingsEventHandler?.({
      payload: {
        ...NATIVE_SETTINGS,
        revision: 4,
        desktop: { ...NATIVE_SETTINGS.desktop, autostart: true },
      },
    } as Event<AppSettings>));

    expect(result.current.settings.desktop.autostart).toBe(true);
    expect(result.current.error).toBeNull();
  });

  it("does not let a later appearance success suppress an autostart rejection", async () => {
    const autostart = deferred<AppSettings>();
    const appearance = deferred<AppSettings>();
    listen.mockResolvedValue(vi.fn());
    invoke.mockImplementation((command) => {
      if (command === "get_settings") return Promise.resolve(NATIVE_SETTINGS);
      if (command === "set_autostart") return autostart.promise;
      if (command === "update_appearance") return appearance.promise;
      throw new Error(`Unexpected command: ${command}`);
    });
    const { result } = renderHook(() => useAppSettings());
    await waitFor(() => expect(result.current.settings).toEqual(NATIVE_SETTINGS));

    let autostartRequest!: Promise<void>;
    let appearanceRequest!: Promise<void>;
    act(() => {
      autostartRequest = result.current.setAutostart(true);
      appearanceRequest = result.current.updateAppearance({ accent: "#FFFFFF" });
    });
    appearance.resolve({
      ...NATIVE_SETTINGS,
      revision: 3,
      appearance: { ...NATIVE_SETTINGS.appearance, accent: "#FFFFFF" },
    });
    await act(() => appearanceRequest);
    autostart.reject(new Error("private autostart failure"));
    await act(() => autostartRequest);

    expect(result.current.error).toBe("开机启动设置失败，请重试。");
  });

  it("does not let a later autostart success suppress an appearance rejection", async () => {
    const appearance = deferred<AppSettings>();
    const autostart = deferred<AppSettings>();
    listen.mockResolvedValue(vi.fn());
    invoke.mockImplementation((command) => {
      if (command === "get_settings") return Promise.resolve(NATIVE_SETTINGS);
      if (command === "update_appearance") return appearance.promise;
      if (command === "set_autostart") return autostart.promise;
      throw new Error(`Unexpected command: ${command}`);
    });
    const { result } = renderHook(() => useAppSettings());
    await waitFor(() => expect(result.current.settings).toEqual(NATIVE_SETTINGS));

    let appearanceRequest!: Promise<void>;
    let autostartRequest!: Promise<void>;
    act(() => {
      appearanceRequest = result.current.updateAppearance({ accent: "#FFFFFF" });
      autostartRequest = result.current.setAutostart(true);
    });
    autostart.resolve({
      ...NATIVE_SETTINGS,
      revision: 3,
      desktop: { ...NATIVE_SETTINGS.desktop, autostart: true },
    });
    await act(() => autostartRequest);
    appearance.reject(new Error("private appearance failure"));
    await act(() => appearanceRequest);

    expect(result.current.error).toBe("设置无法保存，请重试。");
  });
});
