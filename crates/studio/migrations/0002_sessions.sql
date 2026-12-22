-- Signed cookies name a row here, so sign-out and expiry are enforced by the server.
CREATE TABLE sessions (
    id uuid PRIMARY KEY DEFAULT gen_random_uuid(), user_id uuid NOT NULL REFERENCES users,
    created_at timestamptz NOT NULL DEFAULT now(), expires_at timestamptz NOT NULL
);
CREATE INDEX session_expiry ON sessions(expires_at);
-- One-use browser-to-desktop handoff. Only hashes of the code and verifier are stored.
CREATE TABLE desktop_logins (
    code_hash bytea PRIMARY KEY, challenge bytea NOT NULL, user_id uuid NOT NULL REFERENCES users,
    expires_at timestamptz NOT NULL DEFAULT now() + interval '1 minute'
);
-- An invitation is only as good as its creator's rights when it is accepted.
ALTER TABLE invitations ADD created_by uuid;
UPDATE invitations i SET created_by=e.actor_id FROM events e
    WHERE e.type='invitation.created' AND e.entity_id=i.id AND e.actor_type='member';
ALTER TABLE invitations ADD FOREIGN KEY(project_id,created_by) REFERENCES project_members(project_id,id);
