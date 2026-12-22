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
import {
  HARNESS_TITLE,
  type HarnessId,
} from "../features/sessions/model/session";
import { HarnessIcon } from "../features/sessions/ui/HarnessIcon";
import { prettyParent } from "../shared/lib/paths";
import { SearchableSelect } from "../shared/ui/SearchableSelect";
import { ChangeReview } from "./ChangeReview";
import { GamePlay } from "./GamePlay";
import {
  engineName,
  inventory,
  isWebGame,
  preferredEditor,
} from "./stageModel";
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
  /** Send a message to the active session, for Build view requests. */
  ask?: (text: string) => boolean | Promise<boolean>;
};
const IDE = "age.preferredEditor";
const OPEN_FOLDER = "*";
const STATE = { input: "Needs input", working: "Working", idle: "Idle" };
const basename = (path: string) => path.split(/[\\/]/).pop() || path;
// The name leads so it survives truncation; the parent tells recents apart.
const folderLabel = (path: string) =>
  basename(path) + " — " + prettyParent(path);
const harnessName = (id: string) =>
  id in HARNESS_TITLE ? HARNESS_TITLE[id as HarnessId] : id || "Agent";
function Harness({ id }: { id: string }) {
  return id in HARNESS_TITLE ? (
    <HarnessIcon harness={id as HarnessId} className="ag-mark" />
  ) : (
    <Sparkles className="ag-mark" />
  );
}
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
  ask: askAgent,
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
  /** The browser game on screen, as its folder and manifest. */
  const [playing, setPlaying] = useState<{ cwd: string; manifest: string }>();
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
        else if (playing) setPlaying(undefined);
        else setAssets(false);
      }
    }
    window.addEventListener("keydown", escape);
    return () => window.removeEventListener("keydown", escape);
  }, [focus, review, playing, panel]);
  async function play() {
    if (!project || launching) return;
    if (isWebGame(project)) {
      workspace?.close();
      setReview(false);
      setPlaying({ cwd, manifest: project.relative });
      return;
    }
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
  const game = playing?.cwd === cwd ? playing : undefined;
  const showing = !!panel || review || !!game || assets;
  const reviewing = !panel && review;
  const activeState = active
    ? approvals.has(active.id)
      ? "input"
      : active.busy || busy.has(active.id)
        ? "working"
        : "idle"
    : "idle";
  const folders = [
    ...(local ? [{ value: cwd, label: folderLabel(cwd), keywords: cwd }] : []),
    ...recent
      .filter((p) => p.path !== cwd && isLocalProject(p.path))
      .map((p) => ({
        value: p.path,
        label: folderLabel(p.path),
        keywords: p.path,
      })),
    { value: OPEN_FOLDER, label: "Open folder…" },
  ];
  const closeRail = () => {
    if (window.innerWidth <= 900) setRail(false);
  };
  return (
    <>
      {rail && (
        <aside className="ag ag-rail" data-panel={showing}>
          <div className="ag-head">
            <strong>Workspace</strong>
            <button
              className="age-icon-button"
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
          <div className="ag-nav" onClick={closeRail}>
            {workspace?.navigation}
          </div>
          <section className="ag-section">
            <h4>My agents</h4>
            {current
              .filter(
                (s) =>
                  !("archived" in s && s.archived) &&
                  !("sidebarHidden" in s && s.sidebarHidden),
              )
              .map((s) => {
                const state = approvals.has(s.id)
                  ? "input"
                  : busy.has(s.id)
                    ? "working"
                    : "idle";
                return (
                  <button
                    className="ag-item ag-session"
                    key={s.id}
                    aria-pressed={s.id === active?.id}
                    onClick={() => {
                      workspace?.close();
                      if (s.id !== active?.id) selectSession(s.id);
                      closeRail();
                    }}
                  >
                    <Harness id={s.harness} />
                    <span>
                      <b>{s.title || "New session"}</b>
                      <small>
                        {harnessName(s.harness)} ·{" "}
                        <em data-state={state}>{STATE[state]}</em>
                      </small>
                    </span>
                  </button>
                );
              })}
            {!current.length && (
              <button className="ag-item" onClick={newSession}>
                <Plus />
                <b>Start session</b>
              </button>
            )}
          </section>
          <section className="ag-section">
            <h4>Scenes</h4>
            {!scenes.length && (
              <p>{loading ? "Scanning…" : "No scene files found"}</p>
            )}
            {scenes.map((f) => (
              <button
                key={f.relative}
                className="ag-item"
                aria-pressed={
                  !panel &&
                  !game &&
                  assets &&
                  !review &&
                  selection === f.relative
                }
                title={f.relative}
                onClick={() => {
                  workspace?.close();
                  select(f.relative);
                  setAssets(true);
                  setReview(false);
                  setPlaying(undefined);
                  closeRail();
                }}
              >
                <File />
                <b>{f.name}</b>
              </button>
            ))}
          </section>
          <button className="ag-item ag-settings" onClick={settings}>
            <Settings />
            <b>Settings</b>
          </button>
        </aside>
      )}
      <header className="ag ag-bar">
        <button
          className="age-icon-button"
          aria-label="Toggle sidebar"
          title="Toggle sidebar"
          aria-pressed={rail}
          onClick={() => setRail(!rail)}
        >
          <PanelLeft />
        </button>
        <button
          className="age-icon-button"
          aria-label="Open game folder"
          title="Open game folder"
          onClick={openFolder}
        >
          <FolderOpen />
        </button>
        <div className="ag-folder" title={cwd}>
          <SearchableSelect
            label="Switch project folder"
            variant="row"
            value={local ? cwd : ""}
            placeholder="Open project"
            searchPlaceholder="Search folders…"
            searchable={folders.length > 8}
            options={folders}
            onChange={(path) =>
              path === OPEN_FOLDER ? openFolder() : selectFolder(path)
            }
          />
        </div>
        <button
          className="age-icon-button"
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
        <span className="ag-gap" />
        <button
          className="age-button"
          data-variant="ghost"
          aria-label="Assets"
          title="Browse assets"
          aria-pressed={!panel && assets && !review && !game}
          onClick={() => {
            setFocus(false);
            workspace?.close();
            setAssets(!!panel || review || !!game || !assets);
            setReview(false);
            setPlaying(undefined);
          }}
        >
          <ImagePlus />
          <span className="ag-label">Assets</span>
        </button>
        <button
          className="age-button ag-play"
          disabled={!project || launching}
          aria-pressed={!panel && !review && !!game}
          title={
            project
              ? "Launch " + project.relative
              : "Open a folder with age.game.json, project.godot or a .uproject"
          }
          onClick={play}
        >
          <Play />
          <span className="ag-label">Play</span>
        </button>
        <button
          className="age-button"
          title="Review changes"
          disabled={!local}
          aria-pressed={reviewing}
          onClick={() => {
            setFocus(false);
            workspace?.close();
            setReview(!!panel || !review);
          }}
        >
          <GitCompare />
          <span className="ag-label">Review changes</span>
        </button>
        <div className="ag-ide">
          <button
            className="age-button"
            data-variant="ghost"
            disabled={!local}
            title={editor ? "Open in " + editor.name : "Detect installed IDEs"}
            onClick={openIDE}
          >
            <ExternalLink />
            <span className="ag-label">Open in IDE</span>
          </button>
          <SearchableSelect
            label="Preferred IDE"
            variant="row"
            align="end"
            searchable={false}
            value={editor?.id ?? ""}
            placeholder="No IDE detected"
            emptyLabel="No IDE detected"
            options={editors.map((e) => ({ value: e.id, label: e.name }))}
            onChange={(id) => {
              setPreferred(id);
              localStorage.setItem(IDE, id);
            }}
          />
        </div>
      </header>
      {(message || issue) && (
        <div className="ag ag-note" role="status">
          <span>{message || issue}</span>
          <button
            className="age-icon-button"
            aria-label="Dismiss"
            title="Dismiss"
            onClick={() => {
              notify("");
              setIssue("");
            }}
          >
            <X />
          </button>
        </div>
      )}
      <section
        className="ag ag-center"
        data-panel={showing}
        data-wide={!panel && focus && (!!game || assets) && !review}
      >
        {panel ??
          (review ? (
            <ChangeReview cwd={cwd} onClose={() => setReview(false)} />
          ) : game ? (
            <GamePlay
              key={game.manifest}
              cwd={cwd}
              manifest={game.manifest}
              agent={active && harnessName(active.harness)}
              ask={active && askAgent}
              expanded={focus}
              onExpand={() => setFocus(!focus)}
              onClose={() => {
                setFocus(false);
                setPlaying(undefined);
              }}
            />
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
                    <button className="age-button" onClick={openFolder}>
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
                    className="age-icon-button"
                    title="Expand preview"
                    aria-label="Expand preview"
                    aria-pressed={focus}
                    onClick={() => setFocus(!focus)}
                  >
                    <Maximize2 />
                  </button>
                  <button
                    className="age-icon-button"
                    title="Close assets"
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
                <div className="ag-head">
                  <strong>Assets</strong>
                  <span className="age-badge">{results.length}</span>
                  <label className="ag-search">
                    <Search />
                    <input
                      className="age-field"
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
                    className="age-icon-button"
                    aria-label="Previous assets"
                    title="Previous assets"
                    disabled={!pos}
                    onClick={() => setPage(pos - 1)}
                  >
                    <ChevronLeft />
                  </button>
                  <button
                    className="age-icon-button"
                    aria-label="Next assets"
                    title="Next assets"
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
        <Harness id={active?.harness ?? ""} />
        <strong>{active ? harnessName(active.harness) : "Agent"}</strong>
        <em data-state={activeState}>{STATE[activeState]}</em>
        <button
          className="age-icon-button"
          aria-label="New agent session"
          title="New agent session"
          onClick={newSession}
        >
          <Plus />
        </button>
      </div>
      <footer className="ag ag-status">
        <GitBranch />
        <span>{branch || "No branch"}</span>
        <span>{local ? "Local checkout" : "Choose a local project"}</span>
        {project ? (
          <SearchableSelect
            label="Game manifest"
            variant="row"
            align="end"
            searchable={false}
            value={project.relative}
            options={manifests.map((f) => ({
              value: f.relative,
              label: engineName(f) + " · " + f.relative,
            }))}
            onChange={choose}
          />
        ) : (
          <span>No game manifest</span>
        )}
      </footer>
    </>
  );
}
