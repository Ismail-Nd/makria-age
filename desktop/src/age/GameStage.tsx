import { WorkspacePanels } from "./WorkspacePanels";
import { useContext, useEffect, useMemo, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { ask } from "@tauri-apps/plugin-dialog";
import {
  listProjectFiles,
  listExternalEditors,
  openInExternalEditor,
  type ExternalEditor,
  type ProjectFile,
} from "../platform/tauri/fs";
import {
  isLocalProject,
  type RecentProject,
} from "../features/projects/model/recents";
import type { SessionSummary } from "../features/sessions/data/sessionStore";
import { DocumentImage } from "../features/sessions/ui/DocumentImage";
import {
  ChevronLeft,
  ChevronRight,
  ChevronDown,
  Check,
  ExternalLink,
  FolderOpen,
  GitBranch,
  GitCompare,
  PanelLeft,
  Play,
  Plus,
  RefreshCw,
  Settings,
  Sparkles,
  X,
  Search,
  File,
  Maximize2,
  ImagePlus,
} from "../shared/ui/icons";
import { ChangeReview } from "./ChangeReview";
import { inventory, preferredEditor } from "./stageModel";
import "./stage.css";

type Props = {
  cwd: string;
  branch?: string;
  recent: RecentProject[];
  history: SessionSummary[];
  active?: { id: string; title: string; harness: string; busy?: boolean };
  busy: Set<string>;
  approvals: Set<string>;
  openFolder: () => void;
  selectFolder: (path: string) => void;
  newSession: () => void;
  selectSession: (id: string) => void;
  settings: () => void;
};
const IDE = "age.preferredEditor";
const basename = (path: string) => path.split(/[\\/]/).pop() || path;
function picture(cwd: string, file: ProjectFile) {
  return (
    <DocumentImage
      key={file.relative}
      root={cwd}
      relative={file.relative}
      path={file.path}
      alt={file.name}
      title={file.relative}
    />
  );
}

export function GameStage({
  cwd,
  branch,
  recent,
  history,
  active,
  busy,
  approvals,
  openFolder,
  selectFolder,
  newSession,
  selectSession,
  settings,
}: Props) {
  const workspace = useContext(WorkspacePanels);
  const panel = workspace?.panel;
  const local = isLocalProject(cwd);
  const [files, setFiles] = useState<ProjectFile[]>([]);
  const [sync, setSync] = useState(0);
  const [loading, setLoading] = useState(false);
  const [issue, setIssue] = useState("");
  const [selection, select] = useState("");
  const [manifest, choose] = useState("");
  const [query, search] = useState("");
  const [page, setPage] = useState(0);
  const [assets, setAssets] = useState(false);
  const [review, setReview] = useState(false);
  const [rail, setRail] = useState(() => window.innerWidth > 900);
  const [focus, setFocus] = useState(false);
  const [editors, setEditors] = useState<ExternalEditor[]>([]);
  const [preferred, setPreferred] = useState(() => localStorage.getItem(IDE));
  const editor = preferredEditor(editors, preferred);
  const [launching, setLaunching] = useState(false);
  const [message, notify] = useState("");
  const { manifests, scenes, images } = useMemo(
    () => inventory(files),
    [files],
  );
  const project =
    manifests.find((f) => f.relative === manifest) ?? manifests[0];
  const picked = selection
    ? files.find((f) => f.relative === selection)
    : undefined;
  const image = picked && images.includes(picked) ? picked : undefined;
  const results = useMemo(() => {
    const key = query.trim().toLowerCase();
    return key
      ? images.filter((f) => f.relative.toLowerCase().includes(key))
      : images;
  }, [query, images]);
  const pages = Math.max(1, Math.ceil(results.length / 6)),
    pos = Math.min(page, pages - 1);
  const current =
    active && !history.some((h) => h.id === active.id)
      ? [active, ...history]
      : history;
  useEffect(() => {
    let live = true;
    if (!local) return;
    setLoading(true);
    setIssue("");
    void listProjectFiles(cwd)
      .then(
        (rows) => {
          if (live) setFiles(rows);
        },
        () => {
          if (live) setIssue("Could not scan this folder.");
        },
      )
      .finally(() => {
        if (live) setLoading(false);
      });
    void listExternalEditors().then(
      (items) => {
        if (live) setEditors(items);
      },
      () => {
        if (live) notify("Could not detect IDEs.");
      },
    );
    return () => {
      live = false;
    };
  }, [cwd, sync, local, workspace?.revision]);
  useEffect(() => {
    if (panel) return;
    function escape(e: KeyboardEvent) {
      if (e.key === "Escape") {
        if (focus) setFocus(false);
        else if (review) setReview(false);
        else setAssets(false);
      }
    }
    window.addEventListener("keydown", escape);
    return () => window.removeEventListener("keydown", escape);
  }, [focus, review, panel]);
  async function play() {
    if (!project || launching) return;
    setLaunching(true);
    notify("");
    try {
      if (
        !(await ask(
          "Run " +
            project.relative +
            " from " +
            cwd +
            "? This launches the game in a separate window and runs its project code. Only run projects you trust.",
          {
            title: "Play game",
            kind: "warning",
            okLabel: "Play",
            cancelLabel: "Cancel",
          },
        ))
      )
        return;
      await invoke("play_game", { cwd, manifest: project.relative });
      notify("Launch requested for " + project.name);
    } catch (e) {
      notify(String(e));
    } finally {
      setLaunching(false);
    }
  }
  function openIDE() {
    if (!editor) {
      notify(
        "No supported IDE detected. Install an editor and refresh the project.",
      );
      return;
    }
    void openInExternalEditor(editor.id, cwd).catch((e) => notify(String(e)));
  }
  const activeState =
    active && approvals.has(active.id)
      ? "Needs input"
      : active?.busy
        ? "Working"
        : "Ready";
  const closeRail = () => {
    if (window.innerWidth <= 900) setRail(false);
  };
  return (
    <>
      {rail && (
        <aside className="ag ag-rail">
          <div className="ag-line">
            <strong>Workspace</strong>
            <button
              title="New session"
              aria-label="New session"
              onClick={() => {
                workspace?.close();
                newSession();
                closeRail();
              }}
            >
              <Plus />
            </button>
          </div>
          <div onClick={closeRail}>{workspace?.navigation}</div>
          <section>
            <h4>My agents</h4>
            {current
              .filter(
                (s) =>
                  !("archived" in s && s.archived) &&
                  !("sidebarHidden" in s && s.sidebarHidden),
              )
              .map((s) => (
                <button
                  className="ag-item"
                  key={s.id}
                  aria-pressed={s.id === active?.id}
                  onClick={() => {
                    workspace?.close();
                    if (s.id !== active?.id) selectSession(s.id);
                    closeRail();
                  }}
                >
                  <Sparkles />
                  <span>
                    <b>{s.title || "New session"}</b>
                    <small>
                      {s.harness} ·{" "}
                      {approvals.has(s.id)
                        ? "Needs input"
                        : busy.has(s.id)
                          ? "Working"
                          : "Idle"}
                    </small>
                  </span>
                </button>
              ))}
            {!current.length && (
              <button onClick={newSession}>
                <Plus />
                Start session
              </button>
            )}
          </section>
          <section>
            <h4>Scenes</h4>
            {!scenes.length && (
              <p>{loading ? "Scanning…" : "No scene files found"}</p>
            )}
            {scenes.map((f) => (
              <button
                key={f.relative}
                className="ag-item"
                aria-pressed={
                  !panel && assets && !review && selection === f.relative
                }
                title={f.relative}
                onClick={() => {
                  workspace?.close();
                  select(f.relative);
                  setAssets(true);
                  setReview(false);
                  closeRail();
                }}
              >
                <File />
                <b>{f.name}</b>
              </button>
            ))}
          </section>
          <button className="ag-settings" onClick={settings}>
            <Settings />
            Settings
          </button>
        </aside>
      )}
      <section
        className="ag ag-center"
        data-panel={!!panel || review || assets}
        data-wide={!panel && focus && assets && !review}
      >
        <div className="ag-line ag-bar">
          <button
            aria-label="Toggle sidebar"
            aria-pressed={rail}
            onClick={() => setRail(!rail)}
          >
            <PanelLeft />
          </button>
          <button
            aria-label="Open game folder"
            title="Open game folder"
            onClick={openFolder}
          >
            <FolderOpen />
          </button>
          <label className="ag-dropdown" title={cwd}>
            <b>{local ? basename(cwd) : "Open project"}</b>
            <ChevronDown />
            <select
              aria-label="Switch project folder"
              value={cwd}
              onChange={(e) =>
                e.target.value === "*"
                  ? openFolder()
                  : selectFolder(e.target.value)
              }
            >
              <option value={cwd}>{cwd}</option>
              {recent
                .filter((p) => p.path !== cwd && isLocalProject(p.path))
                .map((p) => (
                  <option key={p.path} value={p.path}>
                    {p.path}
                  </option>
                ))}
              <option value="*">Open folder…</option>
            </select>
          </label>
          <button
            title="Refresh project"
            aria-label="Refresh project"
            disabled={loading || !local}
            onClick={() => {
              setSync((s) => s + 1);
              notify("");
            }}
          >
            <RefreshCw />
          </button>
          <button
            aria-label="Assets"
            title="Browse assets"
            aria-pressed={!panel && assets && !review}
            onClick={() => {
              setFocus(false);
              workspace?.close();
              setAssets(!!panel || review || !assets);
              setReview(false);
            }}
          >
            <ImagePlus />
            Assets
          </button>
          <button
            className="ag-play"
            disabled={!project || launching}
            title={
              project
                ? "Launch " + project.relative
                : "Open a folder with project.godot or a .uproject"
            }
            onClick={play}
          >
            <Play />
            Play
          </button>
        </div>
        {(message || issue) && (
          <div className="ag-note" role="status">
            {message || issue}
            <button
              aria-label="Dismiss"
              onClick={() => {
                notify("");
                setIssue("");
              }}
            >
              <X />
            </button>
          </div>
        )}
        {panel ??
          (review ? (
            <ChangeReview cwd={cwd} onClose={() => setReview(false)} />
          ) : assets ? (
            <>
              <div className="ag-viewport">
                {image ? (
                  <div className="ag-image" key={sync}>
                    {picture(cwd, image)}
                  </div>
                ) : picked ? (
                  <div className="ag-info">
                    <File />
                    <strong>{picked.name}</strong>
                    <p>{picked.relative}</p>
                    <p>View this scene in its engine.</p>
                  </div>
                ) : (
                  <div className="ag-info">
                    <ImagePlus />
                    <strong>
                      {images.length ? "Select an image" : "No project images"}
                    </strong>
                    <button onClick={openFolder}>
                      <FolderOpen />
                      Open game folder
                    </button>
                  </div>
                )}
                <div className="ag-overlay">
                  <span>
                    {image ? "Image preview" : picked ? "Scene file" : "Assets"}
                  </span>
                  <button
                    title="Expand preview"
                    aria-label="Expand preview"
                    aria-pressed={focus}
                    onClick={() => setFocus(!focus)}
                  >
                    <Maximize2 />
                  </button>
                  <button
                    aria-label="Close assets"
                    onClick={() => {
                      setFocus(false);
                      setAssets(false);
                    }}
                  >
                    <X />
                  </button>
                </div>
                {image && <span className="ag-caption">{image.relative}</span>}
              </div>
              <div className="ag-assets">
                <div className="ag-line">
                  <strong>Assets</strong>
                  <span>{results.length}</span>
                  <label>
                    <Search />
                    <input
                      type="search"
                      aria-label="Filter images"
                      placeholder="Find images"
                      value={query}
                      onChange={(e) => {
                        search(e.target.value);
                        setPage(0);
                      }}
                    />
                  </label>
                  <button
                    aria-label="Previous assets"
                    disabled={!pos}
                    onClick={() => setPage(pos - 1)}
                  >
                    <ChevronLeft />
                  </button>
                  <button
                    aria-label="Next assets"
                    disabled={pos + 1 >= pages}
                    onClick={() => setPage(pos + 1)}
                  >
                    <ChevronRight />
                  </button>
                </div>
                <div className="ag-strip" key={sync}>
                  {results.slice(pos * 6, pos * 6 + 6).map((f) => (
                    <button
                      key={f.relative}
                      onClick={() => select(f.relative)}
                      aria-pressed={picked === f}
                      title={f.relative}
                    >
                      {picture(cwd, f)}
                      <b>{f.name}</b>
                    </button>
                  ))}
                  {!results.length && (
                    <p>
                      {loading
                        ? "Scanning project…"
                        : query
                          ? "No matching images"
                          : "Project images will appear here."}
                    </p>
                  )}
                </div>
              </div>
            </>
          ) : null)}
      </section>
      <div className="ag ag-agent">
        <Sparkles />
        <strong>{active?.harness || "Agent"}</strong>
        <span>{activeState}</span>
        <button
          aria-label="New agent session"
          title="New agent session"
          onClick={newSession}
        >
          <Plus />
        </button>
      </div>
      <div className="ag ag-controls">
        <button
          className="ag-primary"
          disabled={!local}
          aria-pressed={!panel && review}
          onClick={() => {
            setFocus(false);
            workspace?.close();
            setReview(!!panel || !review);
          }}
        >
          <GitCompare />
          {!panel && review
            ? assets
              ? "Return to preview"
              : "Close review"
            : "Review changes"}
        </button>
        <div className="ag-ide">
          <button
            disabled={!local}
            title={editor?.name || "Detect installed IDEs"}
            onClick={openIDE}
          >
            <ExternalLink />
            Open in IDE
          </button>
          <label className="ag-dropdown">
            <ChevronDown />
            <select
              aria-label="Preferred IDE"
              value={editor?.id ?? ""}
              onChange={(e) => {
                setPreferred(e.target.value);
                localStorage.setItem(IDE, e.target.value);
              }}
            >
              {!editors.length && <option value="">No IDE detected</option>}
              {editors.map((e) => (
                <option key={e.id} value={e.id}>
                  {e.name}
                </option>
              ))}
            </select>
          </label>
        </div>
      </div>
      <footer className="ag ag-status">
        <GitBranch />
        {branch || "No branch"}
        <span>{local ? "Local checkout" : "Choose a local project"}</span>
        {project ? (
          <label className="ag-dropdown">
            <Check />
            {project.name === "project.godot"
              ? "Godot"
              : "Unreal Engine"} · {project.relative}
            <ChevronDown />
            <select
              aria-label="Game manifest"
              value={project.relative}
              onChange={(e) => choose(e.target.value)}
            >
              {manifests.map((f) => (
                <option key={f.relative}>{f.relative}</option>
              ))}
            </select>
          </label>
        ) : (
          <span>No game manifest</span>
        )}
      </footer>
    </>
  );
}
