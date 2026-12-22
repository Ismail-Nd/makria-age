import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

const read = (path: string) =>
  readFileSync(new URL(path, import.meta.url), "utf8");
const strip = (css: string) => css.replace(/\/\*[\s\S]*?\*\//g, "");
const sheets = ["./stage.css", "./changeReview.css", "../styles/makria.css"];
const screens = [
  "./GameStage.tsx",
  "./ChangeReview.tsx",
  "./PersonalAgent.tsx",
  "./Coordination.tsx",
  "./RunChanges.tsx",
  "./GamePlay.tsx",
  "./useGameRepository.tsx",
  "./useGameSync.tsx",
  "../app/shell/GameDesk.tsx",
];
const markup =
  screens.map(read).join("\n") +
  read("../features/sessions/ui/EmptySession.tsx") +
  read("../app/App.tsx");

it.each([...sheets, "./controls.css"])(
  "%s keeps palette values in the shared theme",
  (path) => {
    expect(strip(read(path))).not.toMatch(
      /#[0-9a-f]{3,8}\b|\b(?:rgba?|hsla?|oklch|oklab|lab|lch|hwb)\(/i,
    );
  },
);

describe.each(sheets)("%s", (path) => {
  const css = strip(read(path));
  const values = (property: string) =>
    [
      ...css.matchAll(new RegExp(`(?<![\\w-])${property}:\\s*([^;}]+)`, "g")),
    ].map((match) => match[1].trim());

  it("uses the shared type scale", () => {
    for (const size of values("font-size"))
      expect(size).toMatch(/^var\(--age-/);
    for (const font of values("font"))
      expect(font).toMatch(/^(inherit$|.*var\(--age-[\w-]+\)\s*\/)/);
    for (const weight of values("font-weight"))
      expect(weight).toMatch(/^(400|inherit|var\(--age-weight-[\w-]+\))$/);
    expect(values("letter-spacing")).toEqual([]);
    expect(values("text-transform")).not.toContain("uppercase");
  });

  it("uses the shared control radius", () => {
    for (const radius of values("border-radius"))
      expect(radius).toMatch(/^(0|50%|inherit|var\(--control-radius\))$/);
  });

  it("has no unused classes", () => {
    const names = new Set(
      [...css.matchAll(/\.([a-z][\w-]*)/gi)].map((match) => match[1]),
    );
    expect([...names].filter((name) => !markup.includes(name))).toEqual([]);
  });
});

it.each(screens)("%s uses MonoCode's dropdown, not a native select", (path) => {
  expect(read(path)).not.toMatch(/<select\b/);
});
