export interface AppSettings {
  schemaVersion: 1;
  revision: number;
  appearance: { accent: string; scale: number };
  desktop: {
    autostart: boolean;
    windowPosition: { monitorName: string; x: number; y: number } | null;
  };
  migrations: { localStorageAppearance: boolean };
}
