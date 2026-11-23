import { useEffect, useState } from "react";
import { appApi, getAppInfo } from "../../features/app/api";
import { SyncDialog } from "../../features/cloud/SyncDialog";
import { useCloud } from "../../features/cloud/useCloud";
import { FocusScreen } from "../../features/focus/FocusScreen";
import { useFocusStore } from "../../features/focus/store";
import { GoalsScreen } from "../../features/plan/GoalsScreen";
import { PlanScreen } from "../../features/plan/PlanScreen";
import { usePlanStore } from "../../features/plan/store";
import { StatsScreen } from "../../features/stats/StatsScreen";
import { TradingScreen } from "../../features/trading/TradingScreen";
import { Sidebar, type Screen } from "./Sidebar";

export function MainWindow() {
  const [version, setVersion] = useState<string | null>(null);
  const [screen, setScreen] = useState<Screen>("focus");
  const [goalId, setGoalId] = useState<string | null>(null);
  const [syncOpen, setSyncOpen] = useState(false);
  const cloud = useCloud();
  const plan = usePlanStore((s) => s.view);
  const connectPlan = usePlanStore((s) => s.connect);
  const today = useFocusStore((s) => s.today);
  const connectFocus = useFocusStore((s) => s.connect);

  useEffect(() => {
    getAppInfo()
      .then((info) => setVersion(info.version))
      .catch(() => setVersion(null));
  }, []);
  useEffect(() => connectPlan(), [connectPlan]);
  // The sidebar's streak follows today's focus on every screen.
  useEffect(() => connectFocus(), [connectFocus]);
  // Settings and the manual log live on the Focus screen; the desk has its own.
  useEffect(
    () =>
      appApi.onUiRequest((action) => {
        if (action === "openTrading") setScreen("trading");
        else if (screen !== "focus") setScreen("focus");
      }),
    [screen],
  );

  const navigate = (to: Screen, goal?: string) => {
    setScreen(to);
    if (goal) setGoalId(goal);
  };

  return (
    <div className="flex h-full overflow-clip bg-[radial-gradient(1100px_700px_at_10%_6%,rgba(242,181,68,0.14),transparent_60%),radial-gradient(1000px_700px_at_94%_96%,rgba(108,182,255,0.10),transparent_60%)]">
      <Sidebar
        version={version}
        screen={screen}
        onNavigate={navigate}
        goals={plan?.goals ?? []}
        projects={plan?.projects ?? []}
        today={today}
        cloud={cloud}
        onOpenSync={() => setSyncOpen(true)}
      />
      <main className="flex min-w-0 flex-1 flex-col overflow-clip">
        {screen === "focus" && <FocusScreen onOpenPlan={() => navigate("plan")} />}
        {screen === "plan" && <PlanScreen onOpenGoals={(id) => navigate("goals", id)} />}
        {screen === "goals" && (
          <GoalsScreen
            selectedId={goalId}
            onSelect={setGoalId}
            onOpenPlan={() => navigate("plan")}
          />
        )}
        {screen === "stats" && <StatsScreen />}
        {screen === "trading" && <TradingScreen onFocusBlock={() => navigate("focus")} />}
      </main>
      {syncOpen && cloud && <SyncDialog status={cloud} onClose={() => setSyncOpen(false)} />}
    </div>
  );
}
