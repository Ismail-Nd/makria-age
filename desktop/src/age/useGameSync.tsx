import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { ask } from "@tauri-apps/plugin-dialog";

const messages = {
  current: "Up to date",
  updated: "Received commits",
  ahead: "Local commits ready to push",
  pushed: "Pushed commits",
};
type Mode = "receive" | "publish" | "auto";
export function useGameSync(
  scope: string,
  cwd: string,
  repo: string,
  blocked: boolean,
) {
  const [automatic, setAutomatic] = useState("");
  const [running, setRunning] = useState(false);
  const [status, setStatus] = useState("");
  const [failed, setFailed] = useState(false);
  const [revision, setRevision] = useState(0);
  const generation = useRef(0);
  const pending = useRef(false);
  const paused = useRef(blocked);
  paused.current = blocked;
  useEffect(() => {
    setAutomatic("");
    setStatus("");
    setFailed(false);
    setRunning(false);
    pending.current = false;
    return () => {
      generation.current++;
    };
  }, [scope]);

  async function run(mode: Mode, approved?: string) {
    if (!scope || pending.current || paused.current) return;
    const ticket = generation.current;
    pending.current = true;
    setRunning(true);
    setFailed(false);
    try {
      const branch =
        approved ?? (await invoke<string>("game_branch", { cwd, repo }));
      if (ticket !== generation.current || paused.current) return;
      if (!approved && mode !== "receive") {
        const target = repo + " · " + branch;
        const prompt =
          mode === "auto"
            ? "Every minute, receive fast-forward updates and push all committed changes on " +
              target +
              " while this project is active. Uncommitted changes pause sync. Enable for this session?"
            : "Push committed changes to " +
              target +
              "? This will create the branch on origin if necessary.";
        if (
          !(await ask(prompt, {
            title: mode === "auto" ? "Enable automatic sync" : "Push commits",
            okLabel: mode === "auto" ? "Enable sync" : "Push",
          }))
        )
          return;
        if (ticket !== generation.current || paused.current) return;
        if (mode === "auto") setAutomatic(branch);
      }
      const result = await invoke<keyof typeof messages>("game_sync", {
        cwd,
        repo,
        branch,
        push: mode !== "receive",
        create: mode === "publish",
      });
      if (ticket !== generation.current) return;
      setStatus(
        messages[result] +
          " · " +
          branch +
          " · " +
          new Date().toLocaleTimeString(),
      );
      if (result === "updated") setRevision((n) => n + 1);
    } catch (e) {
      if (ticket === generation.current) {
        setStatus(String(e));
        setFailed(true);
        if (
          String(e).includes("Checkout changed") ||
          String(e).includes("only origin")
        )
          setAutomatic("");
      }
    } finally {
      if (ticket === generation.current) {
        pending.current = false;
        setRunning(false);
      }
    }
  }
  const tick = useRef(run);
  tick.current = run;
  useEffect(() => {
    if (!scope || !automatic) return;
    const timer = window.setInterval(
      () => void tick.current("auto", automatic),
      60000,
    );
    return () => window.clearInterval(timer);
  }, [scope, automatic]);
  const disabled = blocked || running;
  const controls = scope && (
    <div className="mk-sync">
      <div className="mk-actions">
        <button
          className="age-button"
          disabled={disabled}
          onClick={() => void run("receive")}
        >
          Get updates
        </button>
        <button
          className="age-button"
          disabled={disabled}
          onClick={() => void run("publish")}
        >
          Push commits
        </button>
        {automatic ? (
          <button className="age-button" onClick={() => setAutomatic("")}>
            Stop auto-sync
          </button>
        ) : (
          <button
            className="age-button"
            disabled={disabled}
            onClick={() => void run("auto")}
          >
            Enable auto-sync
          </button>
        )}
      </div>
      {automatic && (
        <small className="age-section-label">
          Auto-sync · {automatic} · every minute
        </small>
      )}
      {(running || status || blocked) && (
        <p role="status" className={failed ? "mk-error" : undefined}>
          {running
            ? "Syncing…"
            : blocked
              ? "Waiting for workspace activity to finish"
              : status}
        </p>
      )}
    </div>
  );
  return { controls, revision, running, automatic, failed };
}
