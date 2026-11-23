import { fireEvent, render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { SyncDialog } from "./SyncDialog";

const mocks = vi.hoisted(() => ({
  cloudApi: {
    status: vi.fn(),
    sendCode: vi.fn(),
    verify: vi.fn(),
    signOut: vi.fn(),
    syncNow: vi.fn(),
  },
}));
vi.mock("./api", () => ({ cloudApi: mocks.cloudApi }));

const signedOut = {
  available: true,
  signedIn: false,
  email: null,
  syncing: false,
  lastSynced: null,
  error: null,
};

describe("SyncDialog", () => {
  beforeEach(() => vi.clearAllMocks());

  it("emails a code, then signs in with it", async () => {
    mocks.cloudApi.sendCode.mockResolvedValue(null);
    mocks.cloudApi.verify.mockResolvedValue({ ...signedOut, signedIn: true, email: "a@b.co" });
    const onClose = vi.fn();
    render(<SyncDialog status={signedOut} onClose={onClose} />);

    fireEvent.change(screen.getByLabelText("Email"), { target: { value: "a@b.co" } });
    fireEvent.click(screen.getByRole("button", { name: "Email me a code" }));
    expect(await screen.findByText("Code sent to a@b.co.")).toBeInTheDocument();
    expect(mocks.cloudApi.sendCode).toHaveBeenCalledWith("a@b.co");

    fireEvent.change(screen.getByLabelText("Code from the email"), {
      target: { value: "123456" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Sign in" }));
    await vi.waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(mocks.cloudApi.verify).toHaveBeenCalledWith("a@b.co", "123456");
  });

  it("shows why a code didn't work and stays open", async () => {
    mocks.cloudApi.sendCode.mockResolvedValue(null);
    mocks.cloudApi.verify.mockRejectedValue(
      new Error("That code didn't work. Check it, or send a new one."),
    );
    const onClose = vi.fn();
    render(<SyncDialog status={signedOut} onClose={onClose} />);
    fireEvent.change(screen.getByLabelText("Email"), { target: { value: "a@b.co" } });
    fireEvent.click(screen.getByRole("button", { name: "Email me a code" }));
    fireEvent.change(await screen.findByLabelText("Code from the email"), {
      target: { value: "000000" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Sign in" }));
    expect(await screen.findByRole("alert")).toHaveTextContent("That code didn't work");
    expect(onClose).not.toHaveBeenCalled();
  });

  it("shows why sync stopped", () => {
    render(
      <SyncDialog
        status={{
          ...signedOut,
          signedIn: true,
          email: "a@b.co",
          error: "Couldn't reach sync. It will try again shortly.",
        }}
        onClose={() => {}}
      />,
    );
    expect(screen.getByRole("status")).toHaveTextContent("Couldn't reach sync");
    fireEvent.click(screen.getByRole("button", { name: "Sync now" }));
    expect(mocks.cloudApi.syncNow).toHaveBeenCalled();
  });

  it("signs out when signed in", async () => {
    mocks.cloudApi.signOut.mockResolvedValue(signedOut);
    const onClose = vi.fn();
    render(
      <SyncDialog
        status={{ ...signedOut, signedIn: true, email: "a@b.co", lastSynced: "Synced at 17:20" }}
        onClose={onClose}
      />,
    );
    expect(screen.getByText("a@b.co")).toBeInTheDocument();
    expect(screen.getByRole("status")).toHaveTextContent("Synced at 17:20");
    fireEvent.click(screen.getByRole("button", { name: "Sign out" }));
    await vi.waitFor(() => expect(onClose).toHaveBeenCalled());
  });
});
