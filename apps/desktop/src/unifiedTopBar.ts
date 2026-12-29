import { createContext, useContext } from "react";

/**
 * Host slot inside the desktop top bar (`AppMenuBar`) where the active
 * conversation toolbar portals so desktop chrome stays on a single row.
 */
export const UnifiedTopBarContext = createContext<HTMLElement | null>(null);

export function useUnifiedTopBarHost(): HTMLElement | null {
  return useContext(UnifiedTopBarContext);
}
