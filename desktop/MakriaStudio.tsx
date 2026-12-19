import { useEffect, useState } from "react";
import { invoke, isTauri } from "@tauri-apps/api/core";

export function MakriaStudio() {
  const [ready, setReady] = useState<boolean>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  useEffect(() => {
    if (!isTauri()) return;
    let active = true;
    const refresh = async () => {
      const ok = await invoke<boolean>("makria_ready").catch(() => false);
      if (active) setReady(ok);
    };
    void refresh();
    window.addEventListener("focus", refresh);
    return () => {
      active = false;
      window.removeEventListener("focus", refresh);
    };
  }, []);

  if (!isTauri()) return null;
  async function open() {
    setBusy(true);
    setError("");
    try {
      await invoke("makria_open");
      setReady(true);
    } catch (e) {
      setReady(false);
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="shrink-0 px-2 pt-2">
      <button type="button" data-makria-studio disabled={busy} onClick={open}
        className="flex w-full items-center gap-2 rounded-lg border border-content/10 bg-content/5 px-2.5 py-2 text-left text-content hover:bg-content/10">
        <svg width="22" height="22" viewBox="0 0 24 24" fill="none" aria-hidden="true">
          <path d="M3 19V5l9 9 9-9v14M7 19v-5l5 5 5-5v5" stroke="currentColor" strokeWidth="2" strokeLinejoin="round"/>
        </svg>
        <span className="flex-1">
          <span className="block text-[13px] font-medium">Makria Studio</span>
          <span className="flex items-center gap-1.5 text-[11px] text-content/60">
            <span className={`size-1.5 rounded-full ${ready ? "bg-emerald-400" : "bg-content/30"}`} />
            {busy ? "Opening…" : ready === undefined ? "Checking…" : ready ? "Local workspace" : "Offline · Retry"}
          </span>
        </span>
        <span aria-hidden="true">↗</span>
      </button>
      {error && <p role="alert" className="px-2 py-1 text-[12px] text-content/70">{error}</p>}
    </div>
  );
}
