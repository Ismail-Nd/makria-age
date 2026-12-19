// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { beforeEach, afterEach, it, expect, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { ask, open } from "@tauri-apps/plugin-dialog";
import { useGameRepository } from "./useGameRepository";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ ask: vi.fn(), open: vi.fn() }));
const checkout = { root: "/games/harbor", github: "team/harbor" };
const defaults = {
  project: "one",
  member: "me",
  admin: true,
  cwd: "/other",
  busy: false,
  select: vi.fn(),
  update: vi.fn(),
};
type Options = Parameters<typeof useGameRepository>[0];
function Subject(props: Options) {
  const link = useGameRepository(props);
  return createElement("div", { "data-mismatch": link.mismatch }, link.panel);
}
let root: Root, host: HTMLDivElement;
async function render(props: Partial<Options> = {}) {
  await act(async () =>
    root.render(createElement(Subject, { ...defaults, ...props })),
  );
}
async function click(label: string) {
  const button = [...host.querySelectorAll("button")].find(
    (b) => b.textContent === label,
  );
  expect(button).toBeTruthy();
  await act(async () => button!.click());
}
beforeEach(async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  localStorage.clear();
  vi.resetAllMocks();
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
  vi.mocked(open).mockResolvedValue(checkout.root);
  vi.mocked(invoke).mockResolvedValue(checkout);
  await render();
});
afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
  localStorage.clear();
  vi.unstubAllGlobals();
});
it("remembers and restores only the member's own project folder", async () => {
  await click("Choose folder");
  expect(defaults.select).toHaveBeenCalledWith(checkout.root);
  expect(defaults.update).not.toHaveBeenCalled();
  await render({ cwd: checkout.root });
  expect(host.textContent).toContain("Active checkout");
  await render({ member: "someone" });
  expect(host.textContent).not.toContain(checkout.root);
  await render({ project: "two" });
  expect(host.textContent).not.toContain(checkout.root);
  await render();
  expect(defaults.select).toHaveBeenCalledTimes(2);
  await click("Unlink folder");
  await render({ project: "two" });
  await render();
  expect(defaults.select).toHaveBeenCalledTimes(2);
  expect(defaults.update).not.toHaveBeenCalled();
});
it("requires confirmation and shares only the verified origin slug", async () => {
  await click("Choose folder");
  vi.mocked(ask).mockResolvedValueOnce(false).mockResolvedValue(true);
  await click("Share team/harbor with team");
  expect(defaults.update).not.toHaveBeenCalled();
  await click("Share team/harbor with team");
  expect(defaults.update.mock.calls).toEqual([["team/harbor"]]);
  vi.mocked(invoke).mockResolvedValueOnce({
    ...checkout,
    github: "other/project",
  });
  await click("Share team/harbor with team");
  expect(defaults.update).toHaveBeenCalledTimes(1);
  await render({ admin: false });
  expect(host.textContent).not.toContain("Share team/harbor");
});
it("rejects wrong origins and recovers when the chosen origin matches", async () => {
  await render({ shared: "team/game", admin: false });
  await click("Choose folder");
  expect(host.textContent).toContain("Choose a checkout");
  expect(defaults.select).not.toHaveBeenCalled();
  expect(localStorage.length).toBe(0);
  vi.mocked(invoke).mockResolvedValueOnce({ ...checkout, github: "Team/Game" });
  await click("Choose folder");
  expect(defaults.select).toHaveBeenCalledWith(checkout.root);
  expect(host.textContent).not.toContain("Remove team link");
});
it("keeps local-only links private, handles cancelled picks and missing folders", async () => {
  vi.mocked(open).mockResolvedValueOnce(null);
  await click("Choose folder");
  expect(invoke).not.toHaveBeenCalled();
  vi.mocked(invoke).mockResolvedValueOnce({ ...checkout, github: null });
  await click("Choose folder");
  expect(host.textContent).not.toContain("Share ");
  await render({ project: "two" });
  vi.mocked(invoke).mockRejectedValueOnce("Missing checkout");
  await render();
  expect(host.textContent).toContain("Missing checkout");
  expect(defaults.select).toHaveBeenCalledTimes(1);
  await click("Open linked folder");
  expect(defaults.select).toHaveBeenCalledTimes(2);
});
it("discards an inspection that finishes after the project changes", async () => {
  let resolve!: (value: unknown) => void;
  vi.mocked(invoke).mockReturnValueOnce(
    new Promise((done) => {
      resolve = done;
    }),
  );
  await click("Choose folder");
  await render({ project: "two" });
  await act(async () => resolve(checkout));
  expect(defaults.select).not.toHaveBeenCalled();
  expect(localStorage.length).toBe(0);
});

it("clones a team project, verifies the origin and scopes future auto-clones to the approved owner", async () => {
  const opts = { profile: "designer", shared: "team/harbor" };
  await render(opts);
  vi.mocked(open).mockResolvedValue("/games");
  vi.mocked(invoke).mockImplementation(async (command, args) => {
    if (command === "clone_repo")
      return (args as { url: string }).url.includes("ridge")
        ? "/games/ridge"
        : checkout.root;
    return (args as { cwd: string }).cwd === "/games/ridge"
      ? { root: "/games/ridge", github: "team/ridge" }
      : checkout;
  });
  const boxes = host.querySelectorAll<HTMLInputElement>(
    'input[type="checkbox"]',
  );
  await act(async () => boxes[1].click());
  await click("Clone repository");
  expect(invoke).toHaveBeenCalledWith("clone_repo", {
    url: "https://github.com/team/harbor.git",
    parent: "/games",
  });
  expect(defaults.select).toHaveBeenCalledWith(checkout.root);
  await render({ ...opts, project: "two", shared: "elsewhere/ridge" });
  expect(host.textContent).not.toContain("Stop auto-cloning");
  await render({ ...opts, project: "three", shared: "team/ridge" });
  await act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 20));
  });
  expect(defaults.select).toHaveBeenCalledWith("/games/ridge");
  expect(open).toHaveBeenCalledTimes(1);
  await click("Stop auto-cloning from team");
  await render({ ...opts, project: "four" });
  expect(host.textContent).not.toContain("Stop auto-cloning");
});

it("cancels a push without sending commits and supports receive-only sync", async () => {
  const opts = { shared: checkout.github, cwd: checkout.root };
  await render(opts);
  await click("Link current folder");
  vi.mocked(invoke).mockImplementation(async (command) =>
    command === "game_branch" ? "main" : "updated",
  );
  vi.mocked(ask).mockResolvedValueOnce(false);
  await click("Push commits");
  expect(invoke).not.toHaveBeenCalledWith("game_sync", expect.anything());
  await click("Get updates");
  expect(invoke).toHaveBeenCalledWith("game_sync", {
    cwd: checkout.root,
    repo: checkout.github,
    branch: "main",
    push: false,
    create: false,
  });
  expect(host.textContent).toContain("Received commits");
  vi.mocked(ask).mockResolvedValueOnce(true);
  await click("Push commits");
  expect(invoke).toHaveBeenLastCalledWith(
    "game_sync",
    expect.objectContaining({ push: true, create: true }),
  );
});

it("pins automatic pushes to the approved branch and pauses while an agent works", async () => {
  const opts = { shared: checkout.github, cwd: checkout.root };
  await render(opts);
  await click("Link current folder");
  vi.mocked(invoke).mockImplementation(async (command) =>
    command === "game_branch" ? "world" : "pushed",
  );
  vi.mocked(ask).mockResolvedValue(true);
  vi.useFakeTimers();
  const ticks = () =>
    vi.mocked(invoke).mock.calls.filter(([cmd]) => cmd === "game_sync");
  const minute = async () =>
    act(async () => {
      await vi.advanceTimersByTimeAsync(60000);
    });
  try {
    await click("Enable auto-sync");
    expect(ticks()).toHaveLength(1);
    expect(ticks()[0][1]).toMatchObject({
      push: true,
      create: false,
      branch: "world",
    });
    await render({ ...opts, paused: true });
    await minute();
    expect(ticks()).toHaveLength(1);
    await render(opts);
    await minute();
    expect(ticks()).toHaveLength(2);
    await click("Stop auto-sync");
    await minute();
    expect(ticks()).toHaveLength(2);
    await click("Enable auto-sync");
    await render({ ...opts, project: "two" });
    await minute();
    expect(ticks()).toHaveLength(3);
  } finally {
    vi.useRealTimers();
  }
});
