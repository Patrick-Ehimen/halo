import { create } from "zustand";
import { onPlanChanged, planApi, type DayPlan, type PlanView } from "./api";

type PlanState = {
  view: PlanView | null;
  /** Another day being looked at on the plan screen; null means today. */
  day: DayPlan | null;
  error: string | null;
  /** Loads the plan and follows changes from any window. Returns a cleanup. */
  connect: () => () => void;
  refresh: () => Promise<void>;
  /** Shows another day's plan (`YYYY-MM-DD`), or today again with null. */
  showDay: (date: string | null) => Promise<void>;
  /** Runs a change and reports a refusal as `error`. Resolves true when it worked. */
  run: (change: () => Promise<unknown>) => Promise<boolean>;
  clearError: () => void;
};

/** The day's plan and goals, as Rust built them. */
export const usePlanStore = create<PlanState>((set, get) => ({
  view: null,
  day: null,
  error: null,
  connect: () => {
    void get().refresh();
    return onPlanChanged(() => void get().refresh());
  },
  refresh: async () => {
    try {
      const shown = get().day?.date;
      const [view, day] = await Promise.all([
        planApi.view(),
        shown ? planApi.day(shown) : Promise.resolve(null),
      ]);
      // A day that has become today (past midnight) is shown as today.
      set({ view, day: day && !day.isToday ? day : null });
    } catch (e) {
      set({ error: e instanceof Error ? e.message : String(e) });
    }
  },
  showDay: async (date) => {
    if (date === null || date === get().view?.date) {
      set({ day: null });
      return;
    }
    try {
      const day = await planApi.day(date);
      set({ day: day.isToday ? null : day, error: null });
    } catch (e) {
      set({ error: e instanceof Error ? e.message : String(e) });
    }
  },
  run: async (change) => {
    try {
      await change();
      set({ error: null });
      // The plan://changed event refreshes every window; refresh here too in
      // case this window misses it.
      await get().refresh();
      return true;
    } catch (e) {
      set({ error: e instanceof Error ? e.message : String(e) });
      return false;
    }
  },
  clearError: () => set({ error: null }),
}));
