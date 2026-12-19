import { expect, it } from "vitest";
import { gameFiles } from "./gameFiles";

it("prioritizes game manifests over guides and skips binary assets and directories", () => {
  const files = [
    "README.md",
    "Level.umap",
    "Tree.blend",
    "GDD.md",
    "Tower.uproject",
    "project.godot",
    "Arena.tscn",
  ].map((name) => ({
    name,
    path: "/src/" + name,
    isDir: false,
    ignored: false,
  }));
  expect(gameFiles(files).map((file) => file.path)).toEqual([
    "/src/Tower.uproject",
    "/src/project.godot",
    "/src/Arena.tscn",
  ]);
  expect(
    gameFiles([
      { ...files[0], isDir: true },
      { ...files[4], ignored: true },
    ]),
  ).toEqual([]);
});
