import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { openUrl } from "@tauri-apps/plugin-opener";
import { ExternalLink, Maximize2, RotateCcw, X } from "../shared/ui/icons";

const POLL_MS = 1000;

/** A browser game running inside AGE. It restarts itself when its files change. */
export function GamePlay({
  cwd,
  manifest,
  expanded,
  onExpand,
  onClose,
}: {
  cwd: string;
  manifest: string;
  expanded: boolean;
  onExpand: () => void;
  onClose: () => void;
}) {
  const frame = useRef<HTMLIFrameElement>(null);
  const [game, setGame] = useState<{ name: string; url: string }>();
  const [issue, setIssue] = useState("");
  const [run, setRun] = useState(0);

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
          if (live) setRun((n) => n + 1);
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

  return (
    <div className="ag-game">
      <div className="ag-head">
        <strong>{game?.name ?? "Game"}</strong>
        <span className="ag-gap" />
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
          src={game.url}
          title={game.name}
          sandbox="allow-scripts allow-same-origin allow-pointer-lock"
          allow="autoplay; fullscreen; gamepad"
          referrerPolicy="no-referrer"
          onLoad={() => frame.current?.focus()}
        />
      )}
    </div>
  );
}
