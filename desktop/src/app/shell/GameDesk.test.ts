// @vitest-environment happy-dom
import { act, createElement, useContext } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, onTestFinished, vi } from "vitest";
import { WorkspacePanels } from "../../age/WorkspacePanels";
import { GameDesk } from "./GameDesk";
import { invoke } from "@tauri-apps/api/core";
vi.mock("@tauri-apps/plugin-dialog", () => ({ ask: async () => true }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => ({ setTitle: vi.fn() }),
}));
function Panels() {
  const workspace = useContext(WorkspacePanels)!;
  return createElement(
    "div",
    null,
    workspace.navigation,
    workspace.panel,
    createElement("textarea", { "aria-label": "Agent draft" }),
  );
}
function TestWorkspace() {
  return createElement(GameDesk, {
    children: createElement(Panels),
    enabled: true,
    cwd: "/game",
    selectFolder: vi.fn(),
    gameActive: true,
    onGame: vi.fn(),
    onTools: vi.fn(),
    blocks: [
      {
        id: "plan",
        role: "plan",
        text: "# **Forest** &amp; sky\nBuild a lookout.",
      },
    ],
  });
}
it("shares an edited plan only after confirmation and enforces independent review", async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const requests = vi.mocked(invoke);
  let repo: string | null = null;
  requests.mockImplementation(async (command, args) => {
    if (command === "inspect_game_repository")
      return { root: "/game", github: "studio/ridge" };
    const { path } = args as { path: string };
    if (path === "sign-in") return { github: false, dev: true };
    if (path === "login") return { id: "u1", name: "designer" };
    if (path === "logout") return null;
    if (path === "projects/game/repository") {
      repo = "studio/ridge";
      return { game_repo: repo };
    }
    if (path === "projects/game/tasks") return {};
    if (path === "projects")
      return [
        { id: "game", name: "Dawn Ridge", description: "A mountain city" },
      ];
    if (path === "projects/game/desk")
      return {
        member: "me",
        game_repo: repo,
        permissions: ["project.admin"],
        members: [],
        roles: [],
        agents: [],
        tasks: [],
        runs: [],
        activity: [],
        docs: [
          {
            id: "doc",
            version: 1,
            title: "Sky",
            status: "proposed",
            agentOwner: "me",
            body: "<script>unsafe()</script>",
          },
        ],
      };
    throw new Error(path);
  });
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const click = async (label: string) => {
    await act(async () => {
      host
        .querySelector<HTMLButtonElement>('button[aria-label="' + label + '"]')!
        .click();
    });
  };
  try {
    await act(async () => root.render(createElement(TestWorkspace)));
    expect(host.querySelector('[aria-label="Plan to task"]')).toBeNull();
    expect(host.textContent).not.toContain("Game desk");
    const draft = host.querySelector<HTMLTextAreaElement>(
      '[aria-label="Agent draft"]',
    )!;
    draft.value = "Work in progress";
    await click("Overview");
    const input = host.querySelector<HTMLInputElement>("input")!;
    input.value = "designer";
    await act(async () => host.querySelector("form")!.requestSubmit());
    expect(host.querySelector("h1")?.textContent).toBe("Dawn Ridge");
    const repoAction = async (text: string) => {
      const action = [...host.querySelectorAll(".mk-repository button")].find(
        (button) => button.textContent === text,
      ) as HTMLButtonElement;
      await act(async () => action.click());
    };
    await repoAction("Link current folder");
    expect(host.textContent).toContain("Active checkout");
    expect(repo).toBeNull();
    await repoAction("Share studio/ridge with team");
    expect(requests).toHaveBeenCalledWith("makria_request", {
      path: "projects/game/repository",
      method: "PATCH",
      body: { expected: null, game_repo: "studio/ridge" },
    });
    expect(host.textContent).toContain("Team · studio/ridge");
    await click("Reviews");
    expect(host.textContent).toContain("Independent review required");
    expect(host.querySelector("script")).toBeNull();
    expect(host.querySelector("iframe")).toBeNull();
    await click("Tasks");
    expect(host.querySelector('[aria-label="Filter tasks"]')).toBeTruthy();
    await click("Close panel");
    expect(host.querySelector(".mk-panel")).toBeNull();
    expect(host.querySelector('[aria-label="Agent draft"]')).toBe(draft);
    expect(draft.value).toBe("Work in progress");
    await click("Plan to task");
    const title = document.querySelector<HTMLInputElement>('[name="title"]')!;
    expect(title.value).toBe("**Forest** & sky");
    expect(
      document.querySelector<HTMLTextAreaElement>('[name="description"]')!
        .value,
    ).toContain("Build a lookout.");
    const shared = () =>
      requests.mock.calls.filter(
        ([, args]) => (args as { path: string }).path === "projects/game/tasks",
      );
    expect(shared()).toHaveLength(0);
    title.value = "Forest lookout";
    await act(async () => title.form!.requestSubmit());
    expect(shared()).toHaveLength(1);
    expect(shared()[0][1]).toMatchObject({
      method: "POST",
      body: { title: "Forest lookout" },
    });
  } finally {
    await act(async () => root.unmount());
    host.remove();
    localStorage.clear();
    vi.unstubAllGlobals();
  }
});

const task = {
  id: "first",
  key: "T-1",
  title: "Lookout",
  description: "High ground",
  status: "in_progress",
  assignee_member_id: "me",
  dependencies: [],
  documents: [],
};
const failedRun = {
  id: "run-1",
  title: "Lookout",
  status: "failed",
  owner: "me",
  agent: "builder",
  task: "first",
  question: "",
  summary: "time limit reached",
  attempt: 1,
  retried: false,
};
let inbox = {};
async function openDesk(
  page: string,
  permissions = ["project.admin"],
  tasks = [task],
  github?: () => Promise<unknown>,
) {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const requests = vi.mocked(invoke).mockReset();
  requests.mockImplementation(async (_, args) => {
    const { path } = args as { path: string };
    if (path === "sign-in") return { github: !!github, dev: !github };
    if (path === "login") return { id: "u1", name: "Sam" };
    if (path === "login/github") return github!();
    if (path === "projects") return [{ id: "game", name: "Ridge" }];
    if (path === "runs/r9/change") return { diff: "+loud", checks: [] };
    if (path === "projects/game/desk")
      return {
        member: "me",
        permissions,
        tasks,
        members: [
          {
            id: "me",
            name: "Sam",
            roles: ["Designer"],
            role_ids: ["role-1"],
          },
        ],
        roles: [
          { id: "role-1", name: "Designer" },
          { id: "role-2", name: "Reviewer" },
        ],
        agents: [
          { id: "bot", handle: "builder", owner: "me", status: "active" },
          { id: "old", handle: "resting", owner: "you", status: "paused" },
        ],
        runs: [failedRun, { ...failedRun, id: "run-2", retried: true }],
        activity: [],
        ...inbox,
        docs: [],
      };
    if (path === "projects/game/invitations") return { token: "sample" };
    if (path === "projects/game/runner-key") return { key: "sample-key" };
    if (path.endsWith("/comments"))
      return [
        {
          id: "c1",
          at: "2026-01-01T10:00:00Z",
          author: "@builder",
          to: "@resting",
          human: false,
          body: "Which height?",
        },
      ];
    if (path.endsWith("/events")) return [];
    if (path.endsWith("/context"))
      return {
        attempt: 1,
        config_version: 2,
        limits: { max_turns: 40, max_wall_minutes: 30 },
        sources: [],
        denials: [],
      };
    if (path === "agents/bot")
      return {
        id: "bot",
        handle: "builder",
        owner: "me",
        status: "active",
        version: 2,
        instructions: "Keep it small",
        tools: ["read_artifact"],
        harness_preference: ["codex"],
        writable_paths: [],
        subscriptions: ["document.changed"],
        limits: { max_turns: 40, max_wall_minutes: 30 },
      };
    return {};
  });
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  onTestFinished(async () => {
    await act(async () => root.unmount());
    host.remove();
    vi.unstubAllGlobals();
  });
  await act(async () => root.render(createElement(TestWorkspace)));
  await clickButton(page);
  if (github) return requests;
  host.querySelector<HTMLInputElement>('[name="alias"]')!.value = "Sam";
  await clickButton("Enter studio");
  return requests;
}
async function clickButton(name: string) {
  const button = [...document.querySelectorAll("button")].find(
    (b) => (b.getAttribute("aria-label") ?? b.textContent) === name,
  );
  expect(button, name).toBeTruthy();
  await act(async () => button!.click());
}
async function escape() {
  await act(async () => {
    window.dispatchEvent(
      new KeyboardEvent("keydown", { key: "Escape", cancelable: true }),
    );
  });
}
const dialog = () =>
  document.querySelector<HTMLElement>('[role="dialog"][aria-modal="true"]');
const formValues = () =>
  Object.fromEntries(new FormData(dialog()!.querySelector("form")!));

it("submits task status and assignee IDs, resetting selections on reopen", async () => {
  const requests = await openDesk("Tasks");
  await clickButton("New task");
  expect(formValues()).toEqual({
    title: "",
    description: "",
    status: "backlog",
    assignee: "",
  });
  dialog()!.querySelector<HTMLInputElement>('[name="title"]')!.value = "Forest";
  await clickButton("Status: Backlog");
  await clickButton("In progress");
  await clickButton("Assign to: Unassigned");
  await clickButton("@builder");
  await clickButton("Save");
  expect(requests).toHaveBeenCalledWith("makria_request", {
    path: "projects/game/tasks",
    method: "POST",
    body: {
      title: "Forest",
      description: "",
      status: "in_progress",
      assignee_agent_id: "bot",
    },
  });
  await clickButton("New task");
  expect(formValues()).toMatchObject({ status: "backlog", assignee: "" });
});

it("omits a disabled assignee when editing and defaults to the first other dependency", async () => {
  const requests = await openDesk(
    "Tasks",
    ["task.create"],
    [task, { ...task, id: "second", key: "T-2", title: "Bridge" }],
  );
  await clickButton("Task details: T-1 Lookout");
  expect(
    dialog()!.querySelector<HTMLButtonElement>('[aria-label="Assign to: Sam"]')!
      .disabled,
  ).toBe(true);
  expect(formValues()).toEqual({
    title: "Lookout",
    description: "High ground",
    status: "in_progress",
  });
  await clickButton("Save");
  expect(requests).toHaveBeenCalledWith("makria_request", {
    path: "tasks/first",
    method: "PATCH",
    body: {
      title: "Lookout",
      description: "High ground",
      status: "in_progress",
    },
  });
  await clickButton("Task details: T-1 Lookout");
  await clickButton("Add dependency");
  expect(formValues()).toEqual({ depends_on_task_id: "second" });
});

it("requires a role and a valid dependency before sending their IDs", async () => {
  const requests = await openDesk("Team & agents");
  await clickButton("Invite teammate");
  await clickButton("Create invitation");
  expect(dialog()?.querySelector('[role="alert"]')?.textContent).toBe(
    "Choose a role.",
  );
  await clickButton("Role: Choose a role");
  await clickButton("Designer");
  await clickButton("Create invitation");
  expect(requests).toHaveBeenCalledWith("makria_request", {
    path: "projects/game/invitations",
    method: "POST",
    body: { role_ids: ["role-1"] },
  });
  await escape();
  await clickButton("Tasks");
  await clickButton("Task details: T-1 Lookout");
  await clickButton("Add dependency");
  await clickButton("Save");
  expect(dialog()?.querySelector('[role="alert"]')?.textContent).toBe(
    "Choose a task to depend on.",
  );
  expect(requests).not.toHaveBeenCalledWith(
    "makria_request",
    expect.objectContaining({ path: "tasks/first/dependencies" }),
  );
});

it("gives Escape to the menu, then the dialog, then the panel", async () => {
  await openDesk("Knowledge");
  await clickButton("New document");
  expect(document.activeElement).toBe(
    dialog()!.querySelector('[name="title"]'),
  );
  expect(document.querySelector(".mk-panel")?.closest("[inert]")).toBeTruthy();
  expect(formValues().artifact_type).toBe("note");
  await clickButton("Type: Note");
  expect(document.querySelector("[data-dialog-popover]")).toBeTruthy();
  await escape();
  expect(document.querySelector("[data-dialog-popover]")).toBeNull();
  expect(dialog()).toBeTruthy();
  await escape();
  expect(dialog()).toBeNull();
  expect(document.querySelector(".mk-panel")).toBeTruthy();
  await escape();
  expect(document.querySelector(".mk-panel")).toBeNull();
});

it("keeps busy dialogs open and reports a failed save inside the dialog", async () => {
  const requests = await openDesk("Tasks");
  await clickButton("New task");
  dialog()!.querySelector<HTMLInputElement>('[name="title"]')!.value = "Forest";
  let fail!: (message: string) => void;
  requests.mockReturnValueOnce(
    new Promise((_, reject) => {
      fail = reject;
    }),
  );
  await clickButton("Save");
  expect(dialog()!.querySelector('[aria-label="Close"]')).toBeNull();
  await escape();
  await act(async () => {
    document
      .querySelector(".dialog-scrim")!
      .dispatchEvent(new MouseEvent("mousedown", { bubbles: true }));
  });
  expect(dialog()?.textContent).toContain("Saving…");
  await act(async () => fail("Could not save"));
  expect(dialog()?.querySelector('[role="alert"]')?.textContent).toBe(
    "Could not save",
  );
  await escape();
  expect(dialog()).toBeNull();
  expect(document.querySelector('[role="alert"]')).toBeNull();
  expect(document.querySelector(".mk-panel")).toBeTruthy();
});

it("signs in through GitHub, cancels quietly and signs out", async () => {
  const answers: { ok: (v: unknown) => void; no: (e: string) => void }[] = [];
  const requests = await openDesk(
    "Overview",
    undefined,
    undefined,
    () => new Promise((ok, no) => answers.push({ ok, no })),
  );
  expect(document.querySelector('[name="alias"]')).toBeNull();
  await clickButton("Sign in with GitHub");
  expect(document.body.textContent).toContain("in your browser");
  await clickButton("Cancel");
  expect(requests).toHaveBeenCalledWith("makria_request", {
    path: "logout",
    method: "POST",
    body: {},
  });
  await act(async () => answers[0].no("Sign-in cancelled."));
  expect(document.querySelector('[role="alert"]')).toBeNull();
  await clickButton("Sign in with GitHub");
  await act(async () => answers[1].no("Studio refused this sign-in."));
  expect(document.body.textContent).toContain("Studio refused this sign-in.");
  await clickButton("Sign in with GitHub");
  await act(async () => answers[2].ok({ id: "u7", name: "player-7" }));
  expect(document.querySelector("h1")?.textContent).toBe("Ridge");
  expect(document.body.textContent).toContain("player-7");
  await clickButton("Sign out");
  expect(document.querySelector("h1")).toBeNull();
  expect(document.body.textContent).not.toContain("player-7");
});

it("lets an administrator change member roles", async () => {
  const requests = await openDesk("Team & agents");
  await clickButton("Change roles for Sam");
  const boxes = [
    ...dialog()!.querySelectorAll<HTMLInputElement>('[name="role_ids"]'),
  ];
  expect(boxes.map((b) => b.checked)).toEqual([true, false]);
  await act(async () => boxes[1].click());
  await clickButton("Save");
  expect(requests).toHaveBeenCalledWith("makria_request", {
    path: "projects/game/members/me",
    method: "PATCH",
    body: { expected: ["role-1"], role_ids: ["role-1", "role-2"] },
  });
});

it("hides role changes from members who cannot make them", async () => {
  await openDesk("Team & agents", ["task.create"]);
  expect(document.querySelector(".mk-panel")!.textContent).toContain("Members");
  expect(
    document.querySelector('[aria-label="Change roles for Sam"]'),
  ).toBeNull();
});

it("saves agent settings against the version that was opened", async () => {
  const requests = await openDesk("Team & agents");
  expect(
    document.querySelector('[aria-label="Settings for @resting"]'),
  ).toBeNull();
  await clickButton("Settings for @builder");
  dialog()!.querySelector<HTMLTextAreaElement>("textarea")!.value = "Go big";
  await clickButton("Save");
  expect(requests).toHaveBeenCalledWith("makria_request", {
    path: "agents/bot",
    method: "PATCH",
    body: {
      expected_version: 2,
      status: "active",
      instructions: "Go big",
      harness_preference: ["codex"],
      tools: ["read_artifact"],
      subscriptions: ["document.changed"],
      limits: { max_turns: 40, max_wall_minutes: 30 },
    },
  });
});

it("retries a failed run once and never offers a paused agent", async () => {
  const requests = await openDesk("Team & agents", undefined, [
    { ...task, assignee_member_id: null, assignee_agent_id: "bot" } as never,
  ]);
  const history = [
    ...document.querySelectorAll<HTMLButtonElement>(
      '[aria-label="Run history: Lookout @builder"]',
    ),
  ];
  await act(async () => history[1].click());
  expect(dialog()!.textContent).not.toContain("Retry");
  await escape();
  await act(async () => history[0].click());
  await clickButton("Retry");
  expect(requests).toHaveBeenCalledWith("makria_request", {
    path: "runs/run-1/retry",
    method: "POST",
    body: {},
  });
  await clickButton("Tasks");
  await clickButton("New task");
  await clickButton("Assign to: Unassigned");
  expect(document.body.textContent).not.toContain("@resting");
});

it("puts agent requests, questions and stalled discussions in front of their owner", async () => {
  const request = {
    id: "ask",
    title: "Sea height",
    needs: "In meters",
    task: "second",
    from: "resting",
    to: "builder",
    owner: "me",
  };
  inbox = {
    requests: [
      request,
      { ...request, id: "other", title: "Sky", owner: "you" },
    ],
    notices: [{ id: "n1", task: "first", agent: "builder", text: "D-1 moved" }],
    runs: [{ ...failedRun, status: "awaiting_input", question: "How high?" }],
  };
  onTestFinished(() => void (inbox = {}));
  const requests = await openDesk("Overview", undefined, [
    { ...task, needs_person: true } as never,
    { ...task, id: "second", key: "T-2", title: "Bridge" },
  ]);
  const sent = (path: string, body: object, method = "POST") =>
    expect(requests).toHaveBeenCalledWith("makria_request", {
      path,
      method,
      body,
    });
  expect(document.querySelector('[aria-label="Accept: Sky"]')).toBeNull();

  await clickButton("Accept: Sea height");
  await clickButton("Accept");
  sent("dependency-requests/ask/accept", {});
  await clickButton("Accept: Sea height");
  await clickButton("Provided by: A new task for @builder");
  await clickButton("T-1 Lookout");
  await clickButton("Accept");
  sent("dependency-requests/ask/accept", { task_id: "first" });

  await clickButton("Decline: Sea height");
  dialog()!.querySelector("textarea")!.value = "Not now";
  await clickButton("Decline");
  sent("dependency-requests/ask/decline", { reason: "Not now" });

  await clickButton("Dismiss: D-1 moved");
  sent("notices/n1/dismiss", {});

  await clickButton("Answer: Lookout");
  dialog()!.querySelector<HTMLInputElement>('[name="answer"]')!.value = "Ten";
  await clickButton("Save");
  sent("runs/run-1/answer", {
    answer: "Ten",
    question: "How high?",
  });

  await clickButton("Discuss: Lookout");
  expect(dialog()!.textContent).toContain("@builder to @resting · Agent");
  dialog()!.querySelector("textarea")!.value = "Ten meters";
  await clickButton("Send");
  sent("tasks/first/comments", { body: "Ten meters" });
  dialog()!.querySelector("textarea")!.value = "Half written";
  await clickButton("Close for agents");
  sent("tasks/first/discussion", { closed: true }, "PATCH");
  expect(dialog()!.querySelector("textarea")!.value).toBe("Half written");
  expect(dialog()!.textContent).toContain("Reopen for agents");
});

it("removes a dependency and withdraws a request", async () => {
  inbox = {
    requests: [
      {
        id: "ask",
        title: "Sky",
        needs: "Blue",
        task: "first",
        from: "builder",
        to: "resting",
        owner: "you",
        asker: "me",
      },
    ],
  };
  onTestFinished(() => void (inbox = {}));
  const requests = await openDesk("Tasks", undefined, [
    { ...task, dependencies: ["second"] },
    { ...task, id: "second", key: "T-2", title: "Bridge", status: "cancelled" },
  ]);
  const open = () => clickButton("Task details: T-1 Lookout");
  await open();
  await clickButton("Remove T-2 Bridge");
  expect(requests).toHaveBeenCalledWith("makria_request", {
    path: "tasks/first/dependencies/second",
    method: "DELETE",
    body: {},
  });
  await open();
  await clickButton("Withdraw Sky");
  expect(requests).toHaveBeenCalledWith("makria_request", {
    path: "dependency-requests/ask/decline",
    method: "POST",
    body: { reason: "Withdrawn" },
  });
});

it("sends the reason with a rejected change", async () => {
  inbox = {
    changes: [
      {
        run_id: "r9",
        title: "Calm water",
        agent: "resting",
        owner: "you",
        status: "pending",
        run_status: "submitted",
        branch: "age/run-r9",
        head_commit: "b",
        files: [],
        checks: [],
      },
    ],
  };
  onTestFinished(() => void (inbox = {}));
  const requests = await openDesk("Reviews");
  const row = document.querySelector<HTMLDetailsElement>("details.mk-doc")!;
  await act(async () => {
    row.open = true;
    row.dispatchEvent(new Event("toggle"));
  });
  await clickButton("Reject");
  dialog()!.querySelector("textarea")!.value = "Too loud";
  await act(async () =>
    [...dialog()!.querySelectorAll("button")]
      .find((b) => b.textContent === "Reject")!
      .click(),
  );
  expect(requests).toHaveBeenCalledWith("makria_request", {
    path: "runs/r9/change/reject",
    method: "POST",
    body: { head_commit: "b", note: "Too loud" },
  });
});

it("does not queue a blocked task", async () => {
  await openDesk("Tasks", undefined, [
    {
      ...task,
      assignee_member_id: null,
      assignee_agent_id: "bot",
      blocked: true,
    } as never,
  ]);
  const queue = [...document.querySelectorAll("button")].find(
    (b) => b.textContent === "Queue run",
  );
  expect(queue!.disabled).toBe(true);
  expect(document.body.textContent).toContain("Blocked");
});

it("shows a runner key once", async () => {
  await openDesk("Team & agents");
  await clickButton("Connect runner");
  expect(document.querySelector('[value="sample-key"]')).toBeNull();
  await clickButton("Create key");
  expect(document.querySelector('[value="sample-key"]')).toBeTruthy();
  await escape();
  await clickButton("Connect runner");
  expect(document.querySelector('[value="sample-key"]')).toBeNull();
});
