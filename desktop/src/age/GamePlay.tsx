import { useCallback, useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";
import {
  ArrowUp,
  ChevronRight,
  ExternalLink,
  Maximize2,
  RotateCcw,
  Wrench,
  X,
} from "../shared/ui/icons";
import {
  buildPrompt,
  readBuildEvent,
  type Pose,
  type Selection,
} from "./buildView";

const POLL_MS = 1000;
/** Loads the game with AGE's Build view script. See web_game.rs. */
const FRAMED = "?age";

/** A browser game running inside AGE. It restarts itself when its files change. */
export function GamePlay({
  cwd,
  manifest,
  agent,
  ask,
  expanded,
  onExpand,
  onClose,
}: {
  cwd: string;
  manifest: string;
  /** Who receives Build view requests. */
  agent?: string;
  /** Send a message to that agent. Resolves false when it was not accepted. */
  ask?: (text: string) => boolean | Promise<boolean>;
  expanded: boolean;
  onExpand: () => void;
  onClose: () => void;
}) {
  const frame = useRef<HTMLIFrameElement>(null);
  const [game, setGame] = useState<{ name: string; url: string }>();
  const [issue, setIssue] = useState("");
  const [run, setRun] = useState(0);
  const [building, setBuilding] = useState(false);
  const [selected, setSelected] = useState<Selection | null>(null);
  const [wish, setWish] = useState("");
  const [sending, setSending] = useState(false);
  const [note, setNote] = useState("");
  // Kept across restarts, so the view returns to the same place and object.
  const view = useRef<{
    on: boolean;
    pose?: Pose;
    selected: Selection | null;
  }>({ on: false, selected: null });

  const post = useCallback(
    (action: string, data: object = {}) =>
      frame.current?.contentWindow?.postMessage(
        { type: "age:build", action, ...data },
        "*",
      ),
    [],
  );
  const enter = useCallback(
    (focus: boolean) =>
      post("enter", {
        focus,
        pose: view.current.pose,
        selected: view.current.selected,
      }),
    [post],
  );

  useEffect(() => {
    let live = true;
    const args = { cwd, manifest };
    const open = () =>
      invoke<{ name: string; url: string }>("web_game_open", args).then(
        (next) => {
          if (!live) return;
          setGame(next);
          setIssue("");
        },
        (e) => {
          if (live) setIssue(String(e));
        },
      );
    let shown: string | undefined;
    let pending: string | undefined;
    let checking = false;
    const check = async () => {
      if (checking || document.hidden) return;
      checking = true;
      try {
        const now = await invoke<string>("web_game_revision", args);
        if (!live) return;
        shown ??= now;
        // Wait for a quiet second, so half-finished edits do not run.
        if (now !== shown && now === pending) {
          shown = now;
          await open();
          if (live) {
            setRun((n) => n + 1);
            setNote("");
          }
        }
        pending = now;
      } catch {
        // The manifest can be missing for a moment while an agent rewrites it.
      } finally {
        checking = false;
      }
    };
    void open();
    void check();
    const timer = window.setInterval(() => void check(), POLL_MS);
    return () => {
      live = false;
      window.clearInterval(timer);
    };
  }, [cwd, manifest]);

  useEffect(() => {
    const receive = (event: MessageEvent) => {
      const source = frame.current?.contentWindow;
      if (!source || event.source !== source || !view.current.on) return;
      const message = readBuildEvent(event.data);
      if (message?.event === "pose") view.current.pose = message.pose;
      else if (message?.event === "selected") {
        view.current.selected = message.selected;
        setSelected(message.selected);
      } else if (message?.event === "ready") setIssue("");
      else if (message?.event === "unavailable") {
        view.current.on = false;
        setBuilding(false);
        setIssue(
          "Build view needs a three.js game that sets window.AGE_GAME. Ask your agent to add it.",
        );
      }
    };
    window.addEventListener("message", receive);
    return () => window.removeEventListener("message", receive);
  }, []);

  function toggleBuild() {
    const on = !building;
    view.current = { on, selected: null };
    setBuilding(on);
    setSelected(null);
    setNote("");
    setIssue("");
    if (on) enter(true);
    else post("leave");
    frame.current?.focus();
  }

  async function submit() {
    if (!ask || !wish.trim() || sending) return;
    setSending(true);
    let accepted = false;
    try {
      accepted = await ask(buildPrompt(wish, manifest, selected));
    } catch {
      // Reported below, with the request still in the box.
    }
    setSending(false);
    if (accepted) setWish("");
    setNote(
      accepted
        ? `Sent to ${agent ?? "your agent"}. The game restarts when the change is saved.`
        : `${agent ?? "Your agent"} could not take this request. Check its session, then try again.`,
    );
  }

  return (
    <div className="ag-game">
      <div className="ag-head">
        <strong>{game?.name ?? "Game"}</strong>
        <button
          className="age-button"
          data-variant="ghost"
          title={building ? "Back to playing" : "Look around and change things"}
          aria-pressed={building}
          disabled={!game}
          onClick={toggleBuild}
        >
          <Wrench />
          Build
        </button>
        <button
          className="age-icon-button"
          title="Restart game"
          aria-label="Restart game"
          disabled={!game}
          onClick={() => setRun((n) => n + 1)}
        >
          <RotateCcw />
        </button>
        <button
          className="age-icon-button"
          title="Open in browser"
          aria-label="Open in browser"
          disabled={!game}
          onClick={() => {
            if (game) void openUrl(game.url).catch((e) => setIssue(String(e)));
          }}
        >
          <ExternalLink />
        </button>
        <button
          className="age-icon-button"
          title="Expand game"
          aria-label="Expand game"
          aria-pressed={expanded}
          onClick={onExpand}
        >
          <Maximize2 />
        </button>
        <button
          className="age-icon-button"
          title="Close game"
          aria-label="Close game"
          onClick={onClose}
        >
          <X />
        </button>
      </div>
      {issue && (
        <p className="ag-game-issue" role="alert">
          {issue}
        </p>
      )}
      {game && (
        // Its own loopback origin: the page can use storage but cannot reach the app.
        <iframe
          key={game.url + run}
          ref={frame}
          src={game.url + FRAMED}
          title={game.name}
          sandbox="allow-scripts allow-same-origin allow-pointer-lock"
          allow="autoplay; fullscreen; gamepad"
          referrerPolicy="no-referrer"
          onLoad={() => {
            if (view.current.on) enter(false);
            // A restart must not steal the keyboard from a half-typed request.
            else frame.current?.focus();
          }}
        />
      )}
      {building && (
        <form
          className="ag-build"
          onSubmit={(e) => {
            e.preventDefault();
            void submit();
          }}
        >
          <div className="ag-build-row">
            {selected ? (
              <nav aria-label="Selected object">
                {selected.path.map((name, level) => (
                  <span key={level}>
                    {level > 0 && <ChevronRight />}
                    <button
                      type="button"
                      className="age-button"
                      data-variant="ghost"
                      aria-pressed={level === selected.level}
                      onClick={() => post("level", { level })}
                    >
                      {name}
                    </button>
                  </span>
                ))}
                {selected.copies !== null && selected.copies > 1 && (
                  <span className="age-badge">1 of {selected.copies}</span>
                )}
              </nav>
            ) : (
              <p>Click something in the world to change it.</p>
            )}
            <button
              type="button"
              className="age-button"
              title="Look from above (T)"
              onClick={() => post("above")}
            >
              From above
            </button>
            <button
              type="button"
              className="age-button"
              title="Move close to the selected object (F)"
              disabled={!selected}
              onClick={() => post("focus")}
            >
              Move closer
            </button>
          </div>
          <div className="ag-build-row">
            <input
              className="age-field"
              aria-label="Describe the change"
              placeholder={
                selected
                  ? `Change ${selected.path[selected.level]}: make it bigger, add more…`
                  : "Or describe a change to the whole game…"
              }
              value={wish}
              onChange={(e) => {
                setWish(e.target.value);
                setNote("");
              }}
            />
            <button
              className="age-button"
              data-variant="primary"
              data-size="form"
              disabled={!ask || !wish.trim() || sending}
            >
              <ArrowUp />
              Send to {agent ?? "agent"}
            </button>
          </div>
          <p role="status">
            {note ||
              "Drag to look. WASD to fly, E up, Q down, Shift faster. Scroll to move in and out."}
          </p>
        </form>
      )}
    </div>
  );
}
