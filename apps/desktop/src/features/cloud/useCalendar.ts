import { useEffect, useState } from "react";
import { calendarApi, onCalendarChanged, type CalendarStatus } from "./api";

/** The Google Calendar connection, kept current. */
export function useCalendar(): CalendarStatus | null {
  const [status, setStatus] = useState<CalendarStatus | null>(null);
  useEffect(() => {
    let live = true;
    void calendarApi.status().then((s) => live && setStatus(s));
    const stop = onCalendarChanged(setStatus);
    return () => {
      live = false;
      stop();
    };
  }, []);
  return status;
}
