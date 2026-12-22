ALTER TABLE agent_runs ADD attempt integer NOT NULL DEFAULT 1, ADD retry_of uuid, ADD prompt text;
ALTER TABLE agent_runs ADD FOREIGN KEY(project_id,retry_of) REFERENCES agent_runs(project_id,id);
CREATE UNIQUE INDEX one_retry ON agent_runs(retry_of);

-- Knowledge a person attached to a task. The agent receives the approved version.
CREATE TABLE task_documents (
    project_id uuid NOT NULL, task_id uuid NOT NULL, artifact_id uuid NOT NULL,
    PRIMARY KEY(task_id,artifact_id),
    FOREIGN KEY(project_id,task_id) REFERENCES tasks(project_id,id) ON DELETE CASCADE,
    FOREIGN KEY(project_id,artifact_id) REFERENCES artifacts(project_id,id)
);
-- What an agent was given at the start, and what it opened later. Version 0 means unversioned.
CREATE TABLE run_sources (
    project_id uuid NOT NULL, run_id uuid NOT NULL, how text NOT NULL CHECK(how IN ('given','opened')),
    kind text NOT NULL CHECK(kind IN ('instructions','task','dependency','document','attempt','role','search')),
    ref_id uuid NOT NULL, version integer NOT NULL DEFAULT 0, title text NOT NULL, note text NOT NULL DEFAULT '',
    at timestamptz NOT NULL DEFAULT clock_timestamp(),
    PRIMARY KEY(run_id,how,kind,ref_id,version),
    FOREIGN KEY(project_id,run_id) REFERENCES agent_runs(project_id,id)
);
CREATE TRIGGER immutable_sources BEFORE UPDATE OR DELETE ON run_sources FOR EACH ROW EXECUTE FUNCTION immutable_row();

-- Lets one member's computer claim only that member's runs.
CREATE TABLE runner_keys (
    member_id uuid PRIMARY KEY, project_id uuid NOT NULL, token_hash bytea UNIQUE NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(),
    FOREIGN KEY(project_id,member_id) REFERENCES project_members(project_id,id)
);
