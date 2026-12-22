// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, it, expect, vi } from "vitest";
import { ask } from "@tauri-apps/plugin-dialog";
import { invoke } from "@tauri-apps/api/core";
import {
  listProjectFiles,
  openInExternalEditor,
  listExternalEditors,
} from "../platform/tauri/fs";
import { GameDesk } from "../app/shell/GameDesk";
import { GameStage } from "./GameStage";
import { inventory, preferredEditor } from "./stageModel";

vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => ({ setTitle: vi.fn() }),
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ ask: vi.fn() }));
vi.mock("../platform/tauri/fs", () => ({
  listExternalEditors: vi.fn(),
  listProjectFiles: vi.fn(),
  openInExternalEditor: vi.fn(),
}));
vi.mock("../features/sessions/ui/DocumentImage", () => ({
  DocumentImage: ({ relative }: { relative: string }) => relative,
}));
vi.mock("./ChangeReview", () => ({
  ChangeReview: ({ cwd }: { cwd: string }) => "Reviewing " + cwd,
}));
const files = [
  "hero.png",
  "Screenshots/level.jpg",
  "game/project.godot",
  "Ridge.uproject",
  "level.tscn",
  "Binaries/tmp.png",
  "sound.wav",
].map((relative) => ({
  relative,
  path: "/game/" + relative,
  name: relative.split("/").pop()!,
}));
let root: Root, host: HTMLDivElement;
const editors = [
  { id: "code", name: "VS Code" },
  { id: "zed", name: "Zed" },
];
const props = {
  cwd: "/game",
  recent: [],
  history: [],
  busy: new Set<string>(),
  approvals: new Set<string>(),
  openFolder: vi.fn(),
  selectFolder: vi.fn(),
  newSession: vi.fn(),
  selectSession: vi.fn(),
  settings: vi.fn(),
};
beforeEach(async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  localStorage.clear();
  vi.clearAllMocks();
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
  vi.mocked(listProjectFiles).mockResolvedValue(files);
  vi.mocked(listExternalEditors).mockResolvedValue(editors);
  vi.mocked(openInExternalEditor).mockResolvedValue();
  await act(async () => root.render(createElement(GameStage, props)));
});
afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
  vi.unstubAllGlobals();
});
async function click(text: string) {
  const button = [...host.querySelectorAll("button")].find(
    (el) => el.textContent === text || el.title === text,
  )!;
  await act(async () => button.click());
}
async function choose(label: string, value: string) {
  const trigger = host.querySelector<HTMLButtonElement>(
    'button[aria-label^="' + label + ':"]',
  )!;
  await act(async () => trigger.click());
  const option = [
    ...document.body.querySelectorAll<HTMLButtonElement>('[role="option"]'),
  ].find((el) => el.textContent?.includes(value))!;
  await act(async () => option.click());
}
it("groups game files and prioritizes captured frames", () => {
  const index = inventory(files);
  expect(index.images.map((f) => f.relative)).toEqual([
    "Screenshots/level.jpg",
    "hero.png",
  ]);
  expect(index.manifests.length).toBe(2);
  expect(index.scenes[0].name).toBe("level.tscn");
});
it("reviews this checkout and returns to the selected preview", async () => {
  await click("Assets");
  await click("Screenshots/level.jpg");
  expect(host.querySelector(".ag-caption")?.textContent).toBe(
    "Screenshots/level.jpg",
  );
  await click("Review changes");
  expect(host.textContent).toContain("Reviewing /game");
  await click("Review changes");
  expect(host.querySelector(".ag-caption")?.textContent).toBe(
    "Screenshots/level.jpg",
  );
});
it("hands the current checkout to the preferred installed IDE", async () => {
  await choose("Preferred IDE", "Zed");
  await click("Open in IDE");
  expect(openInExternalEditor).toHaveBeenCalledWith("zed", "/game");
  expect(localStorage.getItem("age.preferredEditor")).toBe("zed");
  expect(preferredEditor(editors, "missing")).toEqual(editors[0]);
});
it("launches only the selected manifest after confirmation", async () => {
  vi.mocked(ask).mockResolvedValueOnce(false).mockResolvedValueOnce(true);
  await click("Play");
  expect(invoke).not.toHaveBeenCalled();
  await choose("Game manifest", "Ridge.uproject");
  await click("Play");
  expect(invoke).toHaveBeenCalledWith("play_game", {
    cwd: "/game",
    manifest: "Ridge.uproject",
  });
});

it("keeps previews out of the initial session and after closing review", async () => {
  expect(host.querySelector(".ag-viewport, .ag-strip")).toBeNull();
  await click("Review changes");
  await click("Review changes");
  expect(host.querySelector(".ag-viewport")).toBeNull();
  await click("Assets");
  expect(host.querySelector(".ag-strip")).not.toBeNull();
  await click("Assets");
  expect(host.querySelector(".ag-viewport")).toBeNull();
});

it("shares a single rail and panel across team pages, previews and Git review", async () => {
  await act(async () =>
    root.render(
      createElement(GameDesk, {
        enabled: true,
        cwd: "/game",
        selectFolder: vi.fn(),
        gameActive: true,
        onGame: vi.fn(),
        onTools: vi.fn(),
        children: createElement(GameStage, props),
      }),
    ),
  );
  const rail = host.querySelector(".ag-rail");
  expect(rail?.querySelector('[aria-label="Tasks"]')).toBeTruthy();
  expect(host.querySelector(".mk-panel")).toBeNull();
  await click("Assets");
  await click("Screenshots/level.jpg");
  await click("Tasks");
  expect(host.querySelector(".ag-center .mk-panel")).toBeTruthy();
  expect(host.querySelector(".ag-viewport")).toBeNull();
  expect(host.querySelector(".ag-rail")).toBe(rail);
  await act(async () => {
    window.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape" }));
  });
  expect(host.querySelector(".ag-caption")?.textContent).toBe(
    "Screenshots/level.jpg",
  );
  await act(async () => {
    window.dispatchEvent(
      new KeyboardEvent("keydown", { key: "k", ctrlKey: true, shiftKey: true }),
    );
  });
  expect(host.querySelector(".mk-panel")).toBeTruthy();
  await click("Review changes");
  expect(host.querySelector(".mk-panel")).toBeNull();
  expect(host.textContent).toContain("Reviewing /game");
  await click("Overview");
  await click("Assets");
  expect(host.querySelector(".mk-panel")).toBeNull();
  expect(host.querySelector(".ag-viewport")).toBeTruthy();
});

it("plays a browser game inside AGE and restarts it when files change", async () => {
  await act(async () => root.unmount());
  vi.useFakeTimers();
  try {
    let revision = "a";
    vi.mocked(invoke).mockImplementation(async (command) =>
      command === "web_game_open"
        ? { name: "Dawn", url: "http://127.0.0.1:9/token/index.html" }
        : revision,
    );
    vi.mocked(listProjectFiles).mockResolvedValue([
      {
        relative: "age.game.json",
        path: "/game/age.game.json",
        name: "age.game.json",
      },
    ] as Awaited<ReturnType<typeof listProjectFiles>>);
    root = createRoot(host);
    await act(async () => root.render(createElement(GameStage, props)));
    await click("Launch age.game.json");
    const frame = () => host.querySelector("iframe");
    expect(ask).not.toHaveBeenCalled();
    expect(invoke).toHaveBeenCalledWith("web_game_open", {
      cwd: "/game",
      manifest: "age.game.json",
    });
    expect(frame()?.getAttribute("src")).toBe(
      "http://127.0.0.1:9/token/index.html?age",
    );
    expect(frame()?.getAttribute("sandbox")).not.toContain("top-navigation");
    const first = frame();
    const tick = () => act(async () => vi.advanceTimersByTimeAsync(1000));
    await tick();
    expect(frame()).toBe(first);
    revision = "b";
    await tick();
    expect(frame()).toBe(first);
    await tick();
    expect(frame()).not.toBe(first);
    await click("Assets");
    expect(frame()).toBeNull();
    await click("Launch age.game.json");
    await click("Close game");
    expect(frame()).toBeNull();
    expect(host.querySelector(".ag-strip")).not.toBeNull();
  } finally {
    vi.mocked(invoke).mockReset();
    vi.useRealTimers();
  }
});

it("recognises browser games without mistaking websites for them", () => {
  const list = (...names: string[]) =>
    inventory(
      names.map((relative) => ({
        relative,
        path: "/g/" + relative,
        name: relative.split("/").pop()!,
      })) as Parameters<typeof inventory>[0],
    ).manifests.map((f) => f.relative);
  expect(list("index.html", "main.js")).toEqual(["index.html"]);
  expect(list("index.html", "age.game.json")).toEqual(["age.game.json"]);
  expect(list("index.html", "package.json")).toEqual([]);
  expect(list("index.html", "project.godot")).toEqual(["project.godot"]);
  expect(list("docs/index.html")).toEqual([]);
});
