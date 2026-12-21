import { fireEvent, render, screen, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { plan, yesterday } from "../../test/planFixture";
import { running } from "../../test/timerMocks";
import { useFocusStore } from "../focus/store";
import { PlanScreen } from "./PlanScreen";
import { usePlanStore } from "./store";

const mocks = vi.hoisted(() => ({
  planApi: {
    view: vi.fn(),
    day: vi.fn(),
    moveTasks: vi.fn(),
    preview: vi.fn(),
    quickAdd: vi.fn(),
    completeTask: vi.fn(),
    reopenTask: vi.fn(),
    createTask: vi.fn(),
    updateTask: vi.fn(),
    deleteTask: vi.fn(),
    createBlock: vi.fn(),
    moveBlock: vi.fn(),
    deleteBlock: vi.fn(),
    startTask: vi.fn(),
  },
  timerApi: {
    state: vi.fn(),
    todayFocus: vi.fn().mockResolvedValue({
      focusedSecs: 0,
      sessions: 0,
      focusedLabel: "0m",
      goalLabel: "of your 5h goal",
      goalPermille: 0,
      tree: "seed",
      streak: 0,
      streakLongest: 0,
      streakToday: false,
    }),
    settings: vi.fn().mockResolvedValue(null),
  },
}));

vi.mock("./api", () => ({ planApi: mocks.planApi, onPlanChanged: () => () => {} }));
vi.mock("../focus/api", () => ({ timerApi: mocks.timerApi, subscribeTimer: () => () => {} }));
vi.mock("../app/api", () => ({ appApi: { getPrefs: vi.fn().mockResolvedValue(null) } }));

describe("PlanScreen", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    usePlanStore.setState({ view: null, day: null, error: null });
    useFocusStore.setState({
      snapshot: null,
      today: null,
      settings: null,
      prefs: null,
      error: null,
    });
    mocks.planApi.view.mockResolvedValue(plan);
    mocks.timerApi.state.mockResolvedValue({ ...running, status: "idle", intention: "" });
  });

  it("groups today's tasks by goal and shows the goal strip", async () => {
    render(<PlanScreen onOpenGoals={() => {}} />);
    expect(
      await screen.findByText("Saturday, 21 November · 3 sessions planned toward 1 goal"),
    ).toBeInTheDocument();

    const strip = screen.getByRole("region", { name: "Today moves your goals" });
    expect(within(strip).getByText("+3 today")).toBeInTheDocument();
    expect(within(strip).getByText("On pace")).toBeInTheDocument();

    const tasks = screen.getByRole("region", { name: "Tasks by goal" });
    expect(within(tasks).getByRole("heading", { name: "Ship meridian-rs v1" })).toBeInTheDocument();
    expect(within(tasks).getByRole("heading", { name: "No goal" })).toBeInTheDocument();
    expect(within(tasks).getByText("Order book benchmarks")).toBeInTheDocument();
    expect(within(tasks).getByText("Errands · Repeats daily")).toBeInTheDocument();

    const timeline = screen.getByRole("region", { name: "Time blocks" });
    expect(within(timeline).getByText("Deep work")).toBeInTheDocument();
  });

  it("completes, starts and quick-adds", async () => {
    mocks.planApi.completeTask.mockResolvedValue(null);
    mocks.planApi.startTask.mockResolvedValue(running);
    mocks.planApi.preview.mockResolvedValue({
      title: "review PR",
      dateLabel: "Tomorrow",
      timeLabel: "10:00",
      estimate: 2,
      projectName: "meridian-rs",
      projectExists: true,
      goalTitle: "Ship meridian-rs v1",
      recurrenceLabel: null,
    });
    mocks.planApi.quickAdd.mockResolvedValue("t3");
    render(<PlanScreen onOpenGoals={() => {}} />);

    fireEvent.click(await screen.findByRole("checkbox", { name: "Complete Buy milk" }));
    await vi.waitFor(() => expect(mocks.planApi.completeTask).toHaveBeenCalledWith("t2"));

    await vi.waitFor(() =>
      expect(
        screen.getByRole("button", { name: "Start Write matching-engine tests" }),
      ).toBeInTheDocument(),
    );
    fireEvent.click(screen.getByRole("button", { name: "Start Write matching-engine tests" }));
    await vi.waitFor(() => expect(mocks.planApi.startTask).toHaveBeenCalledWith("t1", "deep"));

    const input = screen.getByRole("textbox", { name: "Quick add a task" });
    fireEvent.change(input, { target: { value: "review PR tomorrow 10am ~2 #meridian-rs" } });
    expect(await screen.findByText("→ Ship meridian-rs v1")).toBeInTheDocument();
    fireEvent.keyDown(input, { key: "Enter" });
    await vi.waitFor(() =>
      expect(mocks.planApi.quickAdd).toHaveBeenCalledWith(
        "review PR tomorrow 10am ~2 #meridian-rs",
      ),
    );
  });

  it("edits a task in a dialog", async () => {
    mocks.planApi.updateTask.mockResolvedValue(null);
    render(<PlanScreen onOpenGoals={() => {}} />);
    fireEvent.click(
      await screen.findByRole("button", { name: "Edit Write matching-engine tests" }),
    );
    const dialog = screen.getByRole("dialog", { name: "Edit task" });
    expect(within(dialog).getByLabelText("Starts")).toHaveValue("09:30");
    fireEvent.change(within(dialog).getByLabelText("Description"), {
      target: { value: "Cover the cancel path" },
    });
    fireEvent.click(within(dialog).getByRole("button", { name: "Save" }));
    await vi.waitFor(() =>
      expect(mocks.planApi.updateTask).toHaveBeenCalledWith(
        "t1",
        expect.objectContaining({
          title: "Write matching-engine tests",
          dueTime: "09:30",
          milestoneId: "m2",
          description: "Cover the cancel path",
        }),
      ),
    );
  });

  it("edits a task's block instead of adding a second one", async () => {
    mocks.planApi.moveBlock.mockResolvedValue(null);
    render(<PlanScreen onOpenGoals={() => {}} />);
    fireEvent.click(
      await screen.findByRole("button", { name: "Block time for Write matching-engine tests" }),
    );
    const dialog = screen.getByRole("dialog", { name: "Edit block" });
    expect(within(dialog).getByLabelText("Starts")).toHaveValue("14:00");
    fireEvent.click(within(dialog).getByRole("button", { name: "Save" }));
    await vi.waitFor(() =>
      expect(mocks.planApi.moveBlock).toHaveBeenCalledWith("b1", null, "14:00", 100),
    );
    expect(mocks.planApi.createBlock).not.toHaveBeenCalled();
  });

  it("asks before deleting a block", async () => {
    mocks.planApi.deleteBlock.mockResolvedValue(null);
    render(<PlanScreen onOpenGoals={() => {}} />);
    fireEvent.click(await screen.findByRole("button", { name: "Delete block Deep work" }));
    expect(mocks.planApi.deleteBlock).not.toHaveBeenCalled();
    const ask = screen.getByRole("alertdialog");
    fireEvent.click(within(ask).getByRole("button", { name: "Delete" }));
    await vi.waitFor(() => expect(mocks.planApi.deleteBlock).toHaveBeenCalledWith("b1"));
  });

  it("steps back to an earlier day and shows it as a record", async () => {
    mocks.planApi.day.mockResolvedValue(yesterday);
    render(<PlanScreen onOpenGoals={() => {}} />);
    fireEvent.click(await screen.findByRole("button", { name: "Previous day" }));

    expect(await screen.findByRole("heading", { name: "Yesterday's plan" })).toBeInTheDocument();
    expect(mocks.planApi.day).toHaveBeenCalledWith("2026-11-20");
    expect(screen.getByText("Friday, 20 November · 1 of 2 tasks done")).toBeInTheDocument();
    expect(screen.getByText("Carried to today")).toBeInTheDocument();
    // A record: no quick add, no new tasks, no goal strip.
    expect(screen.queryByRole("button", { name: "New task" })).not.toBeInTheDocument();
    expect(
      screen.queryByRole("region", { name: "Today moves your goals" }),
    ).not.toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Back to today" }));
    expect(await screen.findByRole("heading", { name: "Today plan" })).toBeInTheDocument();
  });

  it("moves a task to tomorrow", async () => {
    mocks.planApi.moveTasks.mockResolvedValue(null);
    render(<PlanScreen onOpenGoals={() => {}} />);
    const { id, title } = plan.today.find((t) => t.id === "t1") ?? { id: "", title: "" };
    fireEvent.click(await screen.findByRole("button", { name: `Move ${title} to another day` }));
    const dialog = screen.getByRole("dialog", { name: "Move task" });
    // Already on today, so today isn't offered.
    expect(within(dialog).queryByRole("button", { name: "Today" })).not.toBeInTheDocument();
    fireEvent.click(within(dialog).getByRole("button", { name: "Tomorrow" }));
    await vi.waitFor(() =>
      expect(mocks.planApi.moveTasks).toHaveBeenCalledWith([id], "2026-11-22"),
    );
  });

  it("moves every unfinished task at once", async () => {
    mocks.planApi.moveTasks.mockResolvedValue(null);
    render(<PlanScreen onOpenGoals={() => {}} />);
    fireEvent.click(await screen.findByRole("button", { name: "Move unfinished" }));
    const dialog = screen.getByRole("dialog", { name: "Move unfinished tasks" });
    fireEvent.click(within(dialog).getByRole("button", { name: "Monday" }));
    const open = plan.today.filter((t) => !t.parentId && !t.completed).map((t) => t.id);
    await vi.waitFor(() =>
      expect(mocks.planApi.moveTasks).toHaveBeenCalledWith(open, "2026-11-23"),
    );
  });
});
