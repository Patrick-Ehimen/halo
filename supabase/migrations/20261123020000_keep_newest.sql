-- Sync rule on the server: the newest updated_at wins. Halo uploads with an
-- upsert; without this, a Mac uploading an older copy of a row (it pulled
-- just before another Mac's newer edit landed) would overwrite the newer one.
-- No local migration: SQLite applies the same rule in crates/store/src/sync.rs.

create or replace function public.keep_newest()
returns trigger
language plpgsql
set search_path = ''
as $$
begin
  if new.updated_at < old.updated_at then
    return old;
  end if;
  return new;
end;
$$;

create trigger keep_newest before update on public.sessions
  for each row execute function public.keep_newest();
create trigger keep_newest before update on public.settings
  for each row execute function public.keep_newest();
create trigger keep_newest before update on public.check_ins
  for each row execute function public.keep_newest();
create trigger keep_newest before update on public.goals
  for each row execute function public.keep_newest();
create trigger keep_newest before update on public.milestones
  for each row execute function public.keep_newest();
create trigger keep_newest before update on public.projects
  for each row execute function public.keep_newest();
create trigger keep_newest before update on public.tasks
  for each row execute function public.keep_newest();
create trigger keep_newest before update on public.time_blocks
  for each row execute function public.keep_newest();
create trigger keep_newest before update on public.checklist_items
  for each row execute function public.keep_newest();
create trigger keep_newest before update on public.checklist_runs
  for each row execute function public.keep_newest();
create trigger keep_newest before update on public.head_checks
  for each row execute function public.keep_newest();
