import { useGameSync } from "./useGameSync";
import { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { ask, open } from "@tauri-apps/plugin-dialog";
import {
  isLocalProject,
  sameProjectPath,
} from "../features/projects/model/recents";
import { GitBranch } from "../shared/ui/icons";

type Checkout = { root: string; github: string | null };
type Options = {
  project?: string;
  member?: string;
  shared?: string | null;
  admin: boolean;
  cwd: string;
  busy: boolean;
  paused?: boolean;
  profile?: string;
  select: (root: string) => void;
  update: (slug: string | null) => Promise<void>;
};
const inspect = (cwd: string) =>
  invoke<Checkout>("inspect_game_repository", { cwd });
const matches = (repo: Checkout, shared?: string | null) =>
  !shared || repo.github?.toLowerCase() === shared.toLowerCase();

export function useGameRepository({
  project,
  member,
  shared,
  admin,
  cwd,
  busy,
  paused = false,
  profile,
  select,
  update,
}: Options) {
  const key = project && member ? "age.repo.v1." + project + "." + member : "";
  const [checkout, setCheckout] = useState<Checkout>();
  const [saved, setSaved] = useState("");
  const [error, setError] = useState("");
  const [checking, setChecking] = useState(false);
  const generation = useRef(0);
  const latest = useRef({ select, cwd });
  latest.current = { select, cwd };
  const prior = useRef("");
  const owner = shared?.split("/")[0];
  const preference =
    profile && owner
      ? "age.clone.v1." + JSON.stringify([profile, owner.toLowerCase()])
      : "";
  const [autoClone, setAutoClone] = useState(false);
  const [cloning, setCloning] = useState(false);
  const [ssh, setSsh] = useState(false);
  const [remember, setRemember] = useState(false);
  async function clone(parent: string, useSSH: boolean, save: boolean) {
    if (
      !shared ||
      !key ||
      !/^[a-zA-Z0-9-]+\/(?!\.{1,2}$)[a-zA-Z0-9_.-]+$/.test(shared)
    )
      return;
    const ticket = ++generation.current;
    setCloning(true);
    setError("");
    try {
      const url =
        (useSSH ? "git@github.com:" : "https://github.com/") + shared + ".git";
      const path = await invoke<string>("clone_repo", { url, parent });
      if (ticket !== generation.current) return;
      const repo = await inspect(path);
      if (ticket !== generation.current) return;
      if (!matches(repo, shared))
        throw new Error("Unexpected repository origin.");
      localStorage.setItem(key, repo.root);
      setSaved(repo.root);
      setCheckout(repo);
      if (save && preference) {
        localStorage.setItem(
          preference,
          JSON.stringify({ parent, ssh: useSSH }),
        );
        setAutoClone(true);
      }
      latest.current.select(repo.root);
    } catch {
      if (ticket === generation.current)
        setError(
          "Clone failed. Check Git access and available space. If the folder already exists, choose it instead.",
        );
    } finally {
      if (ticket === generation.current) setCloning(false);
    }
  }
  async function chooseClone() {
    const ticket = generation.current;
    const folder = await open({
      directory: true,
      multiple: false,
      title: "Clone " + shared + " into…",
    });
    if (folder && ticket === generation.current)
      await clone(folder, ssh, remember);
  }
  // Only a deliberate project switch restores focus. Background sync never changes folders.
  useEffect(() => {
    const ticket = ++generation.current;
    const switching = prior.current !== key;
    prior.current = key;
    setAutoClone(false);
    setCloning(false);
    setRemember(false);
    setError("");
    setCheckout(undefined);
    setChecking(false);
    setSaved("");
    if (!key) return;
    let path: string | null;
    try {
      path = localStorage.getItem(key);
      const pref = preference && localStorage.getItem(preference);
      if (pref) {
        const choice = JSON.parse(pref);
        if (
          typeof choice?.parent === "string" &&
          typeof choice.ssh === "boolean"
        ) {
          setAutoClone(true);
          if (!path && switching) {
            const timer = window.setTimeout(
              () => void clone(choice.parent, choice.ssh, false),
              0,
            );
            return () => {
              window.clearTimeout(timer);
              generation.current++;
            };
          }
        }
      }
    } catch {
      setError("Could not read local repository settings.");
      return;
    }
    if (!path) return;
    setSaved(path);
    setChecking(true);
    const initial = latest.current.cwd;
    void inspect(path)
      .then((repo) => {
        if (ticket !== generation.current) return;
        if (!matches(repo, shared))
          throw new Error(
            "The saved folder’s origin differs from the team repository. Choose a matching checkout.",
          );
        setCheckout(repo);
        if (
          switching &&
          initial === latest.current.cwd &&
          !sameProjectPath(repo.root, initial)
        )
          latest.current.select(repo.root);
      })
      .catch((e) => {
        if (ticket === generation.current) setError(String(e));
      })
      .finally(() => {
        if (ticket === generation.current) setChecking(false);
      });
    return () => {
      generation.current++;
    };
  }, [key, shared, preference]);

  async function connect(path?: string) {
    const ticket = ++generation.current;
    setChecking(true);
    setError("");
    try {
      const folder =
        path ??
        (await open({
          directory: true,
          multiple: false,
          title: "Choose game repository root",
        }));
      if (!folder || ticket !== generation.current) return;
      const repo = await inspect(folder);
      if (ticket !== generation.current) return;
      if (!matches(repo, shared))
        throw new Error("Choose a checkout whose origin is " + shared + ".");
      if (
        saved &&
        !sameProjectPath(saved, repo.root) &&
        !(await ask(
          "Replace this device’s link to " +
            saved +
            " with " +
            repo.root +
            "? Both folders will stay on disk.",
          { title: "Change game repository" },
        ))
      )
        return;
      if (ticket !== generation.current) return;
      localStorage.setItem(key, repo.root);
      setSaved(repo.root);
      setCheckout(repo);
      if (!sameProjectPath(repo.root, latest.current.cwd))
        latest.current.select(repo.root);
    } catch (e) {
      if (ticket === generation.current) setError(String(e));
    } finally {
      if (ticket === generation.current) setChecking(false);
    }
  }
  async function changeShared(slug: string | null) {
    const ticket = generation.current;
    const text = slug
      ? "Share " +
        slug +
        " as this project’s GitHub repository? Members will see the repository name. No files or local paths will be uploaded."
      : "Remove " +
        shared +
        " as the team repository? Local links and files will stay in place.";
    try {
      if (
        !(await ask(text, { title: "Team repository" })) ||
        ticket !== generation.current
      )
        return;
      if (slug) {
        const repo = await inspect(saved);
        if (ticket !== generation.current) return;
        if (repo.github !== slug)
          throw new Error("Origin changed. Choose the folder again.");
      }
      await update(slug);
    } catch (e) {
      if (ticket === generation.current) setError(String(e));
    }
  }
  function unlink() {
    try {
      localStorage.removeItem(key);
      if (autoClone && preference) {
        localStorage.removeItem(preference);
        setAutoClone(false);
        setRemember(false);
      }
      generation.current++;
      setCheckout(undefined);
      setSaved("");
      setError("");
    } catch (e) {
      setError(String(e));
    }
  }
  const active =
    !!checkout &&
    matches(checkout, shared) &&
    sameProjectPath(checkout.root, cwd);
  const sync = useGameSync(
    active && shared ? JSON.stringify([key, saved, shared]) : "",
    saved,
    shared ?? "",
    busy || checking || paused,
  );
  const disabled = busy || checking || cloning || sync.running;
  const panel = (
    <section className="mk-repository" aria-label="Game repository">
      <header>
        <GitBranch />
        <strong>Game repository</strong>
        {shared && <p>Team · {shared}</p>}
      </header>
      <p>
        {saved ||
          "Link the root of your local Git checkout. Its path stays on this device."}
      </p>
      {saved && (
        <span
          className="age-badge"
          data-tone={checking ? "neutral" : active ? "success" : "warning"}
        >
          {checking
            ? "Checking repository…"
            : active
              ? "Active checkout"
              : "Linked folder is inactive"}
        </span>
      )}
      {shared && !saved && (
        <div className="mk-sync">
          <div className="mk-actions">
            <button
              className="age-button"
              data-variant="primary"
              disabled={disabled}
              onClick={() => void chooseClone()}
            >
              {cloning ? "Cloning…" : "Clone repository"}
            </button>
            <label>
              <input
                className="age-field mk-check"
                type="checkbox"
                checked={ssh}
                onChange={(e) => setSsh(e.target.checked)}
              />
              Use SSH
            </label>
          </div>
          {preference && !autoClone && (
            <label>
              <input
                className="age-field mk-check"
                type="checkbox"
                checked={remember}
                onChange={(e) => setRemember(e.target.checked)}
              />
              Automatically clone future projects from {owner} into this parent
              folder
            </label>
          )}
        </div>
      )}
      {autoClone && (
        <div className="mk-actions">
          <button
            className="age-button"
            disabled={disabled}
            onClick={() => {
              localStorage.removeItem(preference);
              setAutoClone(false);
              setRemember(false);
            }}
          >
            <span className="truncate" title={owner}>
              Stop auto-cloning from {owner}
            </span>
          </button>
        </div>
      )}
      {sync.controls}
      {error && (
        <p className="mk-error" role="alert">
          {error}
        </p>
      )}
      <div className="mk-actions">
        {saved && !active && (
          <button
            className="age-button"
            disabled={disabled}
            onClick={() => void connect(saved)}
          >
            Open linked folder
          </button>
        )}
        {!saved && isLocalProject(cwd) && (
          <button
            className="age-button"
            disabled={disabled}
            onClick={() => void connect(cwd)}
          >
            Link current folder
          </button>
        )}
        <button
          className="age-button"
          disabled={disabled}
          onClick={() => void connect()}
        >
          {saved ? "Change folder" : "Choose folder"}
        </button>
        {saved && (
          <button
            className="age-button"
            data-variant="danger"
            disabled={disabled}
            onClick={unlink}
          >
            Unlink folder
          </button>
        )}
        {admin && !shared && checkout?.github && (
          <button
            className="age-button"
            disabled={disabled}
            onClick={() => void changeShared(checkout.github)}
          >
            <span className="truncate" title={checkout.github}>
              Share {checkout.github} with team
            </span>
          </button>
        )}
        {admin && shared && (
          <button
            className="age-button"
            data-variant="danger"
            disabled={disabled}
            onClick={() => void changeShared(null)}
          >
            Remove team link
          </button>
        )}
      </div>
    </section>
  );
  return {
    panel,
    active,
    revision: sync.revision,
    auto: sync.automatic,
    syncFailed: sync.failed,
    mismatch: checking || ((!!saved || !!shared) && !active),
  };
}
