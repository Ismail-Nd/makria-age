import type { ProjectFile, ExternalEditor } from "../platform/tauri/fs";

const WEB = "age.game.json";
/** A browser game runs inside AGE; other manifests launch an engine. */
export const isWebGame = (file: ProjectFile) =>
  file.name === WEB || /\.html$/i.test(file.name);
export const engineName = (file: ProjectFile) =>
  isWebGame(file)
    ? "Browser"
    : file.name === "project.godot"
      ? "Godot"
      : "Unreal Engine";

export function inventory(files: ProjectFile[]) {
  const manifests: ProjectFile[] = [],
    scenes: ProjectFile[] = [],
    images: ProjectFile[] = [];
  for (const file of files) {
    if (
      file.isDir ||
      /(^|\/)(?:\.git|\.godot|Intermediate|Binaries|DerivedDataCache|target|node_modules)\//i.test(
        file.relative,
      )
    )
      continue;
    if (
      file.name === WEB ||
      file.name === "project.godot" ||
      /\.uproject$/i.test(file.name)
    )
      manifests.push(file);
    else if (/\.(tscn|scn|umap|blend|glb|gltf)$/i.test(file.name))
      scenes.push(file);
    else if (/\.(png|jpe?g|webp|avif|gif)$/i.test(file.name)) images.push(file);
  }
  // A plain root page counts too, unless it belongs to a site that needs building.
  const page = files.find((f) => f.relative === "index.html" && !f.isDir);
  if (
    page &&
    !manifests.length &&
    !files.some((f) => f.relative === "package.json")
  )
    manifests.push(page);
  const rank = (s: string) =>
    /(^|\/)(previews?|screenshots?|captures?)\//i.test(s)
      ? 0
      : /icon|logo|favicon/i.test(s)
        ? 2
        : 1;
  images.sort(
    (a, b) =>
      rank(a.relative) - rank(b.relative) ||
      a.relative.localeCompare(b.relative),
  );
  return { manifests, scenes, images };
}

export function preferredEditor(
  editors: ExternalEditor[],
  saved: string | null,
) {
  return editors.find((e) => e.id === saved) ?? editors[0];
}
