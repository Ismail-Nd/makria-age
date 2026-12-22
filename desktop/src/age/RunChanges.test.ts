// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, onTestFinished, vi } from "vitest";
import { ChangeHistory, RunChanges, type RunChange } from "./RunChanges";

const change = (patch: Partial<RunChange>): RunChange => ({
  run_id: "run",
  title: "Calm water",
  agent: "tide",
  owner: "alice",
  status: "pending",
  run_status: "submitted",
  branch: "age/run-1",
  head_commit: "b".repeat(40),
  files: [{ path: "scenes/sea.tscn", change: "modified", binary: false }],
  checks: [{ name: "unit", status: "passed" }],
  ...patch,
});
// A unified diff viewer would read these content lines as file headers.
const diff = "--- a/x\n+++ b/x\n@@ -1 +1 @@\n--- hidden\n+++ <b>added</b>\n";

async function render(
  item: RunChange,
  member: string,
  canReview = true,
  text = diff,
) {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const host = document.body.appendChild(document.createElement("div"));
  const root = createRoot(host);
  onTestFinished(() => {
    act(() => root.unmount());
    host.remove();
    vi.unstubAllGlobals();
  });
  const onDecide = vi.fn();
  await act(async () =>
    root.render(
      createElement(RunChanges, {
        changes: [item],
        member,
        canReview,
        busy: false,
        loadChange: async () => ({
          diff: text,
          checks: [{ name: "unit", output: "ran 4 tests" }],
        }),
        onDecide,
      }),
    ),
  );
  const buttons = () =>
    [...host.querySelectorAll("button")].map((b) => b.textContent);
  const details = host.querySelector("details")!;
  const open = () =>
    act(async () => {
      details.open = true;
      details.dispatchEvent(new Event("toggle"));
    });
  return { host, buttons, open, onDecide };
}

it("shows the exact diff before a decision is possible", async () => {
  const { host, open, onDecide } = await render(change({}), "bob");
  const approve = host.querySelector("button")!;
  expect(approve.disabled).toBe(true);
  await open();
  expect(host.querySelector("[aria-label=Diff]")!.textContent).toBe(diff);
  expect(host.querySelector("b")).toBeNull();
  expect(host.textContent).toContain("ran 4 tests");
  await act(async () => approve.click());
  expect(onDecide).toHaveBeenCalledWith(
    expect.objectContaining({ head_commit: "b".repeat(40) }),
    "approve",
  );
});

it("shows characters that hide or reorder text", async () => {
  const { host, open } = await render(
    change({}),
    "bob",
    true,
    "+a\u202eb\u200bc\td\r\n",
  );
  await open();
  expect(host.querySelector("[aria-label=Diff]")!.textContent).toBe(
    "+a⟨U+202E⟩b⟨U+200B⟩c\td⟨U+000D⟩\n",
  );
});

it("offers no decision to the agent's owner or without permission", async () => {
  const own = await render(change({}), "alice");
  expect(own.buttons()).toEqual([]);
  expect(own.host.textContent).toContain("Independent review required");
  expect((await render(change({}), "bob", false)).buttons()).toEqual([]);
});

it("never presents a failed check as approvable", async () => {
  const checks = [{ name: "unit", status: "failed" }];
  const { host, buttons } = await render(
    change({ checks, run_status: "failed" }),
    "bob",
  );
  expect(host.textContent).toContain("Checks failed");
  expect(buttons()).toEqual(["Reject"]);
});

it("traces a merged change and offers the next step to the right person", async () => {
  const onOpen = vi.fn();
  const show = async (item: RunChange, member: string, canMerge = true) => {
    vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
    const host = document.body.appendChild(document.createElement("div"));
    const root = createRoot(host);
    onTestFinished(() => {
      act(() => root.unmount());
      host.remove();
      vi.unstubAllGlobals();
    });
    await act(async () =>
      root.render(
        createElement(ChangeHistory, {
          changes: [item],
          member,
          canMerge,
          command: "runner",
          onOpen,
        }),
      ),
    );
    return host;
  };
  const approved = change({
    status: "approved",
    task_id: "t",
    task_key: "MKR-1",
    repo: "studio/harbor",
    reviewer: "Bob",
  });
  expect((await show(approved, "alice")).textContent).toContain(
    "runner publish run",
  );
  expect((await show(approved, "bob")).textContent).not.toContain("runner ");

  const integration = {
    pull_request: 7,
    checks: [{ name: "build", result: "failed" }],
    passed: false,
    checked_at: null as string | null,
    merge_commit: null,
  };
  const fresh = await show({ ...approved, integration }, "bob");
  expect(fresh.textContent).toContain("Pull request open");
  for (const stale of [{ superseded: true }, { outdated: true }])
    expect(
      (await show({ ...approved, ...stale }, "alice")).textContent,
    ).not.toContain("runner ");
  integration.checked_at = "2026-12-22T10:00:00Z";
  const published = { ...approved, integration };
  expect((await show(published, "bob")).textContent).toContain(
    "runner integrate run",
  );
  for (const host of [
    await show(published, "alice"),
    await show(published, "bob", false),
  ]) {
    expect(host.textContent).toContain("Checks failed");
    expect(host.textContent).not.toContain("runner ");
  }

  const merged = await show(
    {
      ...approved,
      integration: {
        ...integration,
        passed: true,
        checks: [{ name: "build", result: "passed" }],
        merge_commit: "d".repeat(40),
      },
    },
    "bob",
  );
  for (const part of [
    "Merged",
    "Task: MKR-1 Calm water",
    "Commit: " + "b".repeat(40),
    "Review: approved by Bob",
    "Pull request: studio/harbor #7",
    "Check: build: passed",
    "Merge: " + "d".repeat(40),
  ])
    expect(merged.textContent).toContain(part);
  expect(merged.textContent).not.toContain("runner ");
  await act(async () => merged.querySelector("button")!.click());
  expect(onOpen).toHaveBeenCalledWith(
    "https://github.com/studio/harbor/pull/7",
  );
});
