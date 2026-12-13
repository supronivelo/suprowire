-- Only a private sender created for replies can have additional worktrees.
-- Each additional checkout must pass the normal first-send account checks.
CREATE TABLE IF NOT EXISTS work_projects (
    generation TEXT NOT NULL, project TEXT NOT NULL, PRIMARY KEY(generation,project)
);
CREATE VIEW IF NOT EXISTS sender_projects AS
    SELECT generation,project FROM bindings
    UNION ALL SELECT generation,project FROM work_projects JOIN work_senders USING(generation);
CREATE TRIGGER IF NOT EXISTS forget_work_projects AFTER DELETE ON work_senders BEGIN
    DELETE FROM work_projects WHERE generation=old.generation;
END;
