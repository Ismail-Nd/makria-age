// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, onTestFinished, vi } from "vitest";
import { RunChanges, type RunChange } from "./RunChanges";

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
