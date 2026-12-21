-- A session can count toward a goal directly, without a project. Mirrors
-- supabase/migrations/20261125000000_session_goal.sql.
-- A session's goal is its project's (or its task's project's) when it has
-- one; goal_id is only read when it has neither.

ALTER TABLE sessions ADD COLUMN goal_id TEXT;
