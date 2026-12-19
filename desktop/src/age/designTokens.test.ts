import { readFileSync } from "node:fs";
import { expect, it } from "vitest";

it("keeps palette values in the shared theme", () => {
  const styles = import.meta.glob([
    "./*.css",
    "!./tokens.css",
    "../styles/makria.css",
  ]);
  expect(Object.keys(styles)).toContain("./stage.css");
  for (const path of Object.keys(styles)) {
    const css = readFileSync(new URL(path, import.meta.url), "utf8");
    expect(css, path).not.toMatch(
      /#[0-9a-f]{3,8}\b|\b(?:rgba?|hsla?|oklch|oklab|lab|lch|hwb)\(/i,
    );
  }
});
