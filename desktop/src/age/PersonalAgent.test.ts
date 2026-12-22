// @vitest-environment happy-dom
import { act, createElement, type ReactElement } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, onTestFinished, vi } from "vitest";
import {
  AgentFields,
  agentSettings,
  RunContextView,
  type AgentConfig,
  type RunContext,
} from "./PersonalAgent";

const agent: AgentConfig = {
  id: "agent",
  handle: "tide",
  owner: "alice",
  status: "paused",
  version: 3,
  instructions: "Prefer calm water",
  tools: ["read_artifact"],
  harness_preference: ["claude_code"],
  writable_paths: ["scenes/world/**"],
  subscriptions: ["document.changed"],
  limits: { max_turns: 12, max_wall_minutes: 9 },
};
const context: RunContext = {
  attempt: 2,
  status: "failed",
  config_version: 3,
  limits: agent.limits,
  started_at: "2026-01-01T10:00:00Z",
  ended_at: null,
  deadline: "2026-01-01T10:09:00Z",
  sources: [
    {
      how: "given",
      kind: "document",
      ref_id: "a",
      version: 2,
      title: "W-1 Tides",
      note: "Shortened to 5 of 9 characters",
    },
    {
      how: "opened",
      kind: "document",
      ref_id: "b",
      version: 1,
      title: "W-2 Moon",
      note: "",
    },
  ],
  denials: [{ at: "2026-01-01T10:01:00Z", tool: "ask_owner" }],
};

async function render(element: ReactElement) {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const form = document.body.appendChild(document.createElement("form"));
  const root = createRoot(form);
  onTestFinished(() => {
    act(() => root.unmount());
    form.remove();
    vi.unstubAllGlobals();
  });
  await act(async () => root.render(element));
  return form;
}

it("saves unchanged settings exactly as they were", async () => {
  const form = await render(createElement(AgentFields, { agent }));
  const data = new FormData(form);
  expect(agentSettings(data)).toEqual({
    instructions: agent.instructions,
    harness_preference: agent.harness_preference,
    tools: agent.tools,
    subscriptions: agent.subscriptions,
    limits: agent.limits,
  });
  expect(data.get("agent_status")).toBe("paused");
  expect(form.textContent).toContain("scenes/world/**");
});

it("starts a new agent with every tool and no pause control", async () => {
  const form = await render(createElement(AgentFields, {}));
  const settings = agentSettings(new FormData(form));
  expect(settings.tools).toHaveLength(6);
  // Starting work without a click is a choice.
  expect(settings.subscriptions).toEqual([]);
  expect(settings.limits).toEqual({ max_turns: 40, max_wall_minutes: 30 });
  expect(form.textContent).not.toContain("Active");
});

it("can remove every tool", async () => {
  const form = await render(createElement(AgentFields, { agent }));
  form
    .querySelectorAll<HTMLInputElement>('input[name="tools"]')
    .forEach((box) => (box.checked = false));
  expect(agentSettings(new FormData(form)).tools).toEqual([]);
});

it("shows what a run was given, opened and refused", async () => {
  const view = await render(createElement(RunContextView, { context }));
  const text = view.textContent!;
  expect(text).toContain("Attempt 2 · settings version 3 · 9 minute limit");
  expect(text).toMatch(
    /Given to the agent.*W-1 Tides.*version 2 · Shortened to 5 of 9/,
  );
  expect(text).toMatch(/Opened by the agent.*W-2 Moon/);
  expect(text).toMatch(/Refused.*Ask you questions.*Not allowed/);
});

it("leaves out empty sections", async () => {
  const view = await render(
    createElement(RunContextView, {
      context: { ...context, sources: [], denials: [] },
    }),
  );
  expect(view.textContent).not.toMatch(/Given|Opened|Refused/);
});
