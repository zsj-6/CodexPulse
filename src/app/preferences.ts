export interface AppearancePreferences {
  accent: string;
  scale: number;
}

export const PREFERENCES_KEY = "codex-pulse.appearance";
export const DEFAULT_PREFERENCES: AppearancePreferences = {
  accent: "#818CF8",
  scale: 1,
};

export function clampScale(value: number): number {
  if (!Number.isFinite(value)) return DEFAULT_PREFERENCES.scale;
  return Math.min(1.5, Math.max(0.75, value));
}

export function isValidAccent(value: unknown): value is string {
  return typeof value === "string" && /^#[0-9a-fA-F]{6}$/.test(value);
}

export function loadPreferences(): AppearancePreferences {
  if (typeof localStorage === "undefined") return DEFAULT_PREFERENCES;
  try {
    const stored = JSON.parse(localStorage.getItem(PREFERENCES_KEY) ?? "null") as Partial<AppearancePreferences> | null;
    if (!stored) return DEFAULT_PREFERENCES;
    return {
      accent: isValidAccent(stored.accent) ? stored.accent.toUpperCase() : DEFAULT_PREFERENCES.accent,
      scale: clampScale(Number(stored.scale)),
    };
  } catch {
    return DEFAULT_PREFERENCES;
  }
}

export function savePreferences(preferences: AppearancePreferences): void {
  if (typeof localStorage === "undefined") return;
  try {
    localStorage.setItem(PREFERENCES_KEY, JSON.stringify({
      accent: isValidAccent(preferences.accent) ? preferences.accent.toUpperCase() : DEFAULT_PREFERENCES.accent,
      scale: clampScale(preferences.scale),
    }));
  } catch {
    // Local appearance preferences are optional; storage failures stay local and non-sensitive.
  }
}

export function contrastForeground(accent: string): "#000000" | "#FFFFFF" {
  const channels = [accent.slice(1, 3), accent.slice(3, 5), accent.slice(5, 7)]
    .map((channel) => Number.parseInt(channel, 16) / 255)
    .map((channel) => channel <= 0.04045 ? channel / 12.92 : ((channel + 0.055) / 1.055) ** 2.4);
  const luminance = 0.2126 * channels[0] + 0.7152 * channels[1] + 0.0722 * channels[2];
  const blackContrast = (luminance + 0.05) / 0.05;
  const whiteContrast = 1.05 / (luminance + 0.05);
  return blackContrast >= whiteContrast ? "#000000" : "#FFFFFF";
}
