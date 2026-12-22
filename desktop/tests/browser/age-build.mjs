// Usage: AGE_CHROMIUM=... node tests/browser/age-build.mjs <game folder> <output dir>
// Drives Build view with a real three.js game on its own origin, as in AGE.
// The game must be First Light or name its objects the same way.
import assert from "node:assert/strict";
import { createServer as createHttp } from "node:http";
import { mkdirSync, readFileSync } from "node:fs";
import { extname, join, resolve } from "node:path";
import { createServer } from "vite";
import { chromium } from "@playwright/test";

const [folder, out] = process.argv.slice(2);
if (!folder || !out)
  throw new Error("Pass a game folder and an output folder.");
mkdirSync(out, { recursive: true });
const types = { ".html": "text/html", ".js": "text/javascript" };
// Mirrors web_game.rs: the bridge is added only for ?age.
const games = createHttp((request, response) => {
  const url = new URL(request.url, "http://127.0.0.1");
  const path = url.pathname.replace(/^\/token\//, "");
  try {
    let body = path.startsWith(".age/")
      ? readFileSync("src/age/gameBridge.js")
      : readFileSync(join(resolve(folder), path));
    if (url.search === "?age")
      body += '<script type="module" src="/token/.age/bridge.js"></script>';
    response.setHeader("Content-Type", types[extname(path)] ?? "text/plain");
    response.end(body);
  } catch {
    response.writeHead(404).end();
  }
});
await new Promise((done) => games.listen(0, "127.0.0.1", done));
const game = `http://127.0.0.1:${games.address().port}/token/index.html`;
const vite = await createServer({
  logLevel: "error",
  server: { host: "localhost", port: 1445, strictPort: true, hmr: false },
});
await vite.listen();
const browser = await chromium.launch({
  executablePath: process.env.AGE_CHROMIUM,
  args: ["--use-angle=gl", "--ignore-gpu-blocklist"],
});
try {
  const page = await browser.newPage({
    viewport: { width: 1440, height: 900 },
  });
  const errors = [];
  page.on("pageerror", (e) => errors.push(String(e)));
  await page.goto(
    `http://localhost:1445/tests/browser/age-design.html?dark&game=${encodeURIComponent(game)}`,
  );
  const button = (name) => page.getByRole("button", { name, exact: true });
  const shot = (name) => page.screenshot({ path: `${out}/${name}.png` });
  const inGame = async (run, arg) =>
    page
      .frames()
      .find((f) => f.url().startsWith(game))
      .evaluate(run, arg);
  await page.locator(".ag-play").click();
  const frame = page.locator(".ag-game iframe");
  await frame.waitFor();
  const ready = () =>
    page.waitForFunction(() => document.querySelector(".ag-game iframe")) &&
    page.frameLocator(".ag-game iframe").locator("canvas").waitFor();
  await ready();
  await page.waitForTimeout(1500);
  await shot("play");

  // Build pauses the game and hides its own interface.
  await button("Build").click();
  const shield = page.frameLocator(".ag-game iframe").locator("[data-age]");
  await shield.waitFor();
  const start = await inGame(() => AGE_GAME.state().position);
  await page.waitForTimeout(1200);

  // Click the lantern in the middle of the first view.
  const at = async (name) => {
    const box = await frame.boundingBox();
    const point = await inGame((name) => {
      const target = AGE_GAME.scene.getObjectByName(name);
      const at = AGE_GAME.camera.position.clone();
      target.getWorldPosition(at);
      at.y += 1.6;
      at.project(AGE_GAME.camera);
      return [(at.x + 1) / 2, (1 - at.y) / 2];
    }, name);
    return [box.x + point[0] * box.width, box.y + point[1] * box.height];
  };
  await page.mouse.click(...(await at("Lantern 1")));
  const crumbs = page.getByRole("navigation", { name: "Selected object" });
  await crumbs.waitFor();
  const names = await crumbs.getByRole("button").allTextContents();
  assert.match(names[0], /^Lantern \d$/);
  assert.equal(
    await crumbs.getByRole("button").first().getAttribute("aria-pressed"),
    "true",
  );
  await shot("selected");
  if (names.length > 1) {
    await crumbs.getByRole("button").nth(1).click();
    await page.waitForFunction(
      () =>
        document
          .querySelectorAll(".ag-build nav button")[1]
          .getAttribute("aria-pressed") === "true",
    );
    await crumbs.getByRole("button").first().click();
  }
  await button("Move closer").click();
  await page.waitForTimeout(600);
  await shot("closer");

  // Flying moves the view and never the player.
  await shield.focus();
  await page.keyboard.down("w");
  await page.keyboard.down("e");
  await page.waitForTimeout(500);
  await page.keyboard.up("w");
  await page.keyboard.up("e");
  await button("From above").click();
  await page.waitForTimeout(600);
  await shot("above");
  assert.deepEqual(await inGame(() => AGE_GAME.state().position), start);

  // Typing goes to the box, and a restart keeps the view, the object and the text.
  const input = page.getByLabel("Describe the change");
  await input.fill("Make this twice as tall");
  await input.focus();
  const first = await frame.elementHandle();
  await page.evaluate(() => (window.gameRevision = "2"));
  await page.waitForFunction(
    (old) => document.querySelector(".ag-game iframe") !== old,
    first,
  );
  await shield.waitFor();
  await page.waitForTimeout(1500);
  assert.deepEqual(
    await crumbs.getByRole("button").first().textContent(),
    names[0],
  );
  assert.equal(await input.inputValue(), "Make this twice as tall");
  await shot("restarted");
  await page.keyboard.press("Enter");
  const asked = await page.evaluate(() => window.asked);
  console.log(asked);
  assert.ok(asked.startsWith("Make this twice as tall\n"));
  assert.ok(asked.includes(`Object: "${names[0]}"`));
  assert.equal(await input.inputValue(), "");
  // The glow around a lantern is not part of its size.
  const [wide, tall] = asked
    .match(/Size: ([\d.]+), ([\d.]+)/)
    .slice(1)
    .map(Number);
  assert.ok(wide < tall, `box ${wide} x ${tall}`);
  await shot("sent");

  // Leaving gives the game back.
  await button("Build").click();
  await shield.waitFor({ state: "detached" });
  const before = await inGame(() => AGE_GAME.state().position.x);
  await page.keyboard.down("d");
  await page.waitForTimeout(700);
  await page.keyboard.up("d");
  assert.notEqual(await inGame(() => AGE_GAME.state().position.x), before);
  assert.deepEqual(errors, []);
  console.log("PASS");
} finally {
  await browser.close();
  await vite.close();
  games.close();
}
