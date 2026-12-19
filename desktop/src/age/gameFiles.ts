import type { FsEntry } from "../platform/tauri/fs";

const sources = [
  ["Unreal Engine", /\.uproject$/i],
  ["Godot", /^project\.godot$/i],
  ["Scene", /\.tscn$/i],
  ["Game design", /^(gdd|game[ _-]design|vision)\.md$/i],
  ["Project guide", /^readme\.md$/i],
] as const;

// Only surface editable text. Never send binary maps or .blend files to the editor.
export function gameFiles(files: FsEntry[]) {
  return sources
    .flatMap(([kind, pattern]) =>
      files
        .filter(
          (file) => !file.isDir && !file.ignored && pattern.test(file.name),
        )
        .map((file) => ({ kind, path: file.path, name: file.name })),
    )
    .slice(0, 3);
}
