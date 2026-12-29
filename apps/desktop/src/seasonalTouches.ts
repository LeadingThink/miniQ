export const SEASONAL_STORAGE_KEY = "miniq.seasonalTouches";

export interface ActiveHoliday {
  id: "new-year";
  year: number;
  label: string;
}

const listeners = new Set<() => void>();

function readPreference(): boolean {
  try {
    return localStorage.getItem(SEASONAL_STORAGE_KEY) !== "off";
  } catch {
    return true;
  }
}

let cachedEnabled: boolean | null = null;

export function getSeasonalTouchesEnabled(): boolean {
  if (cachedEnabled === null) cachedEnabled = readPreference();
  return cachedEnabled;
}

export function setSeasonalTouchesEnabled(enabled: boolean): void {
  cachedEnabled = enabled;
  try {
    localStorage.setItem(SEASONAL_STORAGE_KEY, enabled ? "on" : "off");
  } catch {
    // Ignore restricted storage environments.
  }
  for (const listener of listeners) listener();
}

export function subscribeSeasonalTouches(listener: () => void): () => void {
  listeners.add(listener);
  const onStorage = (event: StorageEvent) => {
    if (event.key !== SEASONAL_STORAGE_KEY) return;
    cachedEnabled = readPreference();
    listener();
  };
  if (typeof window !== "undefined") window.addEventListener("storage", onStorage);
  return () => {
    listeners.delete(listener);
    if (typeof window !== "undefined") window.removeEventListener("storage", onStorage);
  };
}

/** Reset module cache in tests after mutating localStorage directly. */
export function resetSeasonalTouchesCache(): void {
  cachedEnabled = null;
}

/** Active New Year's Day window: Dec 28 through Jan 7 each year. */
export function activeHoliday(now: Date = new Date()): ActiveHoliday | null {
  const month = now.getMonth();
  const day = now.getDate();
  if (month === 11 && day >= 28) {
    const year = now.getFullYear() + 1;
    return { id: "new-year", year, label: `${year} 元旦快乐` };
  }
  if (month === 0 && day <= 7) {
    const year = now.getFullYear();
    return { id: "new-year", year, label: `${year} 元旦快乐` };
  }
  return null;
}
