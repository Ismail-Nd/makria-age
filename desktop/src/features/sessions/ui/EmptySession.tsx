import {
  type ReactNode,
  useEffect,
  useState,
  useSyncExternalStore,
} from "react";
import { gameFiles } from "../../../age/gameFiles";
import { basename, listDir } from "../../../platform/tauri/fs";
import { projectKey } from "../../../shared/lib/paths";
import { looksLikeProject } from "../../projects/model/recents";
import {
  loadTabGroupLabels,
  resolveTabGroupLabel,
  subscribeTabGroupLabels,
} from "../../workspace/model/tabGroups";
import {
  loadGridArcadeEnabled,
  subscribeGridArcadeEnabled,
} from "../../settings/model/settings";
import { useLockOverscroll } from "../../../shared/hooks/useLockOverscroll";
import { TerminalGridBackground } from "../../terminal/ui/TerminalGridBackground";

type Props = {
  cwd: string;
  onOpenFile: (path: string) => void;
  composer?: ReactNode;
  hasChatBackground?: boolean;
};

export function EmptySession({
  cwd,
  composer,
  hasChatBackground,
  onOpenFile,
}: Props) {
  const lockOverscroll = useLockOverscroll<HTMLDivElement>();
  const arcadeEnabled = useSyncExternalStore(
    subscribeGridArcadeEnabled,
    loadGridArcadeEnabled,
    () => true,
  );
  const getProjectLabel = () =>
    looksLikeProject(cwd)
      ? resolveTabGroupLabel(
          projectKey(cwd),
          loadTabGroupLabels(),
          basename(cwd),
        )
      : null;
  const project = useSyncExternalStore(
    subscribeTabGroupLabels,
    getProjectLabel,
    getProjectLabel,
  );
  const [root, setRoot] = useState<{
    cwd: string;
    files: ReturnType<typeof gameFiles>;
  }>();
  useEffect(() => {
    if (!looksLikeProject(cwd)) return;
    let live = true;
    void listDir(cwd)
      .then((entries) => {
        if (live) setRoot({ cwd, files: gameFiles(entries) });
      })
      .catch(() => {
        /* A disconnected workspace still supports drafting. */
      });
    return () => {
      live = false;
    };
  }, [cwd]);
  const files = root?.cwd === cwd ? root.files : [];
  const title = project && project.length < 38 ? project : "Game development";
  return (
    <div
      ref={lockOverscroll}
      className="@container relative flex h-full min-h-0 overflow-y-auto overscroll-none"
    >
      {arcadeEnabled && !hasChatBackground ? <TerminalGridBackground /> : null}
      {composer ? (
        // Same box as the docked composer (max-w-4xl, p-1.5), so the input
        // keeps its width when the first message docks it. The spacers center
        // it when there's room. Once the pane is narrower than the composer
        // (or too short), the bottom spacer gives way so the input sits where
        // it will dock, and the title drops so it reads as the docked composer.
        // `overflow-clip` keeps the composer's blur bleed (`::before`) from
        // counting as scrollable overflow once the input is flush with the
        // pane edges, which let the pane scroll a few pixels both ways.
        <div className="pointer-events-none relative z-10 mx-auto flex w-full max-w-4xl flex-1 flex-col overflow-clip px-1.5 pt-6 pb-1.5">
          <div aria-hidden className="flex-[1_1_0px]" />
          <div className="ag-greeting">
            <img src="/age.svg" alt="" width="34" />
            <h3>What are we building?</h3>
            <p>Describe a change to your game. Review the result here before sharing it.</p>
          </div>
          <div
            className="makria-cover pointer-events-auto mb-4 shrink-0"
            data-custom={!!hasChatBackground}
          >
            <div className="makria-caption">
              <img src="/age.svg" alt="" width="24" height="24" />
              AGE / Makria Labs
            </div>
            <h1 className="truncate" title={project ? cwd : undefined}>
              {title}
            </h1>
            {project && title !== project && (
              <span className="truncate text-xs text-white/75" title={cwd}>
                {project}
              </span>
            )}
          </div>

          {files.length > 0 && (
            <nav
              aria-label="Game files"
              className="age-files pointer-events-auto"
            >
              {files.map((file) => (
                <button
                  key={file.path}
                  title={file.path}
                  onClick={() => onOpenFile(file.path)}
                >
                  <span>{file.kind}</span>
                  <b>{file.name}</b>
                </button>
              ))}
            </nav>
          )}
          <div className="pointer-events-auto w-full shrink-0">{composer}</div>
          <div aria-hidden className="flex-[1_1_1.125rem] @max-4xl:hidden" />
        </div>
      ) : null}
    </div>
  );
}
