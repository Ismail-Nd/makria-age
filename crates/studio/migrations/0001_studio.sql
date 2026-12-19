CREATE TABLE users (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(), name text NOT NULL,
    email text, avatar text, github_user_id bigint UNIQUE, github_login text,
    dev_login text UNIQUE, created_at timestamptz NOT NULL DEFAULT now(), updated_at timestamptz NOT NULL DEFAULT now()
);
CREATE TABLE projects (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(), name text NOT NULL, slug text UNIQUE NOT NULL,
    description text NOT NULL DEFAULT '', game_repo text, github_installation_id bigint,
    settings jsonb NOT NULL DEFAULT '{}', next_task bigint NOT NULL DEFAULT 1,
    created_at timestamptz NOT NULL DEFAULT now(), updated_at timestamptz NOT NULL DEFAULT now()
);
CREATE TABLE project_members (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(), project_id uuid NOT NULL REFERENCES projects,
    user_id uuid NOT NULL REFERENCES users, status text NOT NULL DEFAULT 'active' CHECK (status IN ('active','removed')),
    joined_at timestamptz NOT NULL DEFAULT now(), UNIQUE(project_id,user_id), UNIQUE(project_id,id)
);
CREATE TABLE roles (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(), project_id uuid NOT NULL REFERENCES projects,
    name text NOT NULL, description text NOT NULL DEFAULT '', responsibilities text NOT NULL DEFAULT '',
    permissions text[] NOT NULL DEFAULT '{}', created_at timestamptz NOT NULL DEFAULT now(), updated_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE(project_id,name), UNIQUE(project_id,id)
);
CREATE TABLE member_roles (
    project_id uuid NOT NULL, member_id uuid NOT NULL, role_id uuid NOT NULL,
    PRIMARY KEY(member_id,role_id),
    FOREIGN KEY(project_id,member_id) REFERENCES project_members(project_id,id),
    FOREIGN KEY(project_id,role_id) REFERENCES roles(project_id,id)
);
CREATE TABLE invitations (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(), project_id uuid NOT NULL REFERENCES projects,
    token_hash bytea UNIQUE NOT NULL, role_ids uuid[] NOT NULL,
    expires_at timestamptz NOT NULL DEFAULT now() + interval '7 days',
    used_by uuid REFERENCES users, used_at timestamptz, created_at timestamptz NOT NULL DEFAULT now()
);
CREATE TABLE agents (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(), project_id uuid NOT NULL REFERENCES projects,
    owner_member_id uuid NOT NULL, handle text NOT NULL, display_name text NOT NULL, role_id uuid NOT NULL,
    status text NOT NULL DEFAULT 'active' CHECK(status IN ('active','paused')), current_config_version_id uuid,
    created_at timestamptz NOT NULL DEFAULT now(), updated_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE(project_id,handle), UNIQUE(project_id,id),
    FOREIGN KEY(project_id,owner_member_id) REFERENCES project_members(project_id,id),
    FOREIGN KEY(project_id,role_id) REFERENCES roles(project_id,id)
);
CREATE TABLE agent_config_versions (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(), project_id uuid NOT NULL, agent_id uuid NOT NULL,
    version integer NOT NULL, instructions text NOT NULL, model jsonb NOT NULL, tools text[] NOT NULL,
    scopes jsonb NOT NULL, budgets jsonb NOT NULL, subscriptions jsonb NOT NULL DEFAULT '[]', created_by uuid NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(), UNIQUE(agent_id,version), UNIQUE(project_id,agent_id,id),
    FOREIGN KEY(project_id,agent_id) REFERENCES agents(project_id,id),
    FOREIGN KEY(project_id,created_by) REFERENCES project_members(project_id,id)
);
ALTER TABLE agents ADD FOREIGN KEY(project_id,id,current_config_version_id)
    REFERENCES agent_config_versions(project_id,agent_id,id);
CREATE TABLE tasks (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(), project_id uuid NOT NULL REFERENCES projects,
    key text NOT NULL, title text NOT NULL, description text NOT NULL DEFAULT '', acceptance_criteria text NOT NULL DEFAULT '',
    status text NOT NULL DEFAULT 'backlog' CHECK(status IN ('backlog','ready','in_progress','in_review','done','cancelled')),
    assignee_member_id uuid, assignee_agent_id uuid, priority int NOT NULL DEFAULT 0, created_by uuid NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(), updated_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE(project_id,key), UNIQUE(project_id,id), CHECK(num_nonnulls(assignee_member_id,assignee_agent_id)<=1),
    FOREIGN KEY(project_id,assignee_member_id) REFERENCES project_members(project_id,id),
    FOREIGN KEY(project_id,assignee_agent_id) REFERENCES agents(project_id,id),
    FOREIGN KEY(project_id,created_by) REFERENCES project_members(project_id,id)
);
CREATE TABLE task_dependencies (
    project_id uuid NOT NULL, task_id uuid NOT NULL, depends_on_task_id uuid NOT NULL,
    PRIMARY KEY(task_id,depends_on_task_id), CHECK(task_id<>depends_on_task_id),
    FOREIGN KEY(project_id,task_id) REFERENCES tasks(project_id,id) ON DELETE CASCADE,
    FOREIGN KEY(project_id,depends_on_task_id) REFERENCES tasks(project_id,id) ON DELETE CASCADE
);
CREATE TABLE agent_runs (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(), project_id uuid NOT NULL, agent_id uuid NOT NULL, task_id uuid,
    triggered_by_member_id uuid NOT NULL, config_version_id uuid NOT NULL,
    status text NOT NULL DEFAULT 'queued' CHECK(status IN ('queued','running','awaiting_input','submitted','completed','failed','cancelled')),
    token_hash bytea UNIQUE, lease_owner text, lease_expires_at timestamptz, started_at timestamptz, ended_at timestamptz,
    failure_reason text, summary text, question text, answer text,
    tokens_in bigint, tokens_out bigint, tokens_cached bigint, cost_usd numeric(10,4),
    created_at timestamptz NOT NULL DEFAULT now(), updated_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE(project_id,id), UNIQUE(project_id,agent_id,id),
    FOREIGN KEY(project_id,agent_id,config_version_id) REFERENCES agent_config_versions(project_id,agent_id,id),
    FOREIGN KEY(project_id,task_id) REFERENCES tasks(project_id,id),
    FOREIGN KEY(project_id,triggered_by_member_id) REFERENCES project_members(project_id,id)
);
CREATE UNIQUE INDEX active_run ON agent_runs(agent_id) WHERE status IN ('running','awaiting_input');
CREATE INDEX run_queue ON agent_runs(created_at) WHERE status='queued';
CREATE TABLE run_events (
    project_id uuid NOT NULL, run_id uuid NOT NULL, seq bigint NOT NULL CHECK(seq>=0),
    at timestamptz NOT NULL, event jsonb NOT NULL, PRIMARY KEY(run_id,seq),
    FOREIGN KEY(project_id,run_id) REFERENCES agent_runs(project_id,id)
);
CREATE TABLE artifacts (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(), project_id uuid NOT NULL REFERENCES projects,
    type text NOT NULL CHECK(type IN ('vision','gdd_section','tdd_section','character','mechanic','world','level','asset_spec','adr','note')),
    key text NOT NULL, title text NOT NULL, protected boolean NOT NULL DEFAULT true,
    current_approved_version_id uuid, owner_member_id uuid NOT NULL,
    created_at timestamptz NOT NULL DEFAULT now(), updated_at timestamptz NOT NULL DEFAULT now(),
    UNIQUE(project_id,key), UNIQUE(project_id,id),
    FOREIGN KEY(project_id,owner_member_id) REFERENCES project_members(project_id,id)
);
CREATE TABLE artifact_versions (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(), project_id uuid NOT NULL, artifact_id uuid NOT NULL,
    version integer NOT NULL, status text NOT NULL CHECK(status IN ('draft','proposed','approved','rejected','superseded')),
    content_md text NOT NULL, structured jsonb, base_version_id uuid, author_member_id uuid, author_agent_id uuid,
    run_id uuid, rationale text NOT NULL, created_at timestamptz NOT NULL DEFAULT now(),
    search tsvector GENERATED ALWAYS AS (to_tsvector('english',content_md)) STORED,
    UNIQUE(artifact_id,version), UNIQUE(project_id,artifact_id,id),
    CHECK(num_nonnulls(author_member_id,author_agent_id)=1), CHECK((author_agent_id IS NULL)=(run_id IS NULL)),
    FOREIGN KEY(project_id,artifact_id) REFERENCES artifacts(project_id,id),
    FOREIGN KEY(project_id,artifact_id,base_version_id) REFERENCES artifact_versions(project_id,artifact_id,id),
    FOREIGN KEY(project_id,author_member_id) REFERENCES project_members(project_id,id),
    FOREIGN KEY(project_id,author_agent_id,run_id) REFERENCES agent_runs(project_id,agent_id,id)
);
CREATE INDEX knowledge_search ON artifact_versions USING gin(search);
ALTER TABLE artifacts ADD FOREIGN KEY(project_id,id,current_approved_version_id)
    REFERENCES artifact_versions(project_id,artifact_id,id);
CREATE TABLE entity_links (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(), project_id uuid NOT NULL REFERENCES projects,
    from_type text NOT NULL, from_id uuid NOT NULL, relation text NOT NULL CHECK(relation IN ('implements','depends_on','references','supersedes','blocks')),
    to_type text NOT NULL, to_id uuid NOT NULL, created_at timestamptz NOT NULL DEFAULT now()
);
CREATE TABLE comments (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(), project_id uuid NOT NULL REFERENCES projects,
    target_type text NOT NULL, target_id uuid NOT NULL, author_member_id uuid, author_agent_id uuid,
    body text NOT NULL, created_at timestamptz NOT NULL DEFAULT now(), CHECK(num_nonnulls(author_member_id,author_agent_id)=1),
    FOREIGN KEY(project_id,author_member_id) REFERENCES project_members(project_id,id),
    FOREIGN KEY(project_id,author_agent_id) REFERENCES agents(project_id,id)
);
CREATE TABLE agent_messages (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(), project_id uuid NOT NULL,
    from_agent_id uuid NOT NULL, to_agent_id uuid NOT NULL, type text NOT NULL, refs jsonb NOT NULL,
    body text NOT NULL, in_reply_to uuid, chain_root_task_id uuid, hop int NOT NULL CHECK(hop>0),
    created_at timestamptz NOT NULL DEFAULT now(), UNIQUE(project_id,id),
    FOREIGN KEY(project_id,from_agent_id) REFERENCES agents(project_id,id),
    FOREIGN KEY(project_id,to_agent_id) REFERENCES agents(project_id,id),
    FOREIGN KEY(project_id,in_reply_to) REFERENCES agent_messages(project_id,id),
    FOREIGN KEY(project_id,chain_root_task_id) REFERENCES tasks(project_id,id)
);
CREATE TABLE events (
    id bigserial PRIMARY KEY, project_id uuid NOT NULL REFERENCES projects, type text NOT NULL,
    actor_type text NOT NULL CHECK(actor_type IN ('member','agent','system','github')), actor_id uuid,
    entity_type text NOT NULL, entity_id uuid NOT NULL, payload jsonb NOT NULL,
    occurred_at timestamptz NOT NULL DEFAULT clock_timestamp()
);
CREATE INDEX event_cursor ON events(project_id,id);
CREATE INDEX event_entity ON events(entity_type,entity_id);
CREATE FUNCTION notify_event() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    PERFORM pg_notify('studio_events',NEW.project_id::text);
    RETURN NEW;
END $$;
CREATE TRIGGER event_insert AFTER INSERT ON events FOR EACH ROW EXECUTE FUNCTION notify_event();

CREATE FUNCTION immutable_row() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    RAISE EXCEPTION 'append-only table %',TG_TABLE_NAME;
END $$;
CREATE TRIGGER immutable_events BEFORE UPDATE OR DELETE ON events FOR EACH ROW EXECUTE FUNCTION immutable_row();
CREATE TRIGGER immutable_configs BEFORE UPDATE OR DELETE ON agent_config_versions FOR EACH ROW EXECUTE FUNCTION immutable_row();
CREATE TRIGGER immutable_reports BEFORE UPDATE OR DELETE ON run_events FOR EACH ROW EXECUTE FUNCTION immutable_row();
CREATE TRIGGER immutable_versions BEFORE DELETE ON artifact_versions FOR EACH ROW EXECUTE FUNCTION immutable_row();

CREATE FUNCTION guard_version() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP='INSERT' THEN
        IF NEW.status='proposed' OR (NEW.status='draft' AND NEW.author_agent_id IS NULL) THEN RETURN NEW; END IF;
    ELSIF (to_jsonb(NEW)-'status'-'search') = (to_jsonb(OLD)-'status'-'search') AND (
        (OLD.status='draft' AND NEW.status='proposed') OR
        (OLD.status='proposed' AND NEW.status IN ('approved','rejected')) OR
        (OLD.status='approved' AND NEW.status='superseded')
    ) THEN RETURN NEW;
    END IF;
    RAISE EXCEPTION 'invalid artifact version mutation';
END $$;
CREATE TRIGGER version_transition BEFORE INSERT OR UPDATE ON artifact_versions FOR EACH ROW EXECUTE FUNCTION guard_version();

CREATE TABLE tool_retries (
    project_id uuid NOT NULL, run_id uuid NOT NULL, key text NOT NULL, digest bytea NOT NULL, result jsonb NOT NULL,
    PRIMARY KEY(run_id,key), FOREIGN KEY(project_id,run_id) REFERENCES agent_runs(project_id,id)
);
