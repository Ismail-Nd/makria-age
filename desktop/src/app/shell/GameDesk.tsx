import { useGameRepository } from "../../age/useGameRepository";
import { WorkspacePanels } from "../../age/WorkspacePanels";
import { authoredBrief, latestBrief, type Brief } from "../../age/plan";
import type { Block } from "../../features/sessions/model/session";
import {
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
  type FormEvent,
} from "react";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import {
  Bot,
  Clock,
  Code,
  DashboardSquare,
  FileScript,
  Folder,
  CheckCircle,
  ListBullet,
  Minus,
  Plus,
  RefreshCw,
  Square,
  X,
  ChevronRight,
} from "../../shared/ui/icons";

type Project = { id: string; name: string; description: string };
type Person = { id: string; name: string; roles: string[] };
type Agent = { id: string; handle: string; owner: string };
type Task = {
  id: string;
  key: string;
  title: string;
  description: string;
  status: string;
  assignee_agent_id: string | null;
  assignee_member_id: string | null;
  dependencies: string[];
};
type Doc = {
  id: string;
  title: string;
  version: number;
  kind: string;
  key: string;
  body: string;
  author: string;
  status: string;
  agentOwner: string | null;
};
type Run = {
  id: string;
  title: string;
  status: string;
  owner: string;
  agent: string;
  question: string;
  summary: string;
  task: string;
};
type Desk = {
  game_repo?: string | null;
  member: string;
  permissions: string[];
  members: Person[];
  roles: { id: string; name: string }[];
  agents: Agent[];
  tasks: Task[];
  docs: Doc[];
  runs: Run[];
  activity: {
    id: number;
    kind: string;
    detail: string;
    actor: string;
    at: string;
  }[];
};
type RecordItem = {
  seq: number;
  event: { kind: string; text?: string; name?: string; summary?: string };
};
const tabs = [
  ["Overview", DashboardSquare],
  ["Tasks", ListBullet],
  ["Team & agents", Bot],
  ["Knowledge", FileScript],
  ["Reviews", CheckCircle],
  ["Activity", Clock],
] as const;
type Page = (typeof tabs)[number][0];
const stages = [
  "backlog",
  "ready",
  "in_progress",
  "in_review",
  "done",
  "cancelled",
];
const label = (s: string) => s?.replace(/[._]/g, " ") || "Unversioned";
function api<T>(path: string, body?: object, method = body ? "POST" : "GET") {
  return invoke<T>("makria_request", { method, path, body: body ?? null });
}
function Status({ value }: { value: string }) {
  return (
    <span className="mk-tag" data-status={value}>
      {label(value)}
    </span>
  );
}
function Empty({ children }: { children: ReactNode }) {
  return <p className="mk-empty">{children}</p>;
}
type WorkspaceProps = {
  agentBusy?: boolean;
  cwd: string;
  selectFolder: (path: string) => void;
  children: ReactNode;
  gameActive: boolean;
  onGame: () => void;
  onTools: () => void;
  blocks?: readonly Block[];
};
export function GameDesk({
  enabled,
  ...props
}: WorkspaceProps & { enabled: boolean }) {
  return enabled ? <TeamWorkspace {...props} /> : <>{props.children}</>;
}
function TeamWorkspace({
  agentBusy,
  cwd,
  selectFolder,
  children,
  gameActive,
  onGame,
  onTools,
  blocks,
}: WorkspaceProps) {
  const win = getCurrentWindow();
  const [openDesk, setOpenDesk] = useState(false);
  useEffect(() => {
    if (!gameActive) return;
    document.title = "AGE — Makria Labs";
    void getCurrentWindow().setTitle(document.title);
  }, [gameActive]);
  const [draft, setDraft] = useState<Brief>();
  const candidate = useMemo(() => blocks && latestBrief(blocks), [blocks]);
  const tagged =
    candidate && "tagged" in candidate ? candidate.tagged : undefined;
  const [parsed, setParsed] = useState<{ source: string; brief: Brief }>();
  useEffect(() => {
    setParsed(undefined);
    if (!tagged) return;
    let current = true;
    void invoke<string | null>("extract_age_plan", { text: tagged })
      .then((text) => {
        if (current && text?.trim())
          setParsed({ source: tagged, brief: authoredBrief(text) });
      })
      .catch(() => {
        /* Never fall back to copying the whole message. */
      });
    return () => {
      current = false;
    };
  }, [tagged]);
  const plan =
    candidate && "title" in candidate
      ? candidate
      : parsed && parsed.source === tagged
        ? parsed.brief
        : undefined;
  const [user, setUser] = useState(""),
    [projects, setProjects] = useState<Project[]>([]);
  const [project, setProject] = useState<Project>(),
    [desk, setDesk] = useState<Desk>();
  const [page, setPage] = useState<Page>("Overview"),
    [modal, setModal] = useState("");
  const [error, setError] = useState(""),
    [busy, setBusy] = useState(false),
    [query, setQuery] = useState("");
  const [task, setTask] = useState<Task>(),
    [doc, setDoc] = useState<Doc>(),
    [token, setToken] = useState("");
  const [run, setRun] = useState<Run>(),
    [events, setEvents] = useState<RecordItem[]>([]);
  const [lastSync, setLastSync] = useState<Date>();
  const generation = useRef(0);
  const prefix = "projects/" + project?.id + "/";
  const pending = desk?.docs.filter((d) => d.status === "proposed") ?? [];
  const open =
    desk?.tasks.filter((t) => !["done", "cancelled"].includes(t.status)) ?? [];
  const can = (right: string) =>
    desk?.permissions.some(
      (p) =>
        p === "project.admin" ||
        p === right ||
        p === right.split(":")[0] + ":*",
    );
  const repository = useGameRepository({
    project: project?.id,
    member: desk?.member,
    shared: desk?.game_repo,
    admin: !!can("project.admin"),
    profile: user,
    paused: !!agentBusy || !!modal || !gameActive || !!error,
    cwd,
    select: selectFolder,
    busy,
    update: async (slug) => {
      await mutate(
        prefix + "repository",
        { expected: desk?.game_repo ?? null, game_repo: slug },
        "PATCH",
      );
    },
  });
  function fail(e: unknown) {
    if (String(e) === "Sign in again.") {
      reset();
      setError("Session expired. Sign in again.");
    } else setError(String(e));
  }
  function reset() {
    generation.current++;
    setDesk(undefined);
    setProject(undefined);
    setUser("");
    setProjects([]);
    setModal("");
    setToken("");
    setEvents([]);
    setQuery("");
    setLastSync(undefined);
  }
  async function perform(fn: () => Promise<void>) {
    if (busy) return;
    setBusy(true);
    setError("");
    try {
      await fn();
    } catch (e) {
      fail(e);
    } finally {
      setBusy(false);
    }
  }
  function go(p: Page) {
    setQuery("");
    setPage(p);
    setModal("");
    setError("");
  }
  async function load(
    p: Project,
    select = false,
    destination: Page = "Overview",
  ) {
    const ticket = ++generation.current;
    const next = await api<Desk>("projects/" + p.id + "/desk");
    if (ticket !== generation.current) return;
    if (select) {
      setProject(p);
      go(destination);
    }
    setDesk(next);
    setLastSync(new Date());
  }
  async function catalog(prefer?: string, destination?: Page) {
    const list = await api<Project[]>("projects");
    setProjects(list);
    const choice = list.find((p) => p.id === prefer) ?? list[0];
    if (choice) await load(choice, true, destination);
  }
  useEffect(() => {
    if (!project || busy || modal) return;
    const timer = setInterval(() => {
      if (!document.hidden) void load(project).catch(fail);
    }, 15000);
    return () => clearInterval(timer);
  }, [project, busy, modal]);
  useEffect(() => {
    const toggle = (e: KeyboardEvent) => {
      if (!gameActive) return;
      if (
        (e.metaKey || e.ctrlKey) &&
        e.shiftKey &&
        e.key.toLowerCase() === "k"
      ) {
        e.preventDefault();
        e.stopImmediatePropagation();
        if (gameActive && !modal) setOpenDesk(!openDesk);
      } else if (openDesk && e.key === "Escape" && !busy) {
        if (modal) setModal("");
        else setOpenDesk(false);
        setError("");
      }
    };
    window.addEventListener("keydown", toggle, true);
    return () => window.removeEventListener("keydown", toggle, true);
  }, [gameActive, openDesk, busy, modal]);
  function develop() {
    setOpenDesk(false);
  }
  function show(name: string, t?: Task, d?: Doc) {
    setError("");
    setToken("");
    setDraft(undefined);
    setTask(t);
    setDoc(d);
    setModal(name);
  }
  function mutate(path: string, data: object, method = "POST") {
    return perform(async () => {
      await api(path, data, method);
      setModal("");
      if (project) await load(project);
    });
  }
  function submit(e: FormEvent<HTMLFormElement>) {
    e.preventDefault();
    const values = Object.fromEntries(new FormData(e.currentTarget)) as Record<
      string,
      string
    >;
    if (!user)
      return void perform(async () => {
        const alias = values.alias.trim();
        await api("login", { alias });
        setUser(alias);
        await catalog(undefined, page);
      });
    if (modal === "New project" || modal === "Join project")
      return void perform(async () => {
        const p =
          modal === "New project"
            ? await api<Project>("projects", values)
            : await api<{ project_id: string }>(
                "invitations/" + values.token.trim() + "/accept",
                {},
              );
        setModal("");
        await catalog("id" in p ? p.id : p.project_id);
      });
    if (modal === "Invite teammate")
      return void perform(async () => {
        const invite = await api<{ token: string }>(prefix + "invitations", {
          role_ids: [values.role],
        });
        setToken(invite.token);
      });
    if (modal === "Personal agent")
      return void mutate(prefix + "agents", {
        ...values,
        harness_preference: ["codex"],
      });
    if (modal === "New document")
      return void mutate(prefix + "artifacts", values);
    if (modal === "Revise document" && doc)
      return void mutate("artifacts/" + doc.id + "/versions", {
        ...values,
        base_version: doc.version,
      });
    if (modal === "Run history" && run)
      return void mutate("runs/" + run.id + "/answer", values);
    if (modal === "Add dependency" && task)
      return void mutate("tasks/" + task.id + "/dependencies", values);
    const { assignee, ...data } = values;
    const [kind, id] = (assignee || "").split(":");
    const assignment = id
      ? { ["assignee_" + kind + "_id"]: id }
      : task && assignee !== undefined
        ? { unassign: true }
        : {};
    void mutate(
      task ? "tasks/" + task.id : prefix + "tasks",
      { ...data, ...assignment },
      task ? "PATCH" : "POST",
    );
  }
  function who(id: string | null) {
    return (
      desk?.members.find((m) => m.id === id)?.name ??
      desk?.agents.find((a) => a.id === id)?.handle ??
      "Unassigned"
    );
  }
  function history(r: Run) {
    void perform(async () => {
      const rows = await api<RecordItem[]>("runs/" + r.id + "/events");
      setEvents(rows);
      setRun(r);
      show("Run history");
    });
  }
  const tasks = (rows: Task[]) =>
    rows.length ? (
      rows.map((t) => (
        <div key={t.id} className="mk-row">
          <button className="mk-item" onClick={() => show("Task details", t)}>
            <small>{t.key}</small>
            <strong>{t.title}</strong>
            <span>{who(t.assignee_agent_id || t.assignee_member_id)}</span>
            {t.dependencies.length > 0 && (
              <span>
                Requires{" "}
                {t.dependencies
                  .map((id) => desk?.tasks.find((x) => x.id === id)?.key)
                  .join(", ")}
              </span>
            )}
          </button>
          <Status value={t.status} />
          {can("agent.run.own") &&
            desk?.agents.some(
              (a) => a.id === t.assignee_agent_id && a.owner === desk.member,
            ) &&
            !["done", "cancelled"].includes(t.status) && (
              <button
                disabled={
                  busy ||
                  desk.runs.some(
                    (r) =>
                      r.task === t.id &&
                      ["queued", "running", "awaiting_input"].includes(
                        r.status,
                      ),
                  )
                }
                onClick={() => void mutate("tasks/" + t.id + "/runs", {})}
              >
                Queue run
              </button>
            )}
        </div>
      ))
    ) : (
      <Empty>No tasks here yet.</Empty>
    );
  const runs = desk?.runs.map((r) => (
    <button className="mk-row" key={r.id} onClick={() => history(r)}>
      <Bot />
      <div className="mk-item">
        <strong>{r.title}</strong>
        <span>@{r.agent}</span>
      </div>
      <Status value={r.status} />
      <ChevronRight />
    </button>
  ));
  const docs = (rows: Doc[]) =>
    rows.length ? (
      rows.map((d) => (
        <details key={d.id + "-" + d.version} className="mk-doc">
          <summary>
            <small>
              {d.key} · v{d.version || 0}
            </small>{" "}
            {d.title} <Status value={d.status} />
          </summary>
          <p>
            {label(d.kind)} · {d.author}
          </p>
          <pre>{d.body}</pre>
          <div className="mk-actions">
            {can("artifact.propose") && (
              <button onClick={() => show("Revise document", undefined, d)}>
                Revise
              </button>
            )}
            {d.status === "proposed" && can("artifact.approve:" + d.kind) && (
              <>
                {d.agentOwner !== desk?.member ? (
                  <button
                    className="mk-primary"
                    disabled={busy}
                    onClick={() =>
                      void mutate(
                        "artifacts/" +
                          d.id +
                          "/versions/" +
                          d.version +
                          "/approve",
                        {},
                      )
                    }
                  >
                    Approve
                  </button>
                ) : (
                  <span>Independent review required</span>
                )}
                <button
                  disabled={busy}
                  onClick={() =>
                    void mutate(
                      "artifacts/" +
                        d.id +
                        "/versions/" +
                        d.version +
                        "/reject",
                      {},
                    )
                  }
                >
                  Reject
                </button>
              </>
            )}
          </div>
        </details>
      ))
    ) : (
      <Empty>
        {page === "Knowledge"
          ? "No matching documents."
          : "No pending reviews."}
      </Empty>
    );
  const activity = (limit: number) =>
    desk?.activity.slice(0, limit).map((a) => (
      <div className="mk-row" key={a.id}>
        <span className="mk-dot" />
        <div className="mk-item">
          <strong>{label(a.kind)}</strong>
          <span>{a.detail || (a.actor ? who(a.actor) : "Studio")}</span>
        </div>
        <time>
          {new Date(a.at).toLocaleString(undefined, {
            month: "short",
            day: "numeric",
            hour: "2-digit",
            minute: "2-digit",
          })}
        </time>
      </div>
    ));
  const errorBox = error && (
    <div role="alert" className="mk-error">
      {error}
    </div>
  );
  const projectButtons = (
    <>
      <button className="mk-primary" onClick={() => show("New project")}>
        <Plus />
        New project
      </button>
      <button onClick={() => show("Join project")}>Join project</button>
    </>
  );
  const navigation = (
    <nav aria-label="Shared project" className="ag-project">
      <h4>Project</h4>
      {tabs.map(([name, Icon]) => (
        <button
          key={name}
          className="ag-item"
          aria-label={name}
          aria-current={openDesk && page === name ? "page" : undefined}
          onClick={() => {
            go(name);
            setOpenDesk(true);
          }}
        >
          <Icon />
          <b>{name}</b>
          {name === "Tasks" && !!open.length && <span>{open.length}</span>}
          {name === "Reviews" && !!pending.length && (
            <span>{pending.length}</span>
          )}
        </button>
      ))}
    </nav>
  );
  const panel = openDesk ? (
    <div className="mk-root mk-panel">
      <main className="mk-shell">
        {!user ? (
          <section className="mk-access">
            <form onSubmit={submit}>
              <img src="/age.svg" alt="" width="42" />
              <h2>Connect your team</h2>
              <p>Choose a local profile to work on your team’s games.</p>
              <label>
                Profile name
                <input
                  name="alias"
                  required
                  maxLength={100}
                  placeholder="Your alias"
                  autoFocus
                />
              </label>
              {errorBox}
              <button className="mk-primary" disabled={busy}>
                {busy ? "Connecting…" : "Enter studio"}
                <ChevronRight />
              </button>
              <button type="button" onClick={develop}>
                <Code />
                Back to agent
              </button>
              <small>Local development profile</small>
            </form>
          </section>
        ) : (
          <>
            <section className="mk-stage" key={page + project?.id}>
              <div className="mk-tools">
                <select
                  aria-label="Game project"
                  disabled={busy}
                  value={project?.id ?? ""}
                  onChange={(e) => {
                    const p = projects.find((x) => x.id === e.target.value);
                    if (p) void perform(() => load(p, true));
                  }}
                >
                  {!project && <option value="">Choose project</option>}
                  {projects.map((p) => (
                    <option key={p.id} value={p.id}>
                      {p.name}
                    </option>
                  ))}
                </select>

                <time>
                  {lastSync ? "Synced " + lastSync.toLocaleTimeString() : ""}
                </time>
                <button
                  disabled={busy}
                  title="Refresh"
                  aria-label="Refresh"
                  onClick={() =>
                    void perform(() => (project ? load(project) : catalog()))
                  }
                >
                  <RefreshCw />
                </button>
                <button aria-label="Close panel" onClick={develop}>
                  <X />
                </button>
              </div>
              {!modal && errorBox}
              {(!project || page === "Overview") && (
                <div className="mk-account">
                  {project && projectButtons}{" "}
                  <div className="mk-profile">
                    <b>{user}</b>
                    <button
                      disabled={busy}
                      onClick={() =>
                        void perform(async () => {
                          await api("logout", {});
                          reset();
                        })
                      }
                    >
                      Sign out
                    </button>
                  </div>
                </div>
              )}
              {!desk || !project ? (
                <>
                  <div className="mk-hero">
                    <small>AGE</small>
                    <h1>Start a shared game</h1>
                  </div>
                  <div className="mk-actions">{projectButtons}</div>
                </>
              ) : (
                <>
                  {page === "Overview" && (
                    <>
                      <div className="mk-hero">
                        <small>Game project</small>
                        <h1>{project.name}</h1>
                        {project.description && <p>{project.description}</p>}
                      </div>
                      {repository.panel}
                      <div className="mk-stats">
                        {(
                          [
                            ["Tasks", open.length, "Open tasks"],
                            ["Reviews", pending.length, "For review"],
                            ["Team & agents", desk.agents.length, "Agents"],
                          ] as const
                        ).map(([tab, count, text]) => (
                          <button key={tab} onClick={() => go(tab)}>
                            <strong>{count}</strong>
                            {text}
                            <ChevronRight />
                          </button>
                        ))}
                      </div>
                      <div className="mk-grid">
                        <div>
                          <h2>Active tasks</h2>
                          {tasks(open.slice(0, 5))}
                          <h2>Recent runs</h2>
                          {runs?.length ? (
                            runs.slice(0, 4)
                          ) : (
                            <Empty>
                              Assign a task to your agent to start a run.
                            </Empty>
                          )}
                        </div>
                        <div>
                          <h2>Review queue</h2>
                          {docs(pending.slice(0, 3))}
                          <h2>Studio activity</h2>
                          {activity(5)}
                        </div>
                      </div>
                    </>
                  )}
                  {page !== "Overview" && (
                    <div className="mk-heading">
                      <h1>{page}</h1>
                      {page === "Tasks" && can("task.create") && (
                        <button
                          className="mk-primary"
                          onClick={() => show("New task")}
                        >
                          <Plus />
                          New task
                        </button>
                      )}
                      {page === "Knowledge" && can("artifact.propose") && (
                        <button
                          className="mk-primary"
                          onClick={() => show("New document")}
                        >
                          <Plus />
                          New document
                        </button>
                      )}
                    </div>
                  )}
                  {page === "Tasks" && (
                    <>
                      <input
                        placeholder="Filter tasks"
                        aria-label="Filter tasks"
                        value={query}
                        onChange={(e) => setQuery(e.target.value)}
                      />
                      {tasks(
                        desk.tasks.filter((t) =>
                          (t.key + " " + t.title + " " + label(t.status))
                            .toLowerCase()
                            .includes(query.toLowerCase()),
                        ),
                      )}
                    </>
                  )}
                  {page === "Team & agents" && (
                    <>
                      <div className="mk-actions">
                        {can("agent.configure.own") && (
                          <button onClick={() => show("Personal agent")}>
                            <Plus />
                            Personal agent
                          </button>
                        )}
                        {can("member.invite") && (
                          <button onClick={() => show("Invite teammate")}>
                            Invite teammate
                          </button>
                        )}
                      </div>
                      <div className="mk-grid">
                        <div>
                          <h2>Members</h2>
                          {desk.members.map((m) => (
                            <div className="mk-row" key={m.id}>
                              <strong>{m.name}</strong>
                              {m.roles.join(", ")}
                            </div>
                          ))}
                        </div>
                        <div>
                          <h2>Personal agents</h2>
                          {desk.agents.length ? (
                            desk.agents.map((a) => (
                              <div key={a.id} className="mk-row">
                                <Bot />
                                <strong>@{a.handle}</strong>
                                {who(a.owner)}
                              </div>
                            ))
                          ) : (
                            <Empty>No agents yet.</Empty>
                          )}
                        </div>
                      </div>
                      <h2>Agent runs</h2>
                      {runs?.length ? runs : <Empty>No agent runs yet.</Empty>}
                    </>
                  )}
                  {page === "Knowledge" && (
                    <>
                      <input
                        aria-label="Search documents"
                        placeholder="Search by title, key or content"
                        value={query}
                        onChange={(e) => setQuery(e.target.value)}
                      />
                      {docs(
                        desk.docs.filter((d) =>
                          (d.title + " " + d.key + " " + d.body)
                            .toLowerCase()
                            .includes(query.toLowerCase()),
                        ),
                      )}
                    </>
                  )}
                  {page === "Reviews" && docs(pending)}
                  {page === "Activity" && activity(60)}
                </>
              )}
            </section>
          </>
        )}
      </main>
    </div>
  ) : null;
  return (
    <>
      <div className="mk-root mk-title">
        <header className="mk-bar">
          <img src="/age.svg" alt="" />
          <strong>AGE</strong>
          {gameActive ? (
            <button
              className="age-tab"
              title="Open project overview"
              disabled={!!modal}
              onClick={() => {
                go("Overview");
                setOpenDesk(true);
              }}
            >
              <span className="mk-project-name">
                {project?.name || "Local workspace"}
              </span>
              <ChevronRight />
            </button>
          ) : (
            <button className="age-tab" onClick={onGame}>
              <Folder />
              Back to workspace
            </button>
          )}
          <div className="mk-drag" data-tauri-drag-region="" />
          {gameActive && repository.auto && (
            <button
              className="age-tab"
              title={repository.auto}
              onClick={() => {
                go("Overview");
                setOpenDesk(true);
              }}
            >
              {repository.syncFailed ? "Sync paused" : "Auto-sync"}
            </button>
          )}
          {gameActive && repository.mismatch && (
            <button
              className="age-tab"
              disabled={!!modal}
              onClick={() => {
                go("Overview");
                setOpenDesk(true);
              }}
            >
              Check repository
            </button>
          )}
          {gameActive && !repository.mismatch && plan && can("task.create") && (
            <button
              aria-label="Plan to task"
              className="age-share"
              title={plan.title}
              onClick={() => {
                go("Tasks");
                show("New task");
                setDraft(plan);
                setOpenDesk(true);
              }}
            >
              <Plus />
              Plan to task
            </button>
          )}
          <button
            className="age-tab"
            aria-label="Developer tools"
            title="Developer tools"
            disabled={!!modal}
            aria-pressed={!gameActive}
            onClick={gameActive ? onTools : onGame}
          >
            <Code />
          </button>
          <button aria-label="Minimize" onClick={() => void win.minimize()}>
            <Minus />
          </button>
          <button
            aria-label="Toggle maximize"
            onClick={() => void win.toggleMaximize()}
          >
            <Square />
          </button>
          <button aria-label="Close" onClick={() => void win.close()}>
            <X />
          </button>
        </header>
      </div>
      <WorkspacePanels.Provider
        value={{
          navigation,
          panel,
          close: develop,
          revision: repository.revision,
        }}
      >
        <div className="contents" inert={!!modal}>
          {children}
        </div>
      </WorkspacePanels.Provider>
      {modal && (
        <div className="mk-root mk-overlay">
          <div className="mk-shell">
            <div className="mk-scrim">
              <form
                key={modal}
                className="mk-dialog"
                role="dialog"
                aria-label={modal}
                onSubmit={submit}
              >
                <div className="mk-heading">
                  <h2>{modal}</h2>
                  <button
                    type="button"
                    aria-label="Cancel"
                    disabled={busy}
                    onClick={() => {
                      setModal("");
                      setError("");
                    }}
                  >
                    <X />
                  </button>
                </div>
                {modal === "New project" && (
                  <>
                    <label>
                      Game title
                      <input name="name" required autoFocus />
                    </label>
                    <label>
                      Creative brief
                      <textarea name="description" />
                    </label>
                  </>
                )}
                {modal === "Join project" && (
                  <label>
                    Invitation token
                    <input required name="token" />
                  </label>
                )}
                {modal === "Personal agent" && (
                  <>
                    <label>
                      Agent handle
                      <input
                        name="handle"
                        required
                        pattern="[A-Za-z0-9_\-]+"
                        maxLength={64}
                      />
                    </label>
                    <label>
                      Instructions
                      <textarea name="instructions" />
                    </label>
                  </>
                )}
                {modal === "Invite teammate" &&
                  (token ? (
                    <label>
                      Single-use invitation
                      <input
                        readOnly
                        value={token}
                        onFocus={(e) => e.target.select()}
                      />
                    </label>
                  ) : (
                    <label>
                      Role
                      <select required name="role">
                        <option value="">Choose a role</option>
                        {desk?.roles.map((r) => (
                          <option value={r.id} key={r.id}>
                            {r.name}
                          </option>
                        ))}
                      </select>
                    </label>
                  ))}
                {(modal === "New task" || modal === "Task details") && (
                  <>
                    {draft && (
                      <p>
                        Review this plan before sharing it with {project?.name}.
                        Remove any private information.
                      </p>
                    )}
                    <label>
                      Title
                      <input
                        name="title"
                        required
                        defaultValue={task?.title ?? draft?.title}
                      />
                    </label>
                    <label>
                      Brief
                      <textarea
                        name="description"
                        defaultValue={task?.description ?? draft?.description}
                      />
                    </label>
                    <label>
                      Status
                      <select name="status" defaultValue={task?.status}>
                        {stages.map((s) => (
                          <option value={s} key={s}>
                            {label(s)}
                          </option>
                        ))}
                      </select>
                    </label>
                    <label>
                      Assign to
                      <select
                        name="assignee"
                        defaultValue={
                          task?.assignee_agent_id
                            ? "agent:" + task.assignee_agent_id
                            : task?.assignee_member_id
                              ? "member:" + task.assignee_member_id
                              : ""
                        }
                        disabled={!can("task.assign")}
                      >
                        <option value="">Unassigned</option>
                        {desk?.members.map((m) => (
                          <option value={"member:" + m.id} key={m.id}>
                            {m.name}
                          </option>
                        ))}
                        {desk?.agents.map((a) => (
                          <option value={"agent:" + a.id} key={a.id}>
                            @{a.handle}
                          </option>
                        ))}
                      </select>
                    </label>
                    {task && can("task.create") && (
                      <button
                        type="button"
                        onClick={() => show("Add dependency", task)}
                      >
                        Add dependency
                      </button>
                    )}
                  </>
                )}
                {modal === "Add dependency" && (
                  <label>
                    Requires
                    <select name="depends_on_task_id" required>
                      {desk?.tasks
                        .filter((t) => t.id !== task?.id)
                        .map((t) => (
                          <option value={t.id} key={t.id}>
                            {t.title}
                          </option>
                        ))}
                    </select>
                  </label>
                )}
                {modal === "New document" && (
                  <>
                    <label>
                      Title
                      <input required name="title" />
                    </label>
                    <label>
                      Key
                      <input name="key" required placeholder="DES-01" />
                    </label>
                    <label>
                      Type
                      <select name="artifact_type">
                        {[
                          "note",
                          "vision",
                          "character",
                          "world",
                          "mechanic",
                          "level",
                          "asset_spec",
                          "gdd_section",
                          "tdd_section",
                          "adr",
                        ].map((k) => (
                          <option key={k} value={k}>
                            {label(k)}
                          </option>
                        ))}
                      </select>
                    </label>
                  </>
                )}
                {(modal === "New document" || modal === "Revise document") && (
                  <>
                    <label>
                      Content
                      <textarea
                        name="content_md"
                        required
                        rows={6}
                        defaultValue={doc?.body}
                      />
                    </label>
                    <label>
                      Reason
                      <input name="rationale" />
                    </label>
                  </>
                )}
                {modal === "Run history" && run && (
                  <>
                    <strong>{run.title}</strong>
                    <Status value={run.status} />
                    <p>{run.summary}</p>
                    {run.owner === desk?.member && run.status === "queued" && (
                      <>
                        <p>
                          Run your oldest queued task in a configured terminal.
                        </p>
                        <pre>
                          target/debug/makria-runner --owner {run.owner}
                        </pre>
                      </>
                    )}
                    {run.status === "awaiting_input" &&
                      run.owner === desk?.member && (
                        <label>
                          {run.question}
                          <input name="answer" required />
                        </label>
                      )}
                    {events.map((e) => (
                      <div key={e.seq}>
                        <small>{label(e.event.kind)}</small>
                        <pre>
                          {e.event.text || e.event.summary || e.event.name}
                        </pre>
                      </div>
                    ))}
                  </>
                )}
                {errorBox}
                {!token &&
                  (modal !== "Run history" ||
                    (run?.status === "awaiting_input" &&
                      run.owner === desk?.member)) &&
                  (modal !== "Task details" || can("task.create")) && (
                    <button className="mk-primary" disabled={busy}>
                      {busy
                        ? "Saving…"
                        : modal === "Invite teammate"
                          ? "Create invitation"
                          : modal === "Join project"
                            ? "Join"
                            : "Save"}
                    </button>
                  )}
              </form>
            </div>
          </div>
        </div>
      )}
    </>
  );
}
