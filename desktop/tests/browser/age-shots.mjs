// Usage: node tests/browser/age-shots.mjs <output dir> [port]
// Renders every AGE screen in dark and light, wide and narrow.
import { mkdirSync } from "node:fs";
import { createServer } from "vite";
import { chromium } from "@playwright/test";

const out = process.argv[2];
if (!out) throw new Error("Pass an output directory.");
mkdirSync(out, { recursive: true });
const port = Number(process.argv[3] ?? 1441);
const server = await createServer({
  logLevel: "error",
  server: { host: "127.0.0.1", port, strictPort: true, hmr: false },
});
await server.listen();
const browser = await chromium.launch({
  executablePath: process.env.AGE_CHROMIUM,
});
const failures = [];
for (const theme of ["dark", "light"])
  for (const [size, width, height] of [
    ["wide", 1440, 900],
    ["narrow", 917, 700],
  ]) {
    const page = await browser.newPage({ viewport: { width, height } });
    page.setDefaultTimeout(8000);
    page.on("pageerror", (e) => failures.push(`${theme} ${size}: ${e}`));
    const base = `http://127.0.0.1:${port}/tests/browser/age-design.html?${theme}`;
    const shot = async (name, act) => {
      try {
        await act?.();
        await page.waitForTimeout(350);
        await page.screenshot({ path: `${out}/${theme}-${size}-${name}.png` });
      } catch (e) {
        failures.push(`${theme} ${size} ${name}: ${String(e).split("\n")[0]}`);
      }
    };
    const button = (name) =>
      page.getByRole("button", { name, exact: true }).first();
    const nav = (name) =>
      page
        .getByRole("navigation", { name: "Shared project" })
        .getByRole("button", { name, exact: true });
    await page.goto(base);
    await shot("workspace", () => button("Review changes").waitFor());
    const edges = await page
      .locator(".ag-rail .ag-item")
      .evaluateAll((items) =>
        items.map((item) =>
          Math.round(
            item.firstElementChild.getBoundingClientRect().left -
              item.closest(".ag-rail").getBoundingClientRect().left,
          ),
        ),
      );
    if (Math.max(...edges) - Math.min(...edges) > 2)
      failures.push(`${theme} ${size}: sidebar icons misaligned: ${edges}`);
    await shot("review", () => button("Review changes").click());
    await shot("assets", () => button("Assets").click());
    await shot("connect", () => nav("Overview").click());
    const github = await browser.newPage({ viewport: { width, height } });
    await github.goto(base + "&github");
    await github
      .getByRole("navigation", { name: "Shared project" })
      .getByRole("button", { name: "Overview", exact: true })
      .click();
    await github.getByRole("button", { name: "Sign in with GitHub" }).waitFor();
    await github.screenshot({ path: `${out}/${theme}-${size}-github.png` });
    await github.close();
    await shot("overview", async () => {
      await page.getByLabel("Profile name").fill("sample");
      await button("Enter studio").click();
      await page.getByText("Active tasks").waitFor();
    });
    for (const name of [
      "Tasks",
      "Team & agents",
      "Knowledge",
      "Reviews",
      "Activity",
    ])
      await shot(name.split(" ")[0].toLowerCase(), () => nav(name).click());
    await shot("new-task", async () => {
      await nav("Tasks").click();
      await button("New task").click();
    });
    await page.keyboard.press("Escape");
    await shot("run-history", async () => {
      await nav("Team & agents").click();
      await page
        .getByRole("button", { name: /Player interaction.*@builder/ })
        .first()
        .click();
    });
    await page.goto(base + "&long");
    await shot("long-name", async () => {
      await button("Review changes").waitFor();
      const boxes = await page.locator(".ag-bar button").evaluateAll((items) =>
        items.map((item) => {
          const { left, right } = item.getBoundingClientRect();
          return { left, right, name: item.ariaLabel ?? item.innerText };
        }),
      );
      boxes.forEach((box, i) => {
        if (i && box.left < boxes[i - 1].right - 1)
          throw new Error(`${boxes[i - 1].name} overlaps ${box.name}`);
      });
      if (boxes.at(-1).right > width) throw new Error("Toolbar is clipped");
    });
    await page.goto(base + "&empty");
    await shot("no-projects", async () => {
      await nav("Overview").click();
      await page.getByLabel("Profile name").fill("sample");
      await button("Enter studio").click();
      await page.getByText("Start a shared game").waitFor();
    });
    await page.close();
  }
await browser.close();
await server.close();
if (failures.length) {
  console.error(failures.join("\n"));
  process.exitCode = 1;
}
