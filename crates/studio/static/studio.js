// Forms use the same JSON routes as other studio clients.
document.addEventListener("submit", async (event) => {
  const form = event.target;
  if (!form.matches("[data-api], [data-invite]")) return;
  event.preventDefault();
  const notice = document.querySelector("#notice");
  notice.hidden = true;
  const values = Object.fromEntries(new FormData(form));
  let url = form.dataset.api;
  if (form.hasAttribute("data-invite")) {
    url = "/api/v1/invitations/" + encodeURIComponent(values.token) + "/accept";
    delete values.token;
  }
  if (values.assignee === "clear") values.unassign = true;
  else if (values.assignee) {
    const [kind, id] = values.assignee.split(":");
    values["assignee_" + kind + "_id"] = id;
  }
  delete values.assignee;
  if (values.base_version) values.base_version = Number(values.base_version);
  if (values.role_ids) values.role_ids = [values.role_ids];
  const button = form.querySelector("button");
  button.disabled = true;
  try {
    const response = await fetch(url, {
      method: form.dataset.method || "POST",
      headers: {
        "Content-Type": "application/json",
        "X-CSRF-Token": document.querySelector("[data-csrf]").dataset.csrf,
      },
      body: JSON.stringify(values),
    });
    if (response.status === 401) return location.assign("/login");
    const data = response.status === 204 ? {} : await response.json().catch(() => ({}));
    if (!response.ok) throw Error(data.error?.message || "Check the form and try again");
    if (data.token) {
      form.querySelector("output").textContent = data.token;
    } else if (data.project_id && form.hasAttribute("data-invite")) {
      location.assign("/projects/" + data.project_id);
    } else if (form.dataset.redirect) {
      location.assign(form.dataset.redirect.replace("{id}", data.id));
    } else {
      location.reload();
    }
  } catch (error) {
    notice.textContent = error.message;
    notice.hidden = false;
  } finally {
    button.disabled = false;
  }
});

const feed = document.querySelector("[data-stream]");
if (feed) {
  const source = new EventSource(feed.dataset.stream);
  const live = document.querySelector("#live");
  source.onopen = () => { live.textContent = "● Live · UTC"; };
  source.onerror = () => { live.textContent = "Reconnecting"; };
  const types = [
    "project.created", "role.created", "role.updated", "role.deleted",
    "member.joined", "invitation.created", "agent.created", "agent.run.queued",
    "agent.run.started", "agent.run.events", "agent.run.submitted", "agent.run.completed",
    "agent.run.failed", "agent.run.cancelled", "agent.run.awaiting_input", "agent.run.answered",
    "task.created", "task.assigned", "task.updated", "task.deleted", "task.completed",
    "artifact.created", "artifact.updated", "artifact.approved", "review.requested",
    "review.approved", "review.rejected", "message.posted", "dependency.changed", "build.completed",
  ];
  for (const type of types) {
    source.addEventListener(type, () => htmx.trigger(document.body, "refresh"));
  }
}
