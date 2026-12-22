-- The pull request of one approved change, what its checks said, and who merged it.
CREATE TABLE integrations (
    run_id uuid PRIMARY KEY REFERENCES run_changes(run_id), project_id uuid NOT NULL,
    pull_request integer NOT NULL CHECK(pull_request>0), base_branch text NOT NULL,
    published_by uuid NOT NULL, published_at timestamptz NOT NULL DEFAULT now(),
    -- As read from the Git host by the person who integrates, never reported by the agent's owner.
    checks jsonb NOT NULL DEFAULT '[]', passed boolean NOT NULL DEFAULT false,
    checked_by uuid, checked_at timestamptz,
    -- `merged_by` recorded the merge. `merged_as` is the Git host account when it was found merged already.
    merge_commit text, merged_by uuid, merged_at timestamptz, merged_as text,
    CHECK((checked_by IS NULL)=(checked_at IS NULL)),
    CHECK((merge_commit IS NULL)=(merged_by IS NULL)), CHECK((merge_commit IS NULL)=(merged_at IS NULL)),
    CHECK(merge_commit IS NULL OR passed OR merged_as IS NOT NULL),
    FOREIGN KEY(project_id,run_id) REFERENCES agent_runs(project_id,id),
    FOREIGN KEY(project_id,published_by) REFERENCES project_members(project_id,id),
    FOREIGN KEY(project_id,checked_by) REFERENCES project_members(project_id,id),
    FOREIGN KEY(project_id,merged_by) REFERENCES project_members(project_id,id)
);
-- A merged change is history.
CREATE FUNCTION guard_integration() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
    IF TG_OP='DELETE' OR OLD.merge_commit IS NOT NULL THEN RAISE EXCEPTION 'invalid integration mutation'; END IF;
    RETURN NEW;
END $$;
CREATE TRIGGER integration_transition BEFORE UPDATE OR DELETE ON integrations
    FOR EACH ROW EXECUTE FUNCTION guard_integration();
ALTER TABLE run_sources DROP CONSTRAINT run_sources_kind_check, ADD CONSTRAINT run_sources_kind_check
    CHECK(kind IN ('instructions','task','dependency','document','attempt','role','search','message','discussion','review'));
