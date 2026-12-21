-- A session can count toward a goal directly, without a project. Mirrors the
-- local crates/store/migrations/0006_session_goal.sql. The sessions table's
-- row-level security policies cover the new column.

alter table public.sessions
  add column goal_id uuid references public.goals (id) on delete set null;
