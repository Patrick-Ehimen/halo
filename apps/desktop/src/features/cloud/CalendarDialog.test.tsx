import { fireEvent, render, screen, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { CalendarDialog } from "./CalendarDialog";

const mocks = vi.hoisted(() => ({
  calendarApi: { status: vi.fn(), connect: vi.fn(), refresh: vi.fn(), disconnect: vi.fn() },
}));
vi.mock("./api", () => ({ calendarApi: mocks.calendarApi }));

const off = {
  available: true,
  connected: false,
  connecting: false,
  importing: false,
  email: null,
  lastImport: null,
  error: null,
};

describe("CalendarDialog", () => {
  beforeEach(() => vi.clearAllMocks());

  it("connects through the browser", async () => {
    mocks.calendarApi.connect.mockResolvedValue({ ...off, connected: true });
    render(<CalendarDialog status={off} onClose={() => {}} />);
    fireEvent.click(screen.getByRole("button", { name: "Connect Google Calendar" }));
    await vi.waitFor(() => expect(mocks.calendarApi.connect).toHaveBeenCalled());
  });

  it("says when it waits for the browser", () => {
    render(<CalendarDialog status={{ ...off, connecting: true }} onClose={() => {}} />);
    expect(screen.getByRole("status")).toHaveTextContent("Finish signing in to Google");
    expect(screen.getByRole("button", { name: "Waiting for Google" })).toBeDisabled();
  });

  it("updates, and disconnects only after asking", async () => {
    mocks.calendarApi.disconnect.mockResolvedValue(off);
    render(
      <CalendarDialog
        status={{ ...off, connected: true, email: "me@gmail.com", lastImport: "Updated at 17:20" }}
        onClose={() => {}}
      />,
    );
    expect(screen.getByText("me@gmail.com")).toBeInTheDocument();
    expect(screen.getByRole("status")).toHaveTextContent("Updated at 17:20");
    fireEvent.click(screen.getByRole("button", { name: "Update now" }));
    expect(mocks.calendarApi.refresh).toHaveBeenCalled();

    fireEvent.click(screen.getByRole("button", { name: "Disconnect" }));
    expect(mocks.calendarApi.disconnect).not.toHaveBeenCalled();
    fireEvent.click(
      within(screen.getByRole("alertdialog")).getByRole("button", { name: "Disconnect" }),
    );
    await vi.waitFor(() => expect(mocks.calendarApi.disconnect).toHaveBeenCalled());
  });
});
