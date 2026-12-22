import { Modal } from "../../shared/ui/Modal";
import { PaneHeader } from "../../shared/ui/PaneHeader";
import {
  SearchableSelect,
  type SearchableSelectOption,
} from "../../shared/ui/SearchableSelect";
import { useGameRepository } from "../../age/useGameRepository";
import { WorkspacePanels } from "../../age/WorkspacePanels";
import {
  AgentFields,
  agentSettings,
  RunContextView,
  type AgentConfig,
  type RunContext,
} from "../../age/PersonalAgent";
import {
  Discussion,
  Inbox,
  type DependencyRequest,
  type Notice,
  type Remark,
} from "../../age/Coordination";
import {
  ChangeHistory,
  RunChanges,
  type RunChange,
} from "../../age/RunChanges";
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
import { openUrl } from "@tauri-apps/plugin-opener";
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
type Person = {
  id: string;
  name: string;
  roles: string[];
  role_ids: string[];
};
type Agent = { id: string; handle: string; owner: string; status: string };
type Task = {
  id: string;
  key: string;
  title: string;
  description: string;
  status: string;
  assignee_agent_id: string | null;
  assignee_member_id: string | null;
  dependencies: string[];
  documents: string[];
  blocked?: boolean;
  needs_person?: boolean;
  discussion_closed?: boolean;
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
  attempt: number;
  retried: boolean;
};
type Desk = {
  game_repo?: string | null;
  member: string;
  studio_url: string;
  permissions: string[];
  members: Person[];
  roles: { id: string; name: string }[];
  agents: Agent[];
  tasks: Task[];
  docs: Doc[];
  runs: Run[];
  changes?: RunChange[];
  requests?: DependencyRequest[];
  notices?: Notice[];
  activity: {
    id: number;
    kind: string;
    detail: string;
    actor: string;
    at: string;
  }[];
};
// Session tokens stay in the Rust bridge. React only learns who signed in.
type SignIn = { github: boolean; dev: boolean };
type Account = { id: string; name: string };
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
function label(value: string) {
  if (!value) return "Unversioned";
  return value[0].toUpperCase() + value.slice(1).replace(/[._]/g, " ");
}

function FormSelect({
  name,
  label,
  options,
  defaultValue,
  placeholder,
  disabled,
  requiredMessage,
}: {
  name: string;
  label: string;
  options: SearchableSelectOption[];
  defaultValue?: string;
  placeholder?: string;
  disabled?: boolean;
  requiredMessage?: string;
}) {
  const [value, setValue] = useState(
    options.find((option) => option.value === defaultValue)?.value ??
      (placeholder ? "" : (options[0]?.value ?? "")),
  );
  return (
    <div className="mk-field">
      <span>{label}</span>
      <SearchableSelect
        label={label}
        value={value}
        options={options}
        onChange={setValue}
        placeholder={placeholder}
        disabled={disabled}
      />
      <input
        type="hidden"
        name={name}
        value={value}
        disabled={disabled}
        data-required={requiredMessage}
      />
    </div>
  );
}

function api<T>(path: string, body?: object, method = body ? "POST" : "GET") {
  return invoke<T>("makria_request", { method, path, body: body ?? null });
}
function Status({ value }: { value: string }) {
  const tone = ["proposed", "queued", "in_review", "awaiting_input"].includes(
    value,
  )
    ? "warning"
    : ["done", "approved", "running"].includes(value)
      ? "success"
      : ["failed", "rejected"].includes(value)
        ? "error"
        : "neutral";
  return (
    <span className="age-badge" data-tone={tone}>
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
    [profile, setProfile] = useState(""),
    [signIn, setSignIn] = useState<SignIn>(),
    [waiting, setWaiting] = useState(false),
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
  const [person, setPerson] = useState<Person>();
  const [run, setRun] = useState<Run>(),
    [events, setEvents] = useState<RecordItem[]>([]),
    [context, setContext] = useState<RunContext>();
  const [agent, setAgent] = useState<AgentConfig>();
  const [rejected, setRejected] = useState<RunChange>();
  const [request, setRequest] = useState<DependencyRequest>(),
    [remarks, setRemarks] = useState<Remark[]>([]);
  const [lastSync, setLastSync] = useState<Date>();
  const form = useRef<HTMLFormElement>(null);
  useEffect(() => {
    // Modal initially focuses its close button. Prefer the first editable field.
    form.current
      ?.querySelector<HTMLElement>(
        'input:not([type="hidden"]), textarea, button[aria-haspopup]',
      )
      ?.focus();
  }, [modal, token]);
  const generation = useRef(0);
  const prefix = "projects/" + project?.id + "/";
  const pending = desk?.docs.filter((d) => d.status === "proposed") ?? [];
  const changes = desk?.changes?.filter((c) => c.status === "pending") ?? [];
  const decided = desk?.changes?.filter((c) => c.status !== "pending") ?? [];
  const reviews = pending.length + changes.length;
  const open =
    desk?.tasks.filter((t) => !["done", "cancelled"].includes(t.status)) ?? [];
  const runnerCommand = `target/debug/makria-runner --studio-url ${desk?.studio_url}`;
  const canRetry = (run: Run) => {
    const agent = desk?.agents.find((a) => a.handle === run.agent);
    const task = desk?.tasks.find((t) => t.id === run.task);
    return (
      agent?.status === "active" &&
      task?.assignee_agent_id === agent.id &&
      !task.blocked &&
      !["done", "cancelled"].includes(task.status)
    );
  };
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
    profile,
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
    setProfile("");
    setProjects([]);
    setModal("");
    setToken("");
    setEvents([]);
    setContext(undefined);
    setAgent(undefined);
    setRequest(undefined);
    setRejected(undefined);
    setRemarks([]);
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
    if (openDesk && !user && !signIn) void perform(findSignIn);
  }, [openDesk, user]);
  async function findSignIn() {
    setSignIn(await api<SignIn>("sign-in"));
  }
  async function enter(account: Account, key: string) {
    setUser(account.name);
    setProfile(key);
    await catalog(undefined, page);
  }
  function githubSignIn() {
    void perform(async () => {
      setWaiting(true);
      try {
        const account = await api<Account>("login/github", {});
        await enter(account, "github:" + account.id);
      } catch (e) {
        if (String(e) !== "Sign-in cancelled.") throw e;
      } finally {
        setWaiting(false);
      }
    });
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
      } else if (
        openDesk &&
        !modal &&
        !busy &&
        e.key === "Escape" &&
        !e.defaultPrevented &&
        !document.querySelector("[data-dialog-popover]")
      ) {
        setOpenDesk(false);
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
        await enter(await api<Account>("login", { alias }), alias);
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
    if (modal === "Member roles" && person)
      return void mutate(
        prefix + "members/" + person.id,
        {
          expected: person.role_ids,
          role_ids: new FormData(e.currentTarget).getAll("role_ids"),
        },
        "PATCH",
      );
    if (modal === "Invite teammate")
      return void perform(async () => {
        const invite = await api<{ token: string }>(prefix + "invitations", {
          role_ids: [values.role],
        });
        setToken(invite.token);
      });
    if (modal === "Personal agent")
      return void mutate(prefix + "agents", {
        handle: values.handle,
        ...agentSettings(new FormData(e.currentTarget)),
      });
    if (modal === "Agent settings" && agent)
      return void mutate(
        "agents/" + agent.id,
        {
          expected_version: agent.version,
          status: values.agent_status,
          ...agentSettings(new FormData(e.currentTarget)),
        },
        "PATCH",
      );
    if (modal === "Connect runner")
      return void perform(async () => {
        const { key } = await api<{ key: string }>(prefix + "runner-key", {});
        setToken(key);
      });
    if (modal === "Add document" && task)
      return void mutate("tasks/" + task.id + "/documents", values);
    if (modal === "New document")
      return void mutate(prefix + "artifacts", values);
    if (modal === "Revise document" && doc)
      return void mutate("artifacts/" + doc.id + "/versions", {
        ...values,
        base_version: doc.version,
      });
    if (modal === "Run history" && run)
      return void mutate("runs/" + run.id + "/answer", {
        ...values,
        question: run.question,
      });
    if (modal === "Add dependency" && task)
      return void mutate("tasks/" + task.id + "/dependencies", values);
    if (modal === "Accept request" && request)
      return void mutate("dependency-requests/" + request.id + "/accept", {
        ...(values.task_id && { task_id: values.task_id }),
      });
    if (modal === "Reject change" && rejected)
      return void mutate("runs/" + rejected.run_id + "/change/reject", {
        head_commit: rejected.head_commit,
        note: values.note,
      });
    if (modal === "Decline request" && request)
      return void mutate(
        "dependency-requests/" + request.id + "/decline",
        values,
      );
    if (modal === "Discussion" && task) {
      const written = e.currentTarget;
      return void perform(async () => {
        await api("tasks/" + task.id + "/comments", values);
        written.reset();
        setRemarks(await api<Remark[]>("tasks/" + task.id + "/comments"));
        if (project) await load(project);
      });
    }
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
      const [rows, source] = await Promise.all([
        api<RecordItem[]>("runs/" + r.id + "/events"),
        api<RunContext>("runs/" + r.id + "/context"),
      ]);
      setEvents(rows);
      setContext(source);
      setRun(r);
      show("Run history");
    });
  }
  function configure(id: string) {
    void perform(async () => {
      setAgent(await api<AgentConfig>("agents/" + id));
      show("Agent settings");
    });
  }
  function discuss(t: Task) {
    void perform(async () => {
      setRemarks(await api<Remark[]>("tasks/" + t.id + "/comments"));
      show("Discussion", t);
    });
  }
  const tasks = (rows: Task[]) =>
    rows.length ? (
      rows.map((t) => (
        <div key={t.id} className="mk-row">
          <div className="mk-item">
            <strong>{t.title}</strong>
            <span>
              {t.key} · {who(t.assignee_agent_id || t.assignee_member_id)}
              {t.dependencies.length > 0 && (
                <>
                  {" "}
                  · Requires{" "}
                  {t.dependencies
                    .map((id) => desk?.tasks.find((x) => x.id === id)?.key)
                    .join(", ")}
                </>
              )}
              {t.blocked && " · Blocked"}
              {desk?.requests
                ?.filter((r) => r.task === t.id)
                .map((r) => ` · Waiting for @${r.to} to accept “${r.title}”`)}
            </span>
          </div>
          <Status value={t.status} />
          {can("agent.run.own") &&
            desk?.agents.some(
              (a) =>
                a.id === t.assignee_agent_id &&
                a.owner === desk.member &&
                a.status === "active",
            ) &&
            !["done", "cancelled"].includes(t.status) && (
              <button
                className="age-button mk-queue"
                disabled={
                  busy ||
                  t.blocked ||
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
          <button
            className="age-icon-button mk-open"
            aria-label={`Task details: ${t.key} ${t.title}`}
            onClick={() => show("Task details", t)}
          >
            <ChevronRight />
          </button>
        </div>
      ))
    ) : (
      <Empty>No tasks here yet.</Empty>
    );
  const runs = desk?.runs.map((r) => (
    <div className="mk-row" key={r.id}>
      <Bot />
      <div className="mk-item">
        <strong>{r.title}</strong>
        <span>
          @{r.agent}
          {r.attempt > 1 && ` · Attempt ${r.attempt}`}
        </span>
      </div>
      <Status value={r.status} />
      <button
        className="age-icon-button mk-open"
        aria-label={`Run history: ${r.title} @${r.agent}`}
        onClick={() => history(r)}
      >
        <ChevronRight />
      </button>
    </div>
  ));
  const docs = (rows: Doc[]) =>
    rows.length ? (
      rows.map((d) => (
        <details key={d.id + "-" + d.version} className="mk-doc">
          <summary className="mk-row">
            <FileScript />
            <span className="mk-item">
              <strong>{d.title}</strong>
              <span>
                {d.key} · v{d.version || 0} · {label(d.kind)} · {d.author}
              </span>
            </span>
            <Status value={d.status} />
            <ChevronRight />
          </summary>
          <div className="mk-details">
            <pre>{d.body}</pre>
            <div className="mk-actions mk-end">
              {can("artifact.propose") && (
                <button
                  className="age-button"
                  onClick={() => show("Revise document", undefined, d)}
                >
                  Revise
                </button>
              )}
              {d.status === "proposed" && can("artifact.approve:" + d.kind) && (
                <>
                  {d.agentOwner !== desk?.member ? (
                    <button
                      className="age-button"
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
                    className="age-button"
                    data-variant="danger"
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
        <Clock />
        <div className="mk-item">
          <strong>{label(a.kind)}</strong>
          <span>{a.detail || (a.actor ? who(a.actor) : "Studio")}</span>
        </div>
        <time className="age-section-label">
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
      <button
        className="age-button"
        data-variant={project ? "ghost" : "primary"}
        onClick={() => show("New project")}
      >
        <Plus />
        New project
      </button>
      <button
        className="age-button"
        data-variant={project ? "ghost" : undefined}
        onClick={() => show("Join project")}
      >
        Join project
      </button>
    </>
  );
  const navigation = (
    <nav aria-label="Shared project" className="ag-project">
      <h4 className="age-section-label">Project</h4>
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
          {name === "Reviews" && !!reviews && <span>{reviews}</span>}
        </button>
      ))}
    </nav>
  );
  const panel = openDesk ? (
    <main className="mk-panel">
      {!user ? (
        <section className="mk-access">
          <form className="mk-form" onSubmit={submit}>
            <div className="mk-actions">
              <img src="/age.svg" alt="" width="24" />
              <h2 className="mk-title">Connect your team</h2>
            </div>
            <p>
              {waiting
                ? "Finish signing in with GitHub in your browser."
                : "Sign in to work on your team’s games."}
            </p>
            {signIn?.github && (
              <div className="mk-actions">
                <button
                  className="age-button"
                  data-size="form"
                  data-variant="primary"
                  type="button"
                  disabled={busy}
                  onClick={githubSignIn}
                >
                  {waiting ? "Waiting for GitHub…" : "Sign in with GitHub"}
                </button>
                {waiting && (
                  <button
                    className="age-button"
                    data-size="form"
                    type="button"
                    onClick={() => void api("logout", {}).catch(fail)}
                  >
                    Cancel
                  </button>
                )}
              </div>
            )}
            {signIn?.dev && !waiting && (
              <label className="mk-field">
                Profile name
                <input
                  className="age-field"
                  name="alias"
                  required
                  maxLength={100}
                  placeholder="Your alias"
                  autoFocus
                />
              </label>
            )}
            {signIn && !signIn.github && !signIn.dev && (
              <p>This Studio has no sign-in method configured.</p>
            )}
            {errorBox}
            <div className="mk-actions mk-end">
              <button
                className="age-button"
                data-size="form"
                data-variant="ghost"
                type="button"
                onClick={develop}
              >
                <Code />
                Back to agent
              </button>
              {signIn?.dev && !waiting && (
                <button
                  className="age-button"
                  data-size="form"
                  data-variant={signIn.github ? undefined : "primary"}
                  disabled={busy}
                >
                  {busy ? "Connecting…" : "Enter studio"}
                  <ChevronRight />
                </button>
              )}
              {!signIn && (
                <button
                  className="age-button"
                  data-size="form"
                  type="button"
                  disabled={busy}
                  onClick={() => void perform(findSignIn)}
                >
                  {busy ? "Connecting…" : "Try again"}
                </button>
              )}
            </div>
            {signIn?.dev && !waiting && (
              <small className="age-section-label">
                Local development profile
              </small>
            )}
          </form>
        </section>
      ) : (
        <>
          <PaneHeader className="mk-tools">
            <h2>{project ? page : "Overview"}</h2>
            <SearchableSelect
              label="Game project"
              variant="row"
              disabled={busy || !projects.length}
              placeholder={projects.length ? "Choose project" : "No projects"}
              value={project?.id ?? ""}
              options={projects.map((p) => ({ value: p.id, label: p.name }))}
              onChange={(value) => {
                const p = projects.find((x) => x.id === value);
                if (p) void perform(() => load(p, true));
              }}
            />
            <time
              className="age-section-label"
              title={lastSync?.toLocaleTimeString()}
            >
              {lastSync && (
                <>
                  Synced{" "}
                  {lastSync.toLocaleTimeString(undefined, {
                    hour: "2-digit",
                    minute: "2-digit",
                  })}
                </>
              )}
            </time>
            <button
              className="age-icon-button"
              disabled={busy}
              title="Refresh"
              aria-label="Refresh"
              onClick={() =>
                void perform(() => (project ? load(project) : catalog()))
              }
            >
              <RefreshCw />
            </button>
            <button
              className="age-icon-button"
              aria-label="Close panel"
              onClick={develop}
            >
              <X />
            </button>
          </PaneHeader>
          <section className="mk-stage" key={page + project?.id}>
            {!modal && errorBox}
            {(!project || page === "Overview") && (
              <div className="mk-intro">
                <div className="mk-item">
                  <h1 className="mk-title">
                    {project?.name ?? "Start a shared game"}
                  </h1>
                  {project?.description && <p>{project.description}</p>}
                </div>
                <div className="mk-account">
                  {project && projectButtons}
                  <div className="mk-profile">
                    <span className="age-section-label">{user}</span>
                    <button
                      className="age-button"
                      data-variant="ghost"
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
              </div>
            )}
            {!desk || !project ? (
              <div className="mk-actions">{projectButtons}</div>
            ) : (
              <>
                {page === "Overview" && (
                  <>
                    {repository.panel}
                    <div className="mk-stats">
                      {(
                        [
                          ["Tasks", open.length, "Open tasks"],
                          ["Reviews", reviews, "For review"],
                          ["Team & agents", desk.agents.length, "Agents"],
                        ] as const
                      ).map(([tab, count, text]) => (
                        <button
                          className="age-button"
                          key={tab}
                          onClick={() => go(tab)}
                        >
                          <strong>{count}</strong>
                          {text}
                          <ChevronRight />
                        </button>
                      ))}
                    </div>
                    <Inbox
                      requests={
                        desk.requests?.filter((r) => r.owner === desk.member) ??
                        []
                      }
                      questions={desk.runs.filter(
                        (r) =>
                          r.owner === desk.member &&
                          r.status === "awaiting_input",
                      )}
                      notices={desk.notices ?? []}
                      tasks={desk.tasks}
                      busy={busy}
                      canAccept={!!can("task.create")}
                      onAnswer={history}
                      onDiscuss={discuss}
                      onDecide={(r, accept) => {
                        show(accept ? "Accept request" : "Decline request");
                        setRequest(r);
                      }}
                      onDismiss={(n) =>
                        void mutate("notices/" + n.id + "/dismiss", {})
                      }
                    />
                    <div className="mk-grid">
                      <div className="mk-stack">
                        <h2 className="age-section-label">Active tasks</h2>
                        <div className="mk-list">{tasks(open.slice(0, 5))}</div>
                        <h2 className="age-section-label">Recent runs</h2>
                        <div className="mk-list">
                          {runs?.length ? (
                            runs.slice(0, 4)
                          ) : (
                            <Empty>
                              Assign a task to your agent to start a run.
                            </Empty>
                          )}
                        </div>
                      </div>
                      <div className="mk-stack">
                        <h2 className="age-section-label">Review queue</h2>
                        <div className="mk-list">
                          {docs(pending.slice(0, 3))}
                        </div>
                        <h2 className="age-section-label">Studio activity</h2>
                        <div className="mk-list">{activity(5)}</div>
                      </div>
                    </div>
                  </>
                )}
                {page === "Tasks" && (
                  <>
                    <div className="mk-filter">
                      <input
                        className="age-field"
                        placeholder="Filter tasks"
                        aria-label="Filter tasks"
                        value={query}
                        onChange={(e) => setQuery(e.target.value)}
                      />
                      {can("task.create") && (
                        <button
                          className="age-button"
                          data-variant="primary"
                          onClick={() => show("New task")}
                        >
                          <Plus />
                          New task
                        </button>
                      )}
                    </div>
                    <div className="mk-list">
                      {tasks(
                        desk.tasks.filter((t) =>
                          (t.key + " " + t.title + " " + label(t.status))
                            .toLowerCase()
                            .includes(query.toLowerCase()),
                        ),
                      )}
                    </div>
                  </>
                )}
                {page === "Team & agents" && (
                  <>
                    <div className="mk-actions mk-end">
                      {can("agent.configure.own") && (
                        <button
                          className="age-button"
                          onClick={() => show("Personal agent")}
                        >
                          <Plus />
                          Personal agent
                        </button>
                      )}
                      {(can("agent.run.own") || can("pr.merge")) && (
                        <button
                          className="age-button"
                          onClick={() => show("Connect runner")}
                        >
                          Connect runner
                        </button>
                      )}
                      {can("member.invite") && (
                        <button
                          className="age-button"
                          data-variant="primary"
                          onClick={() => show("Invite teammate")}
                        >
                          Invite teammate
                        </button>
                      )}
                    </div>
                    <div className="mk-grid">
                      <div className="mk-stack">
                        <h2 className="age-section-label">Members</h2>
                        <div className="mk-list">
                          {desk.members.map((m) => (
                            <div className="mk-row" key={m.id}>
                              <div className="mk-item">
                                <strong>{m.name}</strong>
                                <span>{m.roles.join(", ") || "No roles"}</span>
                              </div>
                              {can("project.admin") && (
                                <button
                                  className="age-button"
                                  data-variant="ghost"
                                  aria-label={"Change roles for " + m.name}
                                  onClick={() => {
                                    show("Member roles");
                                    setPerson(m);
                                  }}
                                >
                                  Roles
                                </button>
                              )}
                            </div>
                          ))}
                        </div>
                      </div>
                      <div className="mk-stack">
                        <h2 className="age-section-label">Personal agents</h2>
                        <div className="mk-list">
                          {desk.agents.length ? (
                            desk.agents.map((a) => (
                              <div key={a.id} className="mk-row">
                                <Bot />
                                <div className="mk-item">
                                  <strong>@{a.handle}</strong>
                                  <span>
                                    {who(a.owner)}
                                    {a.status !== "active" &&
                                      " · " + label(a.status)}
                                  </span>
                                </div>
                                {a.owner === desk.member &&
                                  can("agent.configure.own") && (
                                    <button
                                      className="age-button"
                                      data-variant="ghost"
                                      aria-label={"Settings for @" + a.handle}
                                      disabled={busy}
                                      onClick={() => configure(a.id)}
                                    >
                                      Settings
                                    </button>
                                  )}
                              </div>
                            ))
                          ) : (
                            <Empty>No agents yet.</Empty>
                          )}
                        </div>
                      </div>
                    </div>
                    <div className="mk-stack">
                      <h2 className="age-section-label">Agent runs</h2>
                      <div className="mk-list">
                        {runs?.length ? (
                          runs
                        ) : (
                          <Empty>No agent runs yet.</Empty>
                        )}
                      </div>
                    </div>
                  </>
                )}
                {page === "Knowledge" && (
                  <>
                    <div className="mk-filter">
                      <input
                        className="age-field"
                        aria-label="Search documents"
                        placeholder="Search by title, key or content"
                        value={query}
                        onChange={(e) => setQuery(e.target.value)}
                      />
                      {can("artifact.propose") && (
                        <button
                          className="age-button"
                          data-variant="primary"
                          onClick={() => show("New document")}
                        >
                          <Plus />
                          New document
                        </button>
                      )}
                    </div>
                    <div className="mk-list">
                      {docs(
                        desk.docs.filter((d) =>
                          (d.title + " " + d.key + " " + d.body)
                            .toLowerCase()
                            .includes(query.toLowerCase()),
                        ),
                      )}
                    </div>
                  </>
                )}
                {page === "Reviews" && (
                  <>
                    <div className="mk-list">
                      <RunChanges
                        changes={changes}
                        member={desk.member}
                        canReview={!!can("pr.merge")}
                        busy={busy}
                        loadChange={(run) => api(`runs/${run}/change`)}
                        onDecide={(change, decision) => {
                          if (decision === "approve")
                            return void mutate(
                              `runs/${change.run_id}/change/approve`,
                              { head_commit: change.head_commit },
                            );
                          show("Reject change");
                          setRejected(change);
                        }}
                      />
                      {(pending.length > 0 || !changes.length) && docs(pending)}
                    </div>
                    {decided.length > 0 && (
                      <div className="mk-stack">
                        <h2 className="age-section-label">Decided changes</h2>
                        <div className="mk-list">
                          <ChangeHistory
                            changes={decided}
                            member={desk.member}
                            canMerge={!!can("pr.merge")}
                            command={runnerCommand}
                            onOpen={(url) => void openUrl(url).catch(fail)}
                          />
                        </div>
                      </div>
                    )}
                  </>
                )}
                {page === "Activity" && (
                  <div className="mk-list">{activity(60)}</div>
                )}
              </>
            )}
          </section>
        </>
      )}
    </main>
  ) : null;
  function closeDialog() {
    if (busy) return;
    setModal("");
    setError("");
  }
  return (
    <>
      <div className="contents" inert={!!modal}>
        <header className="mk-bar">
          <img src="/age.svg" alt="" />
          <strong>AGE</strong>
          {gameActive ? (
            <button
              className="age-button"
              data-variant="ghost"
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
            <button
              className="age-button"
              data-variant="ghost"
              onClick={onGame}
            >
              <Folder />
              Back to workspace
            </button>
          )}
          <div className="mk-drag" data-tauri-drag-region="" />
          {gameActive && repository.auto && (
            <button
              className="age-button"
              data-variant="ghost"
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
              className="age-button"
              data-variant="ghost"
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
              className="age-button"
              data-variant="ghost"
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
            className="age-icon-button"
            aria-label="Developer tools"
            title="Developer tools"
            disabled={!!modal}
            aria-pressed={!gameActive}
            onClick={gameActive ? onTools : onGame}
          >
            <Code />
          </button>
          <button
            className="age-icon-button"
            aria-label="Minimize"
            onClick={() => void win.minimize()}
          >
            <Minus />
          </button>
          <button
            className="age-icon-button"
            aria-label="Toggle maximize"
            onClick={() => void win.toggleMaximize()}
          >
            <Square />
          </button>
          <button
            className="age-icon-button"
            aria-label="Close"
            onClick={() => void win.close()}
          >
            <X />
          </button>
        </header>
        <WorkspacePanels.Provider
          value={{
            navigation,
            panel,
            close: develop,
            revision: repository.revision,
          }}
        >
          {children}
        </WorkspacePanels.Provider>
      </div>
      {modal && (
        <Modal
          key={modal}
          title={modal}
          size={
            ["New document", "Run history", "Discussion"].includes(modal)
              ? "md"
              : "sm"
          }
          fitViewport
          onClose={closeDialog}
          hideClose={busy}
        >
          <form
            ref={form}
            className="mk-form"
            onSubmit={(event) => {
              // Hidden fields are excluded from native constraint validation.
              const missing =
                event.currentTarget.querySelector<HTMLInputElement>(
                  'input[data-required][value=""]',
                );
              if (missing?.dataset.required) {
                event.preventDefault();
                missing.parentElement?.querySelector("button")?.focus();
                setError(missing.dataset.required);
                return;
              }
              submit(event);
            }}
          >
            {modal === "New project" && (
              <>
                <label className="mk-field">
                  Game title
                  <input className="age-field" name="name" required />
                </label>
                <label className="mk-field">
                  Creative brief
                  <textarea className="age-field" name="description" />
                </label>
              </>
            )}
            {modal === "Join project" && (
              <label className="mk-field">
                Invitation token
                <input className="age-field" required name="token" />
              </label>
            )}
            {modal === "Personal agent" && (
              <>
                <label className="mk-field">
                  Agent handle
                  <input
                    className="age-field"
                    name="handle"
                    required
                    pattern="[A-Za-z0-9_\-]+"
                    maxLength={64}
                  />
                </label>
                <AgentFields />
              </>
            )}
            {modal === "Agent settings" && agent && (
              <>
                <strong>@{agent.handle}</strong>
                <AgentFields agent={agent} />
              </>
            )}
            {modal === "Connect runner" &&
              (token ? (
                <>
                  <label className="mk-field">
                    Runner key, shown once
                    <input
                      className="age-field"
                      readOnly
                      value={token}
                      onFocus={(e) => e.target.select()}
                    />
                  </label>
                  <p>
                    On the computer where your coding agent is signed in, run
                    this and paste the key when it waits for input.
                  </p>
                  <pre>
                    {"read -rs AGE_RUNNER_KEY && export AGE_RUNNER_KEY\n" +
                      runnerCommand}
                  </pre>
                </>
              ) : (
                <p>
                  Create a key that lets one computer run your queued tasks. A
                  new key replaces your previous one.
                </p>
              ))}
            {modal === "Accept request" && request && (
              <>
                <strong>{request.title}</strong>
                <p>{request.needs}</p>
                <FormSelect
                  name="task_id"
                  label="Provided by"
                  options={[
                    { value: "", label: `A new task for @${request.to}` },
                    ...(desk?.tasks
                      .filter(
                        (t) =>
                          t.id !== request.task && t.status !== "cancelled",
                      )
                      .map((t) => ({
                        value: t.id,
                        label: t.key + " " + t.title,
                      })) ?? []),
                  ]}
                />
              </>
            )}
            {modal === "Decline request" && request && (
              <>
                <strong>{request.title}</strong>
                <label className="mk-field">
                  Reason, shown in the task’s discussion
                  <textarea
                    className="age-field"
                    name="reason"
                    maxLength={2000}
                    required
                  />
                </label>
              </>
            )}
            {modal === "Reject change" && rejected && (
              <>
                <strong>{rejected.title}</strong>
                <label className="mk-field">
                  What should change? The agent reads this in its next run.
                  <textarea
                    className="age-field"
                    name="note"
                    maxLength={2000}
                    required
                  />
                </label>
              </>
            )}
            {modal === "Discussion" && task && (
              <>
                <strong>{task.key + " " + task.title}</strong>
                <Discussion remarks={remarks} />
                {task.discussion_closed && (
                  <p>Agents cannot write here until you reopen this.</p>
                )}
                {can("task.create") && (
                  <label className="mk-field">
                    Comment
                    <textarea
                      className="age-field"
                      name="body"
                      maxLength={2000}
                      required
                    />
                  </label>
                )}
              </>
            )}
            {modal === "Add document" && (
              <FormSelect
                name="artifact_id"
                label="Document"
                requiredMessage="Choose a document."
                options={Object.entries(
                  Object.fromEntries(
                    desk?.docs
                      .filter((d) => !task?.documents.includes(d.id))
                      .map((d) => [d.id, d.key + " " + d.title]) ?? [],
                  ),
                ).map(([value, label]) => ({ value, label }))}
              />
            )}
            {modal === "Member roles" && (
              <>
                <p>{person?.name}</p>
                {desk?.roles.map((r) => (
                  <label key={r.id} className="mk-actions">
                    <input
                      className="age-field mk-check"
                      type="checkbox"
                      name="role_ids"
                      value={r.id}
                      defaultChecked={person?.role_ids.includes(r.id)}
                    />{" "}
                    {r.name}
                  </label>
                ))}
              </>
            )}
            {modal === "Invite teammate" &&
              (token ? (
                <label className="mk-field">
                  Single-use invitation
                  <input
                    className="age-field"
                    readOnly
                    value={token}
                    onFocus={(e) => e.target.select()}
                  />
                </label>
              ) : (
                <FormSelect
                  name="role"
                  label="Role"
                  placeholder="Choose a role"
                  requiredMessage="Choose a role."
                  options={
                    desk?.roles.map((r) => ({ value: r.id, label: r.name })) ??
                    []
                  }
                />
              ))}
            {(modal === "New task" || modal === "Task details") && (
              <>
                {draft && (
                  <p>
                    Review this plan before sharing it with {project?.name}.
                    Remove any private information.
                  </p>
                )}
                <label className="mk-field">
                  Title
                  <input
                    className="age-field"
                    name="title"
                    required
                    defaultValue={task?.title ?? draft?.title}
                  />
                </label>
                <label className="mk-field">
                  Brief
                  <textarea
                    className="age-field"
                    name="description"
                    defaultValue={task?.description ?? draft?.description}
                  />
                </label>
                <div className="mk-pair">
                  <FormSelect
                    name="status"
                    label="Status"
                    defaultValue={task?.status}
                    options={stages.map((value) => ({
                      value,
                      label: label(value),
                    }))}
                  />
                  <FormSelect
                    name="assignee"
                    label="Assign to"
                    defaultValue={
                      task?.assignee_agent_id
                        ? "agent:" + task.assignee_agent_id
                        : task?.assignee_member_id
                          ? "member:" + task.assignee_member_id
                          : ""
                    }
                    disabled={!can("task.assign")}
                    options={[
                      { value: "", label: "Unassigned" },
                      ...(desk?.members.map((m) => ({
                        value: "member:" + m.id,
                        label: m.name,
                      })) ?? []),
                      ...(desk?.agents
                        .filter(
                          (a) =>
                            a.status === "active" ||
                            a.id === task?.assignee_agent_id,
                        )
                        .map((a) => ({
                          value: "agent:" + a.id,
                          label: "@" + a.handle,
                        })) ?? []),
                    ]}
                  />
                </div>
                {task && !!task.documents.length && (
                  <div className="mk-field">
                    <span>Documents for the agent</span>
                    <div className="mk-list">
                      {task.documents.map((d) => {
                        const title =
                          desk?.docs.find((x) => x.id === d)?.title ?? d;
                        return (
                          <div className="mk-row" key={d}>
                            <span className="mk-item">{title}</span>
                            {can("task.create") && (
                              <button
                                className="age-button"
                                data-variant="ghost"
                                type="button"
                                aria-label={"Remove " + title}
                                disabled={busy}
                                onClick={() =>
                                  void mutate(
                                    "tasks/" + task.id + "/documents/" + d,
                                    {},
                                    "DELETE",
                                  )
                                }
                              >
                                Remove
                              </button>
                            )}
                          </div>
                        );
                      })}
                    </div>
                  </div>
                )}
                {task && !!task.dependencies.length && (
                  <div className="mk-field">
                    <span>Waits for</span>
                    <div className="mk-list">
                      {task.dependencies.map((d) => {
                        const other = desk?.tasks.find((x) => x.id === d);
                        const title = other ? other.key + " " + other.title : d;
                        return (
                          <div className="mk-row" key={d}>
                            <span className="mk-item">{title}</span>
                            {other && <Status value={other.status} />}
                            {can("task.create") && (
                              <button
                                className="age-button"
                                data-variant="ghost"
                                type="button"
                                aria-label={"Remove " + title}
                                disabled={busy}
                                onClick={() =>
                                  void mutate(
                                    "tasks/" + task.id + "/dependencies/" + d,
                                    {},
                                    "DELETE",
                                  )
                                }
                              >
                                Remove
                              </button>
                            )}
                          </div>
                        );
                      })}
                    </div>
                  </div>
                )}
                {desk?.requests
                  ?.filter(
                    (r) =>
                      r.task === task?.id &&
                      r.owner !== desk.member &&
                      (r.asker === desk.member || can("project.admin")),
                  )
                  .map((r) => (
                    <div className="mk-row" key={r.id}>
                      <span className="mk-item">
                        {`Asked @${r.to} for “${r.title}”`}
                      </span>
                      <button
                        className="age-button"
                        data-variant="ghost"
                        type="button"
                        aria-label={"Withdraw " + r.title}
                        disabled={busy}
                        onClick={() =>
                          void mutate(
                            "dependency-requests/" + r.id + "/decline",
                            {
                              reason: "Withdrawn",
                            },
                          )
                        }
                      >
                        Withdraw
                      </button>
                    </div>
                  ))}
              </>
            )}
            {modal === "Add dependency" && (
              <FormSelect
                name="depends_on_task_id"
                label="Requires"
                requiredMessage="Choose a task to depend on."
                options={
                  desk?.tasks
                    .filter((t) => t.id !== task?.id)
                    .map((t) => ({ value: t.id, label: t.title })) ?? []
                }
              />
            )}
            {modal === "New document" && (
              <>
                <label className="mk-field">
                  Title
                  <input className="age-field" required name="title" />
                </label>
                <label className="mk-field">
                  Key
                  <input
                    className="age-field"
                    name="key"
                    required
                    placeholder="DES-01"
                  />
                </label>
                <FormSelect
                  name="artifact_type"
                  label="Type"
                  options={[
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
                  ].map((value) => ({ value, label: label(value) }))}
                />
              </>
            )}
            {(modal === "New document" || modal === "Revise document") && (
              <>
                <label className="mk-field">
                  Content
                  <textarea
                    className="age-field"
                    name="content_md"
                    required
                    rows={6}
                    defaultValue={doc?.body}
                  />
                </label>
                <label className="mk-field">
                  Reason
                  <input className="age-field" name="rationale" />
                </label>
              </>
            )}
            {modal === "Run history" && run && (
              <>
                <div className="mk-actions">
                  <strong className="mk-item">{run.title}</strong>
                  <Status value={run.status} />
                </div>
                <p>{run.summary}</p>
                {run.owner === desk?.member && run.status === "queued" && (
                  <>
                    <p>Run your oldest queued task in a configured terminal.</p>
                    <pre>{runnerCommand}</pre>
                  </>
                )}
                {run.status === "awaiting_input" &&
                  run.owner === desk?.member && (
                    <label className="mk-field">
                      {run.question}
                      <input className="age-field" name="answer" required />
                    </label>
                  )}
                {context && <RunContextView context={context} />}
                {events.map((e) => (
                  <div key={e.seq}>
                    <small className="age-section-label">
                      {label(e.event.kind)}
                    </small>
                    <pre>{e.event.text || e.event.summary || e.event.name}</pre>
                  </div>
                ))}
              </>
            )}
            {errorBox}
            <footer className="mk-actions mk-end">
              {modal === "Task details" && task && (
                <button
                  className="age-button"
                  data-size="form"
                  type="button"
                  disabled={busy}
                  onClick={() => discuss(task)}
                >
                  Discussion
                </button>
              )}
              {modal === "Discussion" && task && can("task.create") && (
                <button
                  className="age-button"
                  data-size="form"
                  type="button"
                  disabled={busy}
                  onClick={() =>
                    // Stays open, so a comment that is being written is not lost.
                    void perform(async () => {
                      const closed = !task.discussion_closed;
                      const path = "tasks/" + task.id + "/discussion";
                      await api(path, { closed }, "PATCH");
                      setTask({ ...task, discussion_closed: closed });
                      if (project) await load(project);
                    })
                  }
                >
                  {task.discussion_closed
                    ? "Reopen for agents"
                    : "Close for agents"}
                </button>
              )}
              {modal === "Run history" &&
                run &&
                ["failed", "cancelled"].includes(run.status) &&
                !run.retried &&
                run.owner === desk?.member &&
                canRetry(run) &&
                can("agent.run.own") && (
                  <button
                    className="age-button"
                    data-size="form"
                    type="button"
                    disabled={busy}
                    onClick={() => void mutate("runs/" + run.id + "/retry", {})}
                  >
                    Retry
                  </button>
                )}
              {modal === "Task details" && task && can("task.create") && (
                <button
                  className="age-button"
                  data-size="form"
                  type="button"
                  disabled={busy}
                  onClick={() => show("Add document", task)}
                >
                  Add document
                </button>
              )}
              {modal === "Run history" &&
                run &&
                ["queued", "running", "awaiting_input"].includes(run.status) &&
                (run.owner === desk?.member || can("project.admin")) && (
                  <button
                    className="age-button"
                    data-size="form"
                    data-variant="danger"
                    type="button"
                    disabled={busy}
                    onClick={() =>
                      void mutate("runs/" + run.id + "/cancel", {})
                    }
                  >
                    Cancel run
                  </button>
                )}
              {modal === "Task details" && task && can("task.create") && (
                <button
                  className="age-button"
                  data-size="form"
                  type="button"
                  disabled={busy}
                  onClick={() => show("Add dependency", task)}
                >
                  Add dependency
                </button>
              )}
              {!token &&
                (modal !== "Run history" ||
                  (run?.status === "awaiting_input" &&
                    run.owner === desk?.member)) &&
                (!["Task details", "Discussion"].includes(modal) ||
                  can("task.create")) && (
                  <button
                    className="age-button"
                    data-variant="primary"
                    data-size="form"
                    disabled={busy}
                  >
                    {busy
                      ? "Saving…"
                      : modal === "Connect runner"
                        ? "Create key"
                        : modal === "Invite teammate"
                          ? "Create invitation"
                          : modal === "Join project"
                            ? "Join"
                            : ({
                                Discussion: "Send",
                                "Accept request": "Accept",
                                "Decline request": "Decline",
                                "Reject change": "Reject",
                              }[modal] ?? "Save")}
                  </button>
                )}
            </footer>
          </form>
        </Modal>
      )}
    </>
  );
}
