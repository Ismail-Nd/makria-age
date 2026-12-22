import { useState } from "react";
import { ChevronRight, GitCompare } from "../shared/ui/icons";

export type RunChange = {
  run_id: string;
  title: string;
  agent: string;
  owner: string;
  status: string;
  run_status: string;
  branch: string;
  head_commit: string;
  files: { path: string; change: string; binary: boolean }[];
  checks: { name: string; status: string }[];
  repo?: string;
  task_id?: string;
  task_key?: string;
  superseded?: boolean;
  outdated?: boolean;
  reviewer?: string | null;
  note?: string | null;
  integration?: {
    pull_request: number;
    checks: { name: string; result: string; url?: string | null }[];
    passed: boolean;
    checked_at: string | null;
    merge_commit: string | null;
    merged_as?: string | null;
  } | null;
};
type Props = {
  changes: RunChange[];
  member: string;
  canReview: boolean;
  busy: boolean;
  loadChange: (run: string) => Promise<{
    diff: string;
    checks: { name: string; output: string }[];
  }>;
  onDecide: (change: RunChange, decision: "approve" | "reject") => void;
};

/** Characters that are invisible or reorder text would hide what a line really says. */
const visible = (text: string) =>
  text.replace(
    /[\0-\x08\x0b-\x1f\x7f-\x9f\u00ad\u061c\u200b-\u200f\u2028-\u202e\u2060-\u206f\u3164\ufeff]/g,
    (c) => `⟨U+${c.charCodeAt(0).toString(16).toUpperCase().padStart(4, "0")}⟩`,
  );

/** Agent code changes waiting for a person. A decision is recorded, nothing is merged here. */
export function RunChanges({ changes, ...props }: Props) {
  return changes.map((change) => (
    <RunChangeRow key={change.run_id} change={change} {...props} />
  ));
}

function RunChangeRow({
  change,
  member,
  canReview,
  busy,
  loadChange,
  onDecide,
}: Omit<Props, "changes"> & { change: RunChange }) {
  const [loaded, setLoaded] =
    useState<Awaited<ReturnType<Props["loadChange"]>>>();
  const diff = loaded?.diff;
  const [error, setError] = useState("");
  const failed = change.checks.filter((check) => check.status !== "passed");
  const verdict = failed.length
    ? "Checks failed"
    : change.checks.length
      ? "Checks passed"
      : "No checks";
  function open() {
    if (diff !== undefined) return;
    setError("");
    loadChange(change.run_id).then(setLoaded, (reason) =>
      setError(String(reason)),
    );
  }
  return (
    <details
      className="mk-doc"
      onToggle={(event) => event.currentTarget.open && open()}
    >
      <summary className="mk-row">
        <GitCompare />
        <span className="mk-item">
          <strong>{change.title}</strong>
          <span>
            @{change.agent} · {change.files.length}{" "}
            {change.files.length === 1 ? "file" : "files"} ·{" "}
            {change.head_commit.slice(0, 8)}
          </span>
        </span>
        <span
          className="age-badge"
          data-tone={
            failed.length
              ? "error"
              : change.checks.length
                ? "success"
                : "warning"
          }
        >
          {verdict}
        </span>
        <ChevronRight />
      </summary>
      <div className="mk-details">
        <pre>
          {change.files
            .map(
              (file) =>
                `${file.change} ${file.path}${file.binary ? " (binary, not shown)" : ""}`,
            )
            .join("\n")}
        </pre>
        {change.checks.map((check) => (
          <div key={check.name}>
            <small className="age-section-label">
              {check.name} · {check.status.replace("_", " ")}
            </small>
            <pre>
              {loaded
                ? visible(
                    loaded.checks.find((c) => c.name === check.name)?.output ||
                      "No output",
                  )
                : "Loading output…"}
            </pre>
          </div>
        ))}
        {error ? (
          <div role="alert" className="mk-error">
            {error}
          </div>
        ) : (
          // Plain text on purpose: a diff viewer could hide lines that look like headers.
          <pre aria-label="Diff">
            {diff === undefined ? "Loading diff…" : visible(diff)}
          </pre>
        )}
        {canReview && (
          <div className="mk-actions mk-end">
            {change.owner === member ? (
              <span>Independent review required</span>
            ) : (
              <>
                {change.run_status === "submitted" && (
                  <button
                    className="age-button"
                    disabled={busy || diff === undefined}
                    onClick={() => onDecide(change, "approve")}
                  >
                    Approve
                  </button>
                )}
                <button
                  className="age-button"
                  data-variant="danger"
                  disabled={busy || diff === undefined}
                  onClick={() => onDecide(change, "reject")}
                >
                  Reject
                </button>
              </>
            )}
          </div>
        )}
      </div>
    </details>
  );
}

/** Decided changes, each traced from its task to the commit, review, build and merge. */
export function ChangeHistory({
  changes,
  member,
  canMerge,
  command,
  onOpen,
}: {
  changes: RunChange[];
  member: string;
  canMerge: boolean;
  command: string;
  onOpen: (url: string) => void;
}) {
  return changes.map((change) => {
    const step = change.integration;
    const stale = change.superseded
      ? "Replaced"
      : change.outdated
        ? "Outdated"
        : "";
    const [state, tone] = step?.merge_commit
      ? ["Merged", "success"]
      : change.status === "rejected"
        ? ["Rejected", "error"]
        : stale
          ? [stale, undefined]
          : step?.checked_at && !step.passed
            ? step.checks.some((c) => c.result === "failed")
              ? ["Checks failed", "error"]
              : ["Checks not finished", "warning"]
            : step
              ? ["Pull request open", undefined]
              : ["Approved", "success"];
    const next =
      change.status !== "approved" || step?.merge_commit || stale
        ? undefined
        : change.owner === member
          ? !step && "publish"
          : step && canMerge && "integrate";
    const link = (text: string, url: string) => (
      <button className="age-button" onClick={() => onOpen(url)}>
        {text}
      </button>
    );
    const rows = [
      ["Task", `${change.task_key ?? ""} ${change.title}`.trim()],
      ["Run", `${change.run_id} by @${change.agent}`],
      ["Commit", `${change.head_commit} on ${change.branch}`],
      [
        "Review",
        `${change.status} by ${change.reviewer ?? "a former member"}${change.note ? `: ${change.note}` : ""}`,
      ],
      step && ["Pull request", `${change.repo} #${step.pull_request}`],
      ...(step?.checks ?? []).map((c) => ["Check", `${c.name}: ${c.result}`]),
      step?.merge_commit && [
        "Merge",
        step.merge_commit +
          (step.merged_as
            ? `, found merged on GitHub by ${step.merged_as}`
            : ""),
      ],
    ].filter((row) => !!row) as string[][];
    return (
      <details className="mk-doc" key={change.run_id}>
        <summary className="mk-row">
          <GitCompare />
          <span className="mk-item">
            <strong>{change.title}</strong>
            <span>
              {[change.task_key, `@${change.agent}`, change.reviewer]
                .filter(Boolean)
                .join(" · ")}
            </span>
          </span>
          <span className="age-badge" data-tone={tone}>
            {state}
          </span>
          <ChevronRight />
        </summary>
        <div className="mk-details">
          <pre>
            {rows
              .map(([name, value]) => `${name}: ${visible(value)}`)
              .join("\n")}
          </pre>
          {next && (
            <>
              <p>
                {next === "publish"
                  ? "Run this on the computer that made the change to open its pull request."
                  : "Run this to check the pull request again and merge it."}
              </p>
              <pre>{`${command} ${next} ${change.run_id}`}</pre>
            </>
          )}
          {step && (
            <div className="mk-actions mk-end">
              {link(
                "Open pull request",
                `https://github.com/${change.repo}/pull/${step.pull_request}`,
              )}
            </div>
          )}
        </div>
      </details>
    );
  });
}
