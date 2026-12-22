// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { buildUnifiedFile } from "../features/source-control/model/unifiedDiff";
import { ChangeReview } from "./ChangeReview";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("../features/source-control/model/diffWorker", () => ({
  prepareUnifiedDiff: async (a: string, b: string) => buildUnifiedFile(a, b),
}));
vi.mock("../features/files/editor/syntaxTokens", () => ({
  highlightDiffFile: async () => null,
}));

let host: HTMLDivElement;
let root: Root;
const close = vi.fn();
const request = vi.mocked(invoke);
const index = {
  branch: "feat/sprint",
  files: [
    {
      path: "/game/Player.cpp",
      relative: "Player.cpp",
      status: "modified",
      staged: true,
      unstaged: true,
    },
  ],
};
beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});
afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
  vi.resetAllMocks();
  vi.unstubAllGlobals();
});
const render = (cwd = "/game") =>
  act(async () =>
    root.render(createElement(ChangeReview, { cwd, onClose: close })),
  );
const click = (name: string) =>
  act(async () =>
    host
      .querySelector<HTMLButtonElement>(`button[aria-label="${name}"]`)!
      .click(),
  );
const code = () =>
  [...host.querySelectorAll("[data-diff-code]")].map(
    (line) => line.textContent,
  );

it("reviews the index and working tree independently without write actions", async () => {
  request
    .mockResolvedValueOnce(index)
    .mockResolvedValueOnce({ original: "420", current: "600" })
    .mockResolvedValueOnce({ original: "600", current: "720" })
    .mockResolvedValueOnce({ original: "420", current: "600" });
  await render();
  expect(host.textContent).toContain("feat/sprint");
  expect(code()).toEqual(["420", "600"]);
  expect(
    host.querySelector('[aria-label^="Stage "], [aria-label^="Discard "]'),
  ).toBeNull();
  await click("Next change");
  expect(code()).toEqual(["600", "720"]);
  expect(request).toHaveBeenLastCalledWith("git_file_diff", {
    cwd: "/game",
    relative: "Player.cpp",
    staged: false,
  });
  await act(async () =>
    host
      .querySelector<HTMLButtonElement>('button[aria-label^="Changed file:"]')!
      .click(),
  );
  await act(async () =>
    [...document.body.querySelectorAll<HTMLButtonElement>('[role="option"]')]
      .find((option) => option.textContent === "Staged · Player.cpp")!
      .click(),
  );
  expect(request).toHaveBeenLastCalledWith("git_file_diff", {
    cwd: "/game",
    relative: "Player.cpp",
    staged: true,
  });
  expect(code()).toEqual(["420", "600"]);
  await click("Close review");
  expect(close).toHaveBeenCalledOnce();
});

it("reports errors and recovers on refresh", async () => {
  request
    .mockRejectedValueOnce("Offline")
    .mockResolvedValueOnce(index)
    .mockRejectedValueOnce("File unavailable")
    .mockResolvedValueOnce({ ...index, files: [] });
  await render("~");
  expect(request).not.toHaveBeenCalled();
  await render();
  expect(host.querySelector('[role="alert"]')?.textContent).toBe("Offline");
  await click("Refresh changes");
  expect(host.querySelector('[role="alert"]')?.textContent).toBe(
    "File unavailable",
  );
  await click("Refresh changes");
  expect(host.textContent).toContain("No local changes");
});

it("ignores an old file response after switching games", async () => {
  let resolve!: (result: unknown) => void;
  request
    .mockResolvedValueOnce(index)
    .mockReturnValueOnce(
      new Promise((done) => {
        resolve = done;
      }),
    )
    .mockResolvedValueOnce({ ...index, branch: "terrain" })
    .mockResolvedValueOnce({ binary: true });
  await render();
  expect(host.textContent).toContain("Loading diff");
  await render("/second");
  await act(async () => resolve({ original: "420", current: "600" }));
  expect(host.textContent).toContain("Binary file changed");
  expect(host.textContent).toContain("terrain");
  expect(code()).toEqual([]);
});
