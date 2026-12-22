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
  checks: { name: string; status: string; output: string }[];
};
type Props = {
  changes: RunChange[];
  member: string;
  canReview: boolean;
  busy: boolean;
  loadDiff: (run: string) => Promise<string>;
  onDecide: (change: RunChange, decision: "approve" | "reject") => void;
};

/** Agent code changes waiting for a person. A decision is recorded, nothing is merged. */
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
  loadDiff,
  onDecide,
}: Omit<Props, "changes"> & { change: RunChange }) {
  const [diff, setDiff] = useState<string>();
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
    loadDiff(change.run_id).then(setDiff, (reason) => setError(String(reason)));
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
            <pre>{check.output || "No output"}</pre>
          </div>
        ))}
        {error ? (
          <div role="alert" className="mk-error">
            {error}
          </div>
        ) : (
          // Raw text on purpose: a reviewer must see every line exactly as submitted.
          <pre aria-label="Diff">{diff ?? "Loading diff…"}</pre>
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
