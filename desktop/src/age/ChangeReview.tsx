import { useEffect, useMemo, useState } from "react";
import {
  gitDiffFiles,
  gitFileDiff,
  type GitDiffIndex,
} from "../platform/tauri/fs";
import {
  workingTreeDiffEntries,
  type WorkingTreeDiffEntry,
} from "../features/source-control/model/workingTreeDiff";
import { prepareUnifiedDiff } from "../features/source-control/model/diffWorker";
import {
  UnifiedDiffView,
  type UnifiedDiffFileModel,
} from "../features/source-control/ui/UnifiedDiffView";
import {
  AlertCircle,
  CheckCircle,
  ChevronLeft,
  ChevronRight,
  GitBranch,
  GitCompare,
  RefreshCw,
  X,
} from "../shared/ui/icons";
import { PaneHeader } from "../shared/ui/PaneHeader";
import { SearchableSelect } from "../shared/ui/SearchableSelect";
import "./changeReview.css";

type Props = { cwd: string; onClose: () => void };

export function ChangeReview(props: Props) {
  // Remount on checkout changes so a previous game's diff can never flash here.
  return <CheckoutReview key={props.cwd} {...props} />;
}

function CheckoutReview({ cwd, onClose }: Props) {
  const [revision, setRevision] = useState(0);
  const [index, setIndex] = useState<GitDiffIndex>();
  const [selection, setSelection] = useState("");
  const [error, setError] = useState("");
  const hasProject = Boolean(cwd && cwd !== "~");
  const entries = useMemo(
    () => workingTreeDiffEntries(index?.files ?? []),
    [index],
  );
  const current = Math.max(
    0,
    entries.findIndex((entry) => entry.id === selection),
  );
  const selected = entries[current];
  const branch = index?.branch || index?.head?.slice(0, 8);

  useEffect(() => {
    if (!hasProject) return;
    let live = true;
    void gitDiffFiles(cwd).then(
      (data) => {
        if (live) setIndex(data);
      },
      (reason) => {
        if (live) setError(String(reason) || "Could not read changes.");
      },
    );
    return () => {
      live = false;
    };
  }, [cwd, hasProject, revision]);

  const refresh = () => {
    setIndex(undefined);
    setError("");
    setRevision((value) => value + 1);
  };

  return (
    <section className="age-review" aria-label="Review changes">
      <PaneHeader className="age-review-bar">
        <GitCompare />
        <h2>Review changes</h2>
        {branch && (
          <span className="age-review-branch" title={cwd}>
            <GitBranch />
            <span>{branch}</span>
          </span>
        )}
        <button
          type="button"
          className="age-icon-button"
          title="Refresh changes"
          aria-label="Refresh changes"
          disabled={!hasProject || (!index && !error)}
          onClick={refresh}
        >
          <RefreshCw />
        </button>
        <button
          type="button"
          className="age-icon-button"
          title="Close review"
          aria-label="Close review"
          onClick={onClose}
        >
          <X />
        </button>
      </PaneHeader>
      {!hasProject ? (
        <Notice text="Open a project to review changes." />
      ) : error ? (
        <Notice text={error} error />
      ) : !index ? (
        <Notice text="Reading Git changes…" loading />
      ) : !selected ? (
        <Notice
          clean={!!branch}
          text={
            branch
              ? "No local changes"
              : "No Git changes available in this folder."
          }
        />
      ) : (
        <>
          <div className="age-review-files">
            <div className="age-review-file" title={selected.file.relative}>
              <SearchableSelect
                label="Changed file"
                variant="row"
                searchPlaceholder="Search changed files…"
                searchable={entries.length > 8}
                value={selected.id}
                options={entries.map(({ id, kind, file }) => ({
                  value: id,
                  label:
                    (kind === "staged"
                      ? "Staged"
                      : file.status === "untracked"
                        ? "Untracked"
                        : "Unstaged") +
                    " · " +
                    file.relative,
                  keywords: file.relative,
                }))}
                onChange={setSelection}
              />
            </div>
            <span>
              {current + 1} / {entries.length}
            </span>
            <button
              type="button"
              className="age-icon-button"
              title="Previous change"
              aria-label="Previous change"
              disabled={!current}
              onClick={() => setSelection(entries[current - 1].id)}
            >
              <ChevronLeft />
            </button>
            <button
              type="button"
              className="age-icon-button"
              title="Next change"
              aria-label="Next change"
              disabled={current + 1 >= entries.length}
              onClick={() => setSelection(entries[current + 1].id)}
            >
              <ChevronRight />
            </button>
          </div>
          <ReviewFile key={selected.id} cwd={cwd} entry={selected} />
        </>
      )}
    </section>
  );
}

function ReviewFile({
  cwd,
  entry,
}: {
  cwd: string;
  entry: WorkingTreeDiffEntry;
}) {
  const [models, setModels] = useState<UnifiedDiffFileModel[]>();
  const [error, setError] = useState("");
  useEffect(() => {
    const controller = new AbortController();
    const { signal } = controller;
    const { id, file, kind } = entry;
    async function load() {
      const { original, current, binary, tooLarge } = await gitFileDiff(
        cwd,
        file.relative,
        kind,
      );
      if (signal.aborted) return;
      const diff =
        binary || tooLarge
          ? null
          : await prepareUnifiedDiff(original, current, signal);
      if (signal.aborted) return;
      setModels([
        {
          id,
          path: file.path,
          label: file.relative,
          binary,
          tooLarge,
          additions: diff?.additions ?? 0,
          deletions: diff?.deletions ?? 0,
          blocks: diff?.blocks ?? [],
        },
      ]);
    }
    void load().catch((reason) => {
      if (!signal.aborted)
        setError(String(reason) || "Could not read the selected file.");
    });
    return () => controller.abort();
  }, [cwd, entry]);
  if (error) return <Notice text={error} error />;
  if (!models) return <Notice text="Loading diff…" loading />;
  return <UnifiedDiffView files={models} />;
}

function Notice({
  text,
  error,
  clean,
  loading,
}: {
  text: string;
  error?: boolean;
  clean?: boolean;
  loading?: boolean;
}) {
  return (
    <div
      className="age-review-notice"
      role={error ? "alert" : "status"}
      data-tone={error ? "error" : clean ? "success" : undefined}
    >
      {error ? (
        <AlertCircle />
      ) : clean ? (
        <CheckCircle />
      ) : loading ? (
        <RefreshCw className="age-review-spin" />
      ) : null}
      <span>{text}</span>
    </div>
  );
}
