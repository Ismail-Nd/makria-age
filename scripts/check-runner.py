"""Opt-in local smoke test. Creates a development project and uses one Codex run."""
import json
import os
import subprocess
from http.client import HTTPConnection
from urllib.parse import urlsplit
from uuid import uuid4

origin = urlsplit(os.environ["STUDIO_URL"])
if origin.hostname != "127.0.0.1" or origin.scheme != "http":
    raise SystemExit("Use a loopback development studio")
conn = HTTPConnection(origin.hostname, origin.port, timeout=10)
conn.request("GET", "/dev/login?user=makria-test")
login = conn.getresponse()
login.read()
assert login.status == 303
headers = {"Cookie": login.getheader("Set-Cookie").split(";")[0],
           "X-CSRF-Token": login.getheader("X-CSRF-Token"),
           "Content-Type": "application/json"}


def api(path, data=None):
    body = json.dumps(data) if data is not None else None
    conn.request("POST" if body else "GET", "/api/v1" + path, body, headers)
    res = conn.getresponse()
    raw = res.read()
    if res.status >= 300:
        raise RuntimeError(path, res.status, raw[:200])
    return json.loads(raw)


project = api("/projects", {"name": "Review lab " + uuid4().hex[:8]})
path = "/projects/" + project["id"]
agent = api(path + "/agents", {"handle": "astra", "harness_preference": ["codex"],
                               "tools": ["propose_artifact_version"],
                               "artifact_types_writable": ["note"],
                               "limits": {"max_turns": 2, "max_wall_minutes": 3}})
task = api(path + "/tasks", {
    "title": "Write one playtest checklist for human review",
    "description": "Call makria propose_artifact_version once with new_artifact "
                   "{artifact_type: note, key: QA-1, title: Playtest checklist}, "
                   "two short markdown bullets on testing camera controls, and a rationale. "
                   "Return only the resulting status. Do not use any other tools.",
    "assignee_agent_id": agent["id"]})
run = api("/tasks/" + task["id"] + "/runs", {})
print(path, run["id"], agent["owner_member_id"], flush=True)
conn.request("GET", "/runs/" + run["id"], headers=headers)
page = conn.getresponse().read().decode()
assert "makria-runner --owner " + agent["owner_member_id"] in page
subprocess.run(["target/debug/makria-runner", "--owner", agent["owner_member_id"]], check=True)
assert api("/runs/" + run["id"])["status"] == "submitted"
docs = api(path + "/artifacts")
assert len(docs) == 1 and docs[0]["key"] == "QA-1"
version = api("/artifacts/" + docs[0]["id"] + "/versions/1")
assert version["status"] == "proposed"
timeline = api("/runs/" + run["id"] + "/events")
assert timeline[-1]["event"]["success"] is True
assert any(row["event"].get("name") == "propose_artifact_version" for row in timeline)
conn.request("GET", path, headers=headers)
dashboard = conn.getresponse().read().decode()
assert "Playtest checklist" in dashboard and "Needs an independent reviewer" in dashboard
print("Verified a pending proposal", version["content_md"])
