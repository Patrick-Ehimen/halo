import { ConfirmDialog } from "@halo/ui";
import { CalendarDialog } from "../cloud/CalendarDialog";
import { useCalendar } from "../cloud/useCalendar";
import { useEffect, useState } from "react";
import { useFocusStore } from "../focus/store";
import { presetOf } from "../focus/format";
import { planApi, type BlockView, type DayPlan, type TaskForm, type TaskView } from "./api";
import { MoveDialog, ScheduleDialog, TaskDialog } from "./components/dialogs";
import { QuickAdd } from "./components/QuickAdd";
import { TaskRow } from "./components/TaskRow";
import { Timeline } from "./components/Timeline";
import { GoalRing, PaceBadge } from "./components/ui";
import { formOf, model, sessions } from "./model";
import { usePlanStore } from "./store";

type PlanScreenProps = { onOpenGoals: (goalId?: string) => void };

/**
 * Today plan: tasks grouped by the goals they move, and the day's timeline.
 * Steps back to earlier days (as a record) and ahead to later ones.
 */
export function PlanScreen({ onOpenGoals }: PlanScreenProps) {
  const { view, day, error, connect, run, clearError, showDay } = usePlanStore();
  const timer = useFocusStore((s) => s.snapshot);
  const connectTimer = useFocusStore((s) => s.connect);
  const [editing, setEditing] = useState<(TaskForm & { id?: string }) | null>(null);
  /** The task being put on the timeline, and its block when it already has one. */
  const [scheduling, setScheduling] = useState<{
    title: string;
    taskId: string | null;
    dueTime: string | null;
    block?: BlockView;
  } | null>(null);
  /** Tasks being moved to another day, and the day they're on now. */
  const [moving, setMoving] = useState<{
    title: string;
    subject: string;
    ids: string[];
    from: string | null;
  } | null>(null);
  const calendar = useCalendar();
  const [calendarOpen, setCalendarOpen] = useState(false);
  const [confirm, setConfirm] = useState<{
    title: string;
    message: string;
    action: () => Promise<unknown>;
    then?: () => void;
  } | null>(null);

  useEffect(() => connect(), [connect]);
  // Coming back to the plan starts on today.
  useEffect(() => () => void showDay(null), [showDay]);
  useEffect(() => connectTimer(), [connectTimer]);
  useEffect(() => {
    if (!error || editing || scheduling || moving) return;
    const t = setTimeout(clearError, 4000);
    return () => clearTimeout(t);
  }, [error, editing, scheduling, moving, clearError]);

  if (!view) {
    return (
      <div className="flex flex-1 items-center justify-center text-sm text-text-muted">
        {error ? `Plan unavailable: ${error}` : "Loading your plan"}
      </div>
    );
  }

  const shown: DayPlan = day ?? {
    date: view.date,
    dateLabel: view.dateLabel,
    title: "Today plan",
    isToday: true,
    isPast: false,
    prevDate: view.prevDate,
    nextDate: view.nextDate,
    nowMinute: view.nowMinute,
    tasks: view.today,
    blocks: view.blocks,
  };
  // Blocks go on the day shown; null keeps them on today.
  const blockDate = shown.isToday ? null : shown.date;
  const m = model(view, shown.tasks);
  const groups = m.groups();
  const canStart = timer?.status === "idle" && timer.phase === "focus";
  const activeGoals = view.goals.filter((g) => g.status === "active");
  const topLevel = shown.tasks.filter((t) => !t.parentId);
  const unfinished = topLevel.filter((t) => !t.completed);
  const plannedToday = unfinished.reduce(
    (n, t) => n + Math.max(0, t.estimateSessions - t.doneSessions),
    0,
  );
  const doneCount = topLevel.length - unfinished.length;
  const goalsToday = activeGoals.filter((g) => g.todaySessions > 0).length;
  const blockedTasks = new Set(shown.blocks.map((b) => b.taskId));
  const timed = shown.tasks.filter(
    (t) => t.dueMinute !== null && !t.completed && !blockedTasks.has(t.id),
  );
  const summary = shown.isPast
    ? topLevel.length === 0
      ? "Nothing was planned"
      : `${doneCount} of ${topLevel.length} ${topLevel.length === 1 ? "task" : "tasks"} done`
    : `${sessions(plannedToday)} planned${
        shown.isToday && goalsToday > 0
          ? ` toward ${goalsToday} ${goalsToday === 1 ? "goal" : "goals"}`
          : ""
      }`;
  const move = (t: TaskView) =>
    setMoving({
      title: "Move task",
      subject: t.title,
      ids: [t.id],
      from: t.plannedOn,
    });
  const moveUnfinished = () =>
    setMoving({
      title: "Move unfinished tasks",
      subject: `${unfinished.length} unfinished ${unfinished.length === 1 ? "task" : "tasks"} from ${shown.dateLabel}`,
      ids: unfinished.map((t) => t.id),
      from: shown.isPast ? null : shown.date,
    });

  const save = async (form: TaskForm, id?: string) => {
    const ok = await run(() => (id ? planApi.updateTask(id, form) : planApi.createTask(form)));
    if (ok) setEditing(null);
  };
  // One block per task: scheduling a task that has one edits it.
  const schedule = (t: TaskView) =>
    setScheduling({
      title: t.title,
      taskId: t.id,
      dueTime: t.dueTime,
      block: shown.blocks.find((b) => b.taskId === t.id),
    });
  const editBlock = (id: string) => {
    const block = shown.blocks.find((b) => b.id === id);
    if (block) setScheduling({ title: block.title, taskId: block.taskId, dueTime: null, block });
  };
  const askDeleteBlock = (block: BlockView) =>
    setConfirm({
      title: `Delete the ${block.label} block?`,
      message:
        block.kind === "event"
          ? `“${block.title}” comes off your timeline. It stays in Google Calendar.`
          : `“${block.title}” comes off the timeline. The task itself stays.`,
      action: () => planApi.deleteBlock(block.id),
      then: () => setScheduling(null),
    });
  const start = (t: TaskView) =>
    void run(() => planApi.startTask(t.id, timer ? presetOf(timer) : "pomodoro"));

  return (
    <>
      <header
        data-tauri-drag-region
        className="flex flex-wrap items-center gap-3 border-b border-hairline px-7 py-4"
      >
        <div data-tauri-drag-region className="flex flex-1 items-center gap-1">
          <DayStep
            label="Previous day"
            path="M15 6l-6 6 6 6"
            onClick={() => void showDay(shown.prevDate)}
          />
          <div data-tauri-drag-region className="min-w-0 px-1">
            <h1 className="text-lg font-semibold tracking-[-0.01em]">{shown.title}</h1>
            <p className="text-[13px] text-text-secondary">
              {shown.dateLabel} · {summary}
            </p>
          </div>
          <DayStep
            label="Next day"
            path="M9 6l6 6-6 6"
            onClick={() => void showDay(shown.nextDate)}
          />
          {!shown.isToday && (
            <button
              type="button"
              onClick={() => void showDay(null)}
              className="ml-1 h-9 rounded-full border border-white/8 bg-white/5 px-3 text-xs font-medium text-text-secondary hover:bg-white/8 hover:text-text"
            >
              Back to today
            </button>
          )}
        </div>
        {unfinished.length > 0 && (
          <button
            type="button"
            onClick={moveUnfinished}
            className="h-11 rounded-control border border-white/10 bg-control px-4 text-[13px] font-medium text-text hover:bg-white/9"
          >
            Move unfinished
          </button>
        )}
        {shown.isToday && calendar?.available && (
          <button
            type="button"
            onClick={() => setCalendarOpen(true)}
            className="flex h-9 items-center gap-1.5 rounded-full border border-white/8 bg-white/5 px-3 text-xs text-text-secondary hover:bg-white/8 hover:text-text"
          >
            <span
              aria-hidden="true"
              className={`size-1.5 rounded-full ${
                !calendar.connected ? "bg-white/25" : calendar.error ? "bg-alert" : "bg-shield"
              } ${calendar.importing || calendar.connecting ? "animate-pulse" : ""}`}
            />
            {!calendar.connected
              ? "Connect Google Calendar"
              : calendar.error
                ? "Google Calendar paused"
                : "Google Calendar synced"}
          </button>
        )}
        {!shown.isPast && (
          <button
            type="button"
            onClick={() =>
              setEditing({
                title: "",
                projectId: null,
                milestoneId: null,
                parentId: null,
                estimateSessions: 1,
                plannedOn: shown.date,
                dueTime: null,
                endTime: null,
                recurrence: null,
                description: "",
              })
            }
            className="h-11 rounded-control border border-white/10 bg-control px-4 text-[13px] font-medium text-text hover:bg-white/9"
          >
            New task
          </button>
        )}
      </header>

      <div className="flex min-h-0 flex-1 flex-col gap-[18px] overflow-auto px-7 pt-5 pb-6">
        {shown.isToday && (
          <section aria-label="Today moves your goals" className="flex flex-col gap-2.5">
            <div className="flex items-baseline justify-between">
              <p className="text-[11px] font-semibold tracking-[0.06em] text-text-muted uppercase">
                Today moves your goals
              </p>
              <button
                type="button"
                onClick={() => onOpenGoals()}
                className="min-h-9 text-xs font-medium text-focus"
              >
                All goals
              </button>
            </div>
            {activeGoals.length === 0 ? (
              <button
                type="button"
                onClick={() => onOpenGoals()}
                className="rounded-card border border-dashed border-white/14 p-4 text-[13px] text-text-secondary hover:bg-white/4"
              >
                Set a goal, so today’s sessions add up to something
              </button>
            ) : (
              <div className="flex flex-wrap gap-3">
                {activeGoals.map((g) => (
                  <button
                    key={g.id}
                    type="button"
                    onClick={() => onOpenGoals(g.id)}
                    className="flex min-w-[200px] flex-1 items-center gap-3 rounded-card border border-card-border bg-card px-3.5 py-3 text-left hover:bg-white/6"
                  >
                    <GoalRing
                      size={44}
                      stroke={5}
                      percent={g.percent}
                      color={g.color}
                      planned={g.targetSessions ? (g.todaySessions * 100) / g.targetSessions : 0}
                      label={`${g.percent}%`}
                    />
                    <span className="min-w-0 flex-1">
                      <span className="block truncate text-[13px] font-semibold">{g.title}</span>
                      <span className="mt-0.5 flex items-center gap-1.5 text-xs">
                        <span className="font-medium" style={{ color: g.color }}>
                          +{g.todaySessions} today
                        </span>
                        <PaceBadge pace={g.pace} />
                      </span>
                    </span>
                  </button>
                ))}
              </div>
            )}
          </section>
        )}

        {shown.isToday && (
          <QuickAdd preview={planApi.preview} onAdd={(text) => run(() => planApi.quickAdd(text))} />
        )}
        {error && !editing && !scheduling && !moving && (
          <p role="status" className="-mt-2 text-[13px] text-alert">
            {error}
          </p>
        )}

        <div className="flex flex-wrap gap-[18px]">
          <section
            aria-label="Tasks by goal"
            className="flex min-w-0 flex-[1_1_380px] flex-col gap-4"
          >
            {groups.length === 0 && (
              <p className="rounded-card border border-card-border bg-card p-5 text-[13px] text-text-secondary">
                {shown.isToday
                  ? "Nothing planned yet. Type a task above, like “write tests ~2 sessions #project”."
                  : shown.isPast
                    ? "Nothing was planned or finished on this day."
                    : "Nothing planned for this day yet. Add a task, or move one here."}
              </p>
            )}
            {groups.map(({ goal, tasks }) => (
              <div key={goal?.id ?? "none"} className="flex flex-col gap-2">
                <div className="flex items-center gap-2 px-0.5">
                  {goal ? (
                    <GoalRing size={16} stroke={2.6} percent={goal.percent} color={goal.color} />
                  ) : (
                    <span
                      className="size-4 rounded-full border-2 border-white/14"
                      aria-hidden="true"
                    />
                  )}
                  <h2 className="text-sm font-semibold">{goal?.title ?? "No goal"}</h2>
                  <span className="ml-auto text-xs text-text-muted">
                    {sessions(
                      tasks
                        .filter((t) => !t.completed)
                        .reduce((n, t) => n + Math.max(0, t.estimateSessions - t.doneSessions), 0),
                    )}
                  </span>
                </div>
                {tasks.map((t) => (
                  <TaskRow
                    key={t.id}
                    task={t}
                    color={m.colorOf(t)}
                    projectName={m.projectOf(t)?.name}
                    milestoneTitle={
                      t.milestoneId ? m.milestones.get(t.milestoneId)?.title : undefined
                    }
                    subtasks={m.subtasksOf(t)}
                    canStart={canStart}
                    onToggle={(x) =>
                      void run(() =>
                        x.completed ? planApi.reopenTask(x.id) : planApi.completeTask(x.id),
                      )
                    }
                    onStart={start}
                    onEdit={(x) => setEditing(formOf(x))}
                    onSchedule={shown.isPast ? undefined : schedule}
                    onMove={move}
                  />
                ))}
              </div>
            ))}
          </section>

          <div className="min-w-0 flex-[1_1_340px]">
            <Timeline
              blocks={shown.blocks}
              timedTasks={timed}
              nowMinute={shown.nowMinute}
              colorOf={(taskId) => {
                const t = taskId ? m.allTasks.get(taskId) : undefined;
                return t ? m.colorOf(t) : null;
              }}
              onEditBlock={editBlock}
              onEditTask={(id) => {
                const t = m.allTasks.get(id);
                if (t) setEditing(formOf(t));
              }}
              onDeleteBlock={(id) => {
                const block = shown.blocks.find((b) => b.id === id);
                if (block) askDeleteBlock(block);
              }}
            />
          </div>
        </div>
      </div>

      {editing && (
        <TaskDialog
          task={editing}
          projects={view.projects}
          milestones={view.goals.flatMap((g) => g.milestones)}
          defaultDate={shown.date}
          error={error}
          onClose={() => {
            setEditing(null);
            clearError();
          }}
          onSave={(form) => void save(form, editing.id)}
          onDelete={
            editing.id
              ? () => {
                  const id = editing.id ?? "";
                  setConfirm({
                    title: `Delete “${editing.title || "this task"}”?`,
                    message:
                      "Its subtasks and time blocks go with it. Sessions you've done stay in your stats.",
                    action: () => planApi.deleteTask(id),
                    then: () => setEditing(null),
                  });
                }
              : undefined
          }
        />
      )}
      {scheduling && (
        <ScheduleDialog
          // A new key per block, so its own time fills the form.
          key={scheduling.block?.id ?? "new"}
          title={scheduling.title}
          editing={!!scheduling.block}
          defaultStart={scheduling.block?.startTime ?? scheduling.dueTime ?? "09:00"}
          defaultMinutes={scheduling.block?.minutes ?? 50}
          error={error}
          onClose={() => {
            setScheduling(null);
            clearError();
          }}
          onSave={(start, minutes) => {
            const { block, taskId, title } = scheduling;
            void run(() =>
              block
                ? planApi.moveBlock(block.id, blockDate, start, minutes)
                : planApi.createBlock(taskId, title, blockDate, start, minutes),
            ).then((ok) => ok && setScheduling(null));
          }}
          onDelete={
            scheduling.block
              ? () => scheduling.block && askDeleteBlock(scheduling.block)
              : undefined
          }
        />
      )}
      {moving && (
        <MoveDialog
          title={moving.title}
          subject={moving.subject}
          options={view.moveTo}
          from={moving.from}
          error={error}
          onClose={() => {
            setMoving(null);
            clearError();
          }}
          onMove={(date) =>
            void run(() => planApi.moveTasks(moving.ids, date)).then((ok) => ok && setMoving(null))
          }
        />
      )}
      {calendarOpen && calendar && (
        <CalendarDialog status={calendar} onClose={() => setCalendarOpen(false)} />
      )}
      {confirm && (
        <ConfirmDialog
          title={confirm.title}
          message={confirm.message}
          confirmLabel="Delete"
          onCancel={() => setConfirm(null)}
          onConfirm={() => {
            const { action, then } = confirm;
            setConfirm(null);
            void run(action).then((ok) => ok && then?.());
          }}
        />
      )}
    </>
  );
}

/** A round arrow button that steps to the day before or after. */
function DayStep({ label, path, onClick }: { label: string; path: string; onClick: () => void }) {
  return (
    <button
      type="button"
      aria-label={label}
      onClick={onClick}
      className="flex size-11 shrink-0 items-center justify-center rounded-full text-text-secondary hover:bg-white/8 hover:text-text"
    >
      <svg
        width="16"
        height="16"
        viewBox="0 0 24 24"
        fill="none"
        stroke="currentColor"
        strokeWidth="2"
        strokeLinecap="round"
        strokeLinejoin="round"
        aria-hidden="true"
      >
        <path d={path} />
      </svg>
    </button>
  );
}
