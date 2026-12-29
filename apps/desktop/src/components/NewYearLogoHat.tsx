import { useSyncExternalStore } from "react";
import { activeHoliday, getSeasonalTouchesEnabled, subscribeSeasonalTouches } from "../seasonalTouches";
import "./NewYearLogoHat.css";

/** Festive 2027 Year-of-the-Lamb hat perched on the top-left corner of the miniQ logo. */
export function NewYearLogoHat() {
  const enabled = useSyncExternalStore(
    subscribeSeasonalTouches,
    getSeasonalTouchesEnabled,
    getSeasonalTouchesEnabled,
  );
  const holiday = activeHoliday();
  if (!enabled || !holiday) return null;
  return (
    <img
      className="new-year-logo-hat"
      src="./holiday/lamb-hat-corner.png"
      alt=""
      aria-hidden="true"
      draggable={false}
    />
  );
}
