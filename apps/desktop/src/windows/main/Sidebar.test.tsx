import { fireEvent, render, screen } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { plan } from "../../test/planFixture";
import { Sidebar } from "./Sidebar";

function renderSidebar(onNavigate = vi.fn()) {
  render(
    <Sidebar
      version="0.1.0"
      screen="focus"
      onNavigate={onNavigate}
      goals={plan.goals}
      projects={plan.projects}
      today={null}
      cloud={null}
      onOpenSync={() => {}}
    />,
  );
  return onNavigate;
}

describe("Sidebar", () => {
  it("shows a goal's projects only while it is open", () => {
    const onNavigate = renderSidebar();
    const goal = screen.getByRole("button", { name: /Ship meridian-rs v1/ });
    expect(goal).toHaveAttribute("aria-expanded", "false");
    expect(screen.queryByRole("button", { name: "meridian-rs" })).not.toBeInTheDocument();

    fireEvent.click(goal);
    expect(goal).toHaveAttribute("aria-expanded", "true");
    expect(screen.getByRole("button", { name: "meridian-rs" })).toBeInTheDocument();
    expect(onNavigate).toHaveBeenCalledWith("goals", "g1");

    fireEvent.click(goal);
    expect(screen.queryByRole("button", { name: "meridian-rs" })).not.toBeInTheDocument();
  });

  it("opens and closes the projects without a goal", () => {
    renderSidebar();
    const loose = screen.getByRole("button", { name: /No goal/ });
    expect(screen.queryByRole("button", { name: "Errands" })).not.toBeInTheDocument();
    fireEvent.click(loose);
    expect(screen.getByRole("button", { name: "Errands" })).toBeInTheDocument();
    fireEvent.click(loose);
    expect(screen.queryByRole("button", { name: "Errands" })).not.toBeInTheDocument();
  });
});
