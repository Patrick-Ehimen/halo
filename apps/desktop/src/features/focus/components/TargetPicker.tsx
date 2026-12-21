import { Dropdown, type DropdownOption } from "@halo/ui";
import type { GoalView, ProjectView } from "../../plan/api";
import type { SessionTarget } from "../api";

type TargetPickerProps = {
  goals: GoalView[];
  projects: ProjectView[];
  value: SessionTarget | null;
  /** Pickable before a session starts; read-only while it runs. */
  editable: boolean;
  onChange: (target: SessionTarget | null) => void;
};

const encode = (t: SessionTarget | null) => (t ? `${t.kind}:${t.id}` : "");

function decode(value: string): SessionTarget | null {
  const [kind, ...rest] = value.split(":");
  const id = rest.join(":");
  if (kind === "project" || kind === "goal") return { kind, id };
  return null;
}

/** The goal or project the next focus session counts toward. */
export function TargetPicker({ goals, projects, value, editable, onChange }: TargetPickerProps) {
  const goalById = (id: string | null) => goals.find((g) => g.id === id);

  if (!editable) {
    if (!value) return null;
    const project = value.kind === "project" ? projects.find((p) => p.id === value.id) : undefined;
    const goal = project ? goalById(project.goalId) : goalById(value.id);
    if (!project && !goal) return null;
    return (
      <p className="flex items-center gap-2 text-[13px] text-text-secondary">
        <span
          aria-hidden="true"
          className="size-2 rounded-full"
          style={{ background: project?.color ?? goal?.color }}
        />
        {project?.name}
        {goal && (
          <span style={{ color: goal.color }}>
            {project ? "· " : ""}
            {goal.title}
          </span>
        )}
      </p>
    );
  }

  // Each active goal, then its projects nested under it; then projects with no goal.
  const active = goals.filter((g) => g.status === "active");
  const options: DropdownOption<string>[] = [
    { value: "", label: "Nothing in particular" },
    ...active.flatMap((g) => [
      { value: encode({ kind: "goal", id: g.id }), label: g.title, color: g.color },
      ...projects
        .filter((p) => p.goalId === g.id)
        .map((p) => ({
          value: encode({ kind: "project", id: p.id }),
          label: p.name,
          color: p.color,
          indent: true,
        })),
    ]),
    ...projects
      .filter((p) => !p.goalId)
      .map((p) => ({
        value: encode({ kind: "project", id: p.id }),
        label: p.name,
        color: p.color,
      })),
  ];
  if (options.length === 1) return null;

  return (
    <div className="flex w-full max-w-[540px] items-center justify-between gap-3">
      <span className="text-[11px] font-semibold tracking-[0.06em] text-text-muted uppercase">
        Counts toward
      </span>
      <Dropdown
        label="Goal or project for this session"
        value={encode(value)}
        options={options}
        onChange={(v) => onChange(decode(v))}
      />
    </div>
  );
}
