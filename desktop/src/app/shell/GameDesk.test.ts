// @vitest-environment happy-dom
import { act, createElement, useContext } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import { WorkspacePanels } from "../../age/WorkspacePanels";
import { GameDesk } from "./GameDesk";
import { invoke } from "@tauri-apps/api/core";
vi.mock("@tauri-apps/plugin-dialog", () => ({ ask: async () => true }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => ({ setTitle: vi.fn() }),
}));
function Panels() {
  const workspace = useContext(WorkspacePanels)!;
  return createElement(
    "div",
    null,
    workspace.navigation,
    workspace.panel,
    createElement("textarea", { "aria-label": "Agent draft" }),
  );
}
function TestWorkspace() {
  return createElement(GameDesk, {
    children: createElement(Panels),
    enabled: true,
    cwd: "/game",
    selectFolder: vi.fn(),
    gameActive: true,
    onGame: vi.fn(),
    onTools: vi.fn(),
    blocks: [
      {
        id: "plan",
        role: "plan",
        text: "# **Forest** &amp; sky\nBuild a lookout.",
      },
    ],
  });
}
it("shares an edited plan only after confirmation and enforces independent review", async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const requests = vi.mocked(invoke);
  let repo: string | null = null;
  requests.mockImplementation(async (command, args) => {
    if (command === "inspect_game_repository")
      return { root: "/game", github: "studio/ridge" };
    const { path } = args as { path: string };
    if (path === "login" || path === "logout") return true;
    if (path === "projects/game/repository") {
      repo = "studio/ridge";
      return { game_repo: repo };
    }
    if (path === "projects/game/tasks") return {};
    if (path === "projects")
      return [
        { id: "game", name: "Dawn Ridge", description: "A mountain city" },
      ];
    if (path === "projects/game/desk")
      return {
        member: "me",
        game_repo: repo,
        permissions: ["project.admin"],
        members: [],
        roles: [],
        agents: [],
        tasks: [],
        runs: [],
        activity: [],
        docs: [
          {
            id: "doc",
            version: 1,
            title: "Sky",
            status: "proposed",
            agentOwner: "me",
            body: "<script>unsafe()</script>",
          },
        ],
      };
    throw new Error(path);
  });
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const click = async (label: string) => {
    await act(async () => {
      host
        .querySelector<HTMLButtonElement>('button[aria-label="' + label + '"]')!
        .click();
    });
  };
  try {
    await act(async () => root.render(createElement(TestWorkspace)));
    expect(host.querySelector('[aria-label="Plan to task"]')).toBeNull();
    expect(host.textContent).not.toContain("Game desk");
    const draft = host.querySelector<HTMLTextAreaElement>(
      '[aria-label="Agent draft"]',
    )!;
    draft.value = "Work in progress";
    await click("Overview");
    const input = host.querySelector<HTMLInputElement>("input")!;
    input.value = "designer";
    await act(async () => host.querySelector("form")!.requestSubmit());
    expect(host.querySelector("h1")?.textContent).toBe("Dawn Ridge");
    const repoAction = async (text: string) => {
      const action = [...host.querySelectorAll(".mk-repository button")].find(
        (button) => button.textContent === text,
      ) as HTMLButtonElement;
      await act(async () => action.click());
    };
    await repoAction("Link current folder");
    expect(host.textContent).toContain("Active checkout");
    expect(repo).toBeNull();
    await repoAction("Share studio/ridge with team");
    expect(requests).toHaveBeenCalledWith("makria_request", {
      path: "projects/game/repository",
      method: "PATCH",
      body: { expected: null, game_repo: "studio/ridge" },
    });
    expect(host.textContent).toContain("Team · studio/ridge");
    await click("Reviews");
    expect(host.textContent).toContain("Independent review required");
    expect(host.querySelector("script")).toBeNull();
    expect(host.querySelector("iframe")).toBeNull();
    await click("Tasks");
    expect(host.querySelector('[aria-label="Filter tasks"]')).toBeTruthy();
    await click("Close panel");
    expect(host.querySelector(".mk-panel")).toBeNull();
    expect(host.querySelector('[aria-label="Agent draft"]')).toBe(draft);
    expect(draft.value).toBe("Work in progress");
    await click("Plan to task");
    const title = host.querySelector<HTMLInputElement>('[name="title"]')!;
    expect(title.value).toBe("**Forest** & sky");
    expect(
      host.querySelector<HTMLTextAreaElement>('[name="description"]')!.value,
    ).toContain("Build a lookout.");
    const shared = () =>
      requests.mock.calls.filter(
        ([, args]) => (args as { path: string }).path === "projects/game/tasks",
      );
    expect(shared()).toHaveLength(0);
    title.value = "Forest lookout";
    await act(async () => title.form!.requestSubmit());
    expect(shared()).toHaveLength(1);
    expect(shared()[0][1]).toMatchObject({
      method: "POST",
      body: { title: "Forest lookout" },
    });
  } finally {
    await act(async () => root.unmount());
    host.remove();
    localStorage.clear();
    vi.unstubAllGlobals();
  }
});
