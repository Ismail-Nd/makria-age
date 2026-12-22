CREATE TABLE run_changes (
    run_id uuid PRIMARY KEY, project_id uuid NOT NULL, repo text NOT NULL, branch text NOT NULL,
    base_commit text NOT NULL, head_commit text NOT NULL, files jsonb NOT NULL, diff text NOT NULL,
    checks jsonb NOT NULL, digest bytea NOT NULL,
    status text NOT NULL DEFAULT 'pending' CHECK(status IN ('pending','approved','rejected')),
    reviewer_member_id uuid, note text, created_at timestamptz NOT NULL DEFAULT now(), decided_at timestamptz,
    CHECK((status='pending')=(reviewer_member_id IS NULL)), CHECK((status='pending')=(decided_at IS NULL)),
    FOREIGN KEY(project_id,run_id) REFERENCES agent_runs(project_id,id),
    FOREIGN KEY(project_id,reviewer_member_id) REFERENCES project_members(project_id,id)
);
CREATE INDEX run_changes_project ON run_changes(project_id,created_at DESC);

-- Content never changes and a decision is made once.
CREATE FUNCTION guard_run_change() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP='INSERT' THEN
        IF NEW.status='pending' THEN RETURN NEW; END IF;
    ELSIF OLD.status='pending' AND NEW.status IN ('approved','rejected')
        AND (to_jsonb(NEW)-'status'-'reviewer_member_id'-'note'-'decided_at')
          = (to_jsonb(OLD)-'status'-'reviewer_member_id'-'note'-'decided_at') THEN RETURN NEW;
    END IF;
    RAISE EXCEPTION 'invalid run change mutation';
END $$;
CREATE TRIGGER run_change_transition BEFORE INSERT OR UPDATE ON run_changes
    FOR EACH ROW EXECUTE FUNCTION guard_run_change();
CREATE TRIGGER immutable_run_changes BEFORE DELETE ON run_changes
    FOR EACH ROW EXECUTE FUNCTION immutable_row();
