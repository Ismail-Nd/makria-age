import { createRoot } from "react-dom/client";
import { GameStage } from "../../src/age/GameStage";
import { GameDesk } from "../../src/app/shell/GameDesk";
import { EmptySession } from "../../src/features/sessions/ui/EmptySession";
import "../../src/styles/index.css";

// Real AGE screens over sample data. Only native IPC is fake.
// ?game=<address> plays that browser game. ?light, ?accent, ?long (long folder name), ?empty (no shared projects) ?github (GitHub sign-in) and ?clean (no Git changes).
const query = new URLSearchParams(location.search);
const root = document.documentElement;
root.classList.toggle("theme-light", query.has("light"));
if (query.has("accent")) {
  root.classList.add("has-user-accent");
  root.style.setProperty("--user-accent-color", "#d97757");
  root.style.setProperty("--user-accent-foreground", "#000000");
}
const folder = query.has("long")
  ? "2026-12-19-ember-hollow-master-project-with-a-long-name"
  : "ember-hollow";
const cwd = "/games/" + folder;
const at = "2026-12-20T09:30:00Z";
const file = (relative: string) => ({
  name: relative.split("/").pop()!,
  path: cwd + "/" + relative,
  relative,
});
const task = (key: string, title: string, status: string, extra = {}) => ({
  id: key,
  key,
  title,
  description: "Block out the first encounter and note open questions.",
  status,
  assignee_agent_id: null,
  assignee_member_id: null,
  dependencies: [] as string[],
  documents: [] as string[],
  ...extra,
});
const doc = (key: string, title: string, kind: string, status: string) => ({
  id: key,
  key,
  title,
  kind,
  status,
  version: 2,
  author: "Sample author",
  agentOwner: null,
  body: "The lantern reveals hidden paths but attracts the Hollow.",
});
const run = (id: string, title: string, status: string) => ({
  id,
  title,
  status,
  owner: "m1",
  agent: "builder",
  task: "T-2",
  question: status === "awaiting_input" ? "Which input map should I use?" : "",
  summary: "Added the lantern scene and its input action.",
  attempt: status === "failed" ? 2 : 1,
  retried: false,
});
const desk = {
  game_repo: "example/ember-hollow",
  member: "m1",
  studio_url: "http://127.0.0.1:8080",
  permissions: ["project.admin"],
  members: [
    {
      id: "m1",
      name: "Sample owner",
      roles: ["Producer"],
      role_ids: [] as string[],
    },
    {
      id: "m2",
      name: "Sample artist",
      roles: ["Artist", "Reviewer"],
      role_ids: ["r1"],
    },
  ],
  roles: [
    { id: "r1", name: "Designer" },
    { id: "r2", name: "Engineer" },
  ],
  agents: [
    { id: "a1", handle: "builder", owner: "m1", status: "active" },
    { id: "a2", handle: "painter", owner: "m2", status: "paused" },
  ],
  tasks: [
    task("T-1", "Lantern light radius and falloff", "in_progress", {
      assignee_member_id: "m2",
    }),
    task("T-2", "Player interaction with doors and levers", "ready", {
      assignee_agent_id: "a1",
      dependencies: ["T-1"],
      blocked: true,
      documents: ["DES-02"],
    }),
    task("T-3", "Hollow patrol behaviour", "in_review", {
      needs_person: true,
    }),
    task("T-4", "Main menu", "done"),
  ],
  docs: [
    doc("DES-01", "Lantern mechanic", "mechanic", "proposed"),
    doc("DES-02", "Game vision", "vision", "approved"),
  ],
  runs: [
    run("r-1", "Player interaction", "awaiting_input"),
    run("r-2", "Hollow patrol", "running"),
    run("r-3", "Door audio", "failed"),
  ],
  changes: [
    {
      run_id: "0c5c2f0e-6d0b-4e0e-9f56-2f0a4a6f7a11",
      title: "Calm water in the harbour",
      task_key: "T-5",
      task_id: "T-5",
      agent: "painter",
      owner: "m2",
      status: "approved",
      run_status: "submitted",
      branch: "age/run-0c5c2f0e",
      repo: "example/ember-hollow",
      head_commit: "b".repeat(40),
      reviewer: "Sample owner",
      note: null,
      files: [],
      checks: [],
      integration: {
        pull_request: 12,
        passed: false,
        checked_at: at,
        merge_commit: null,
        checks: [
          { name: "build", result: "failed" },
          { name: "test", result: "passed" },
        ],
      },
    },
    {
      run_id: "7d1f4a52-0f43-4c55-8d5b-0d9a7f1b2c33",
      title: "Lantern flicker",
      task_key: "T-6",
      task_id: "T-6",
      agent: "builder",
      owner: "m1",
      status: "approved",
      run_status: "submitted",
      branch: "age/run-7d1f4a52",
      repo: "example/ember-hollow",
      head_commit: "c".repeat(40),
      reviewer: "Sample artist",
      note: null,
      files: [],
      checks: [],
      integration: {
        pull_request: 9,
        passed: true,
        checked_at: at,
        merge_commit: "d".repeat(40),
        checks: [{ name: "build", result: "passed" }],
      },
    },
  ],
  requests: [
    {
      id: "q1",
      title: "Lever animation",
      needs: "A pull and a release clip",
      task: "T-3",
      from: "painter",
      to: "builder",
      owner: "m1",
    },
  ],
  notices: [
    {
      id: "n1",
      task: "T-2",
      agent: "builder",
      text: "DES-02 Game vision is now at version 3. The last run used version 2.",
    },
  ],
  activity: [
    { id: 1, kind: "task.updated", detail: "T-3 in review", actor: "m2", at },
    { id: 2, kind: "artifact.proposed", detail: "", actor: "m1", at },
  ],
};
const agentSettings = {
  ...desk.agents[0],
  version: 3,
  instructions: "Keep scenes small. Ask before you add an input action.",
  tools: ["search_knowledge", "read_artifact", "propose_artifact_version"],
  harness_preference: ["claude_code"],
  writable_paths: ["scenes/world/**"],
  subscriptions: ["document.changed"],
  limits: { max_turns: 40, max_wall_minutes: 30 },
};
const source = (
  how: string,
  kind: string,
  title: string,
  version = 0,
  note = "",
) => ({ how, kind, ref_id: title, version, title, note, at });
const runContext = {
  attempt: 2,
  retry_of: "r-0",
  status: "failed",
  failure_reason: "time limit reached",
  config_version: 3,
  limits: agentSettings.limits,
  started_at: at,
  ended_at: at,
  deadline: at,
  sources: [
    source("given", "instructions", "builder", 3),
    source("given", "task", "Door audio", 0, "T-5"),
    source("given", "attempt", "Attempt 1", 0, "harness stopped"),
    source("given", "document", "DES-02 Game vision", 2),
    source("opened", "document", "DES-01 Lantern mechanic", 1),
  ],
  denials: [{ at, tool: "post_message" }],
};
async function invoke(command: string, args: Record<string, unknown> = {}) {
  switch (command) {
    case "plugin:event|listen":
      return 0;
    case "makria_request": {
      const path = String(args.path);
      if (path === "sign-in")
        return { github: query.has("github"), dev: !query.has("github") };
      if (path.startsWith("login")) return { id: "m1", name: "Sample member" };
      if (path === "projects")
        return query.has("empty")
          ? []
          : [
              {
                id: "p1",
                name: "Ember Hollow",
                description:
                  "A lantern-lit exploration game about finding the way home.",
              },
            ];
      if (path.endsWith("/desk")) return desk;
      if (path.startsWith("agents/")) return agentSettings;
      if (path.endsWith("/context")) return runContext;
      if (path.endsWith("/runner-key")) return { key: "sample-runner-key" };
      if (path.endsWith("/comments"))
        return [
          {
            id: "c1",
            at,
            author: "@painter",
            to: "@builder",
            human: false,
            body: "Which height should the patrol path use?",
          },
          {
            id: "c2",
            at,
            author: "Sample owner",
            human: true,
            body: "Two meters.",
          },
        ];
      if (path.endsWith("/events"))
        return [
          { seq: 1, event: { kind: "message", text: "Read the task brief." } },
          { seq: 2, event: { kind: "tool.call", name: "read_scene" } },
        ];
      if (path.endsWith("/invitations")) return { token: "sample-invitation" };
      return {};
    }
    case "web_game_open":
      return { name: "First Light", url: query.get("game") };
    case "web_game_revision":
      return (window as { gameRevision?: string }).gameRevision ?? "1";
    case "list_project_files":
      if (query.has("game")) return [file("age.game.json")];
      return [
        "project.godot",
        "scenes/main.tscn",
        "scenes/lantern.tscn",
        "art/lantern.png",
        "art/door.png",
      ].map(file);
    case "list_external_editors":
      return [
        { id: "code", name: "VS Code" },
        { id: "zed", name: "Zed" },
      ];
    case "git_diff_files":
      return {
        branch: "age/lantern",
        head: "0123456789",
        files: query.has("clean")
          ? []
          : [
              {
                ...file("scripts/lantern.gd"),
                status: "modified",
                additions: 2,
                deletions: 1,
                staged: false,
                unstaged: true,
              },
            ],
        additions: 2,
        deletions: 1,
        remote: null,
        upstream: null,
        defaultBranch: "main",
        ahead: 0,
        behind: 0,
        aheadOfDefault: 0,
        headPushed: false,
      };
    case "git_file_diff":
      return {
        ...file("scripts/lantern.gd"),
        status: "modified",
        original: "extends Node3D\nvar radius = 4.0\n",
        current:
          "extends Node3D\n@export var radius := 6.0\nsignal lit(on: bool)\n",
        binary: false,
        tooLarge: false,
      };
    case "inspect_game_repository":
      return { root: cwd, github: "example/ember-hollow" };
    case "list_dir":
      return ["project.godot", "README.md"].map((name) => ({
        ...file(name),
        isDir: false,
        ignored: false,
      }));
    default:
      return null;
  }
}
Object.assign(window, {
  __TAURI_EVENT_PLUGIN_INTERNALS__: { unregisterListener: () => {} },
  __TAURI_INTERNALS__: {
    metadata: {
      currentWindow: { label: "main" },
      currentWebview: { label: "main" },
    },
    transformCallback: () => 0,
    convertFileSrc: (path: string) => path,
    invoke,
  },
});
const noop = () => {};
const active = { id: "s1", title: "Lantern light pass", harness: "codex" };
const history = [
  active,
  { id: "s2", title: "Hollow patrol AI", harness: "claude" },
] as never;
createRoot(document.getElementById("root")!).render(
  <div className="workspace-background flex h-full flex-col bg-background-base text-content">
    <GameDesk
      enabled
      gameActive
      cwd={cwd}
      selectFolder={noop}
      onGame={noop}
      onTools={noop}
    >
      <div className="age-editor" data-game="true">
        <GameStage
          cwd={cwd}
          branch="age/lantern"
          recent={[]}
          history={history}
          active={active}
          busy={new Set(["s2"])}
          approvals={new Set()}
          openFolder={noop}
          selectFolder={noop}
          newSession={noop}
          selectSession={noop}
          settings={noop}
          ask={(text) => {
            Object.assign(window, { asked: text });
            return true;
          }}
        />
        <div className="ag-thread flex min-h-0 min-w-0 flex-1">
          <div className="min-w-0 flex-1">
            <EmptySession
              cwd={cwd}
              project={folder}
              onOpenFile={noop}
              composer={
                <div
                  data-composer-box
                  className="pointer-events-auto relative rounded-xl border border-content/10 p-3 text-[13px] text-content/50"
                >
                  Composer placeholder
                  <button className="primary-action ml-2 rounded-md px-2 py-1 text-[12px]">
                    Send
                  </button>
                </div>
              }
            />
          </div>
        </div>
      </div>
    </GameDesk>
  </div>,
);

// ?launch plays the real launch intro over the workspace.
if (query.has("launch")) {
  const splash = document.createElement("div");
  splash.id = "boot-splash";
  splash.className = "launch-intro";
  splash.style.cssText = "position:fixed;inset:0;z-index:2147483647";
  document.body.append(splash);
  const { playLaunchIntro } =
    await import("../../src/features/launch/launchIntro");
  void playLaunchIntro(splash, {
    reveal: () => root.classList.add("launch-reveal"),
    done: () => {
      splash.remove();
      root.classList.remove("launch-reveal");
    },
  });
}
