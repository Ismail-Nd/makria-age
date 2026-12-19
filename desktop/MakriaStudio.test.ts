// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vitest";
import { MakriaStudio } from "./MakriaStudio";
import { invoke } from "@tauri-apps/api/core";
vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/window", () => ({
  getCurrentWindow: () => ({ setTitle: vi.fn() }),
}));
it("switches between desktop production and coding without losing a draft", async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const requests = vi.mocked(invoke);
  requests.mockImplementation(async (_, args) => {
    const { path } = args as { path: string };
    if (path === "login" || path === "logout") return true;
    if (path === "projects")
      return [
        { id: "game", name: "Dawn Ridge", description: "A mountain city" },
      ];
    if (path === "projects/game/desk")
      return {
        member: "me",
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
    await act(async () =>
      root.render(
        createElement(MakriaStudio, {
          standalone: false,
          children: createElement("textarea", { id: "editor" }),
        }),
      ),
    );
    const input = host.querySelector<HTMLInputElement>("input")!;
    input.value = "designer";
    await act(async () => host.querySelector("form")!.requestSubmit());
    expect(host.querySelector("h1")?.textContent).toBe("Dawn Ridge");
    await click("Reviews");
    expect(host.textContent).toContain("Independent review required");
    expect(host.querySelector("script")).toBeNull();
    expect(host.querySelector("iframe")).toBeNull();
    await click("Development");
    host.querySelector<HTMLTextAreaElement>("#editor")!.value = "draft";
    await click("Tasks");
    expect(host.textContent).toContain("New task");
    await click("Development");
    expect(host.querySelector<HTMLTextAreaElement>("#editor")!.value).toBe(
      "draft",
    );
  } finally {
    await act(async () => root.unmount());
    host.remove();
    vi.unstubAllGlobals();
  }
});
