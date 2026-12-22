ALTER TABLE tasks ADD done_at timestamptz, ADD discussion_closed boolean NOT NULL DEFAULT false;
UPDATE tasks SET done_at=updated_at WHERE status='done';
CREATE FUNCTION stamp_done() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF NEW.status<>'done' THEN NEW.done_at=NULL;
    ELSIF TG_OP='INSERT' OR OLD.status<>'done' THEN NEW.done_at=clock_timestamp();
    END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER task_done BEFORE INSERT OR UPDATE ON tasks FOR EACH ROW EXECUTE FUNCTION stamp_done();
ALTER TABLE task_dependencies ADD linked_at timestamptz NOT NULL DEFAULT '-infinity';
ALTER TABLE task_dependencies ALTER linked_at SET DEFAULT clock_timestamp();
-- now() is the start of the transaction, which may have waited for the project lock.
ALTER TABLE agent_runs ALTER created_at SET DEFAULT clock_timestamp();

-- The last event whose subscriptions were handled. History is not replayed on upgrade.
ALTER TABLE projects ADD dispatched bigint NOT NULL DEFAULT 0;
UPDATE projects p SET dispatched=coalesce((SELECT max(id) FROM events WHERE project_id=p.id),0);
-- One row per agent, event and task, so handling an event again changes nothing.
CREATE TABLE event_deliveries (
    id uuid UNIQUE NOT NULL DEFAULT gen_random_uuid(), project_id uuid NOT NULL, agent_id uuid NOT NULL,
    event_id bigint NOT NULL REFERENCES events, task_id uuid NOT NULL, run_id uuid, notice text, dismissed_at timestamptz,
    created_at timestamptz NOT NULL DEFAULT now(), PRIMARY KEY(agent_id,event_id,task_id),
    CHECK(num_nonnulls(run_id,notice)=1),
    FOREIGN KEY(project_id,agent_id) REFERENCES agents(project_id,id),
    FOREIGN KEY(project_id,task_id) REFERENCES tasks(project_id,id) ON DELETE CASCADE,
    FOREIGN KEY(project_id,run_id) REFERENCES agent_runs(project_id,id)
);

CREATE TABLE dependency_requests (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(), project_id uuid NOT NULL, task_id uuid NOT NULL, run_id uuid NOT NULL,
    from_agent_id uuid NOT NULL, to_agent_id uuid NOT NULL, title text NOT NULL, needs text NOT NULL,
    status text NOT NULL DEFAULT 'open' CHECK(status IN ('open','accepted','declined')),
    provides_task_id uuid, reason text, decided_by uuid, decided_at timestamptz, created_at timestamptz NOT NULL DEFAULT now(),
    CHECK((status='open')=(decided_by IS NULL)),
    FOREIGN KEY(project_id,task_id) REFERENCES tasks(project_id,id) ON DELETE CASCADE,
    FOREIGN KEY(project_id,provides_task_id) REFERENCES tasks(project_id,id) ON DELETE SET NULL (provides_task_id),
    FOREIGN KEY(project_id,run_id) REFERENCES agent_runs(project_id,id),
    FOREIGN KEY(project_id,from_agent_id) REFERENCES agents(project_id,id),
    FOREIGN KEY(project_id,to_agent_id) REFERENCES agents(project_id,id),
    FOREIGN KEY(project_id,decided_by) REFERENCES project_members(project_id,id)
);
CREATE UNIQUE INDEX one_open_request ON dependency_requests(task_id,to_agent_id) WHERE status='open';

ALTER TABLE agent_messages ADD read_at timestamptz;
CREATE INDEX message_thread ON agent_messages(chain_root_task_id,created_at);
CREATE INDEX comment_thread ON comments(target_type,target_id,created_at);
ALTER TABLE run_sources DROP CONSTRAINT run_sources_kind_check, ADD CONSTRAINT run_sources_kind_check
    CHECK(kind IN ('instructions','task','dependency','document','attempt','role','search','message','discussion'));
