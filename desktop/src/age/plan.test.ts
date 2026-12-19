import { it, expect } from "vitest";
import { latestBrief, codexSteps } from "./plan";

it("turns Codex progress into a task without unrelated chat content", () => {
  const items = codexSteps([
    null,
    { step: " " },
    { step: "Block out", status: "completed" },
    { step: "Test lighting", status: "inProgress" },
  ]);
  expect(
    latestBrief([
      { id: "t", role: "tasks", text: "private", taskList: { items } },
    ]),
  ).toEqual({
    title: "Test lighting",
    description: "- [x] Block out\n- [ ] Test lighting",
  });
});
it("ignores unfinished and stale plans", () => {
  expect(
    latestBrief([
      { id: "1", role: "plan", text: "old" },
      { id: "2", role: "user", text: "next" },
      { id: "3", role: "plan", text: "partial", streaming: true },
    ]),
  ).toBeUndefined();
});
it("keeps tagged assistant text out of editable drafts until parsed", () => {
  const tagged =
    "Private\n<proposed_plan>\n# Level design\n</proposed_plan>\nPrivate";
  expect(latestBrief([{ id: "4", role: "assistant", text: tagged }])).toEqual({
    tagged,
  });
});
