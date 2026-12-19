import type { Block, TaskListItem } from "../features/sessions/model/session";
import type { TurnPlanUpdatedNotification } from "./codex/TurnPlanUpdatedNotification";
import { normalizeTaskListStatus } from "../features/sessions/model/taskList";
import { proposedPlanTitle } from "./t3/proposedPlanText";

// Check the wire data before projecting it into the editor's session model.
export function codexSteps(raw: unknown[]): TaskListItem[] {
  type Step = TurnPlanUpdatedNotification["plan"][number];
  const states: Record<Step["status"], TaskListItem["status"]> = {
    inProgress: "in_progress",
    pending: "pending",
    completed: "completed",
  };
  return raw.flatMap((entry): TaskListItem[] => {
    if (!entry || typeof entry !== "object") return [];
    const { step, status } = entry as Partial<Record<keyof Step, unknown>>;
    if (typeof step !== "string" || !step.trim()) return [];
    return [
      {
        text: step,
        status:
          status === "inProgress" ||
          status === "pending" ||
          status === "completed"
            ? states[status]
            : normalizeTaskListStatus(
                typeof status === "string" ? status : undefined,
              ),
      },
    ];
  });
}

export type Brief = { title: string; description: string };
export function authoredBrief(text: string): Brief {
  return {
    title: proposedPlanTitle(text) || "Game development plan",
    description: text,
  };
}
export function latestBrief(
  blocks: readonly Block[],
): Brief | { tagged: string } | undefined {
  for (let i = blocks.length - 1; i >= 0; i--) {
    const block = blocks[i];
    if (block.role === "user") break;
    if (block.role === "plan" && block.text.trim() && !block.streaming) {
      return authoredBrief(block.text);
    }
    if (
      block.role === "assistant" &&
      !block.streaming &&
      /^\s*<proposed_plan>\s*$/m.test(block.text) &&
      /^\s*<\/proposed_plan>\s*$/m.test(block.text)
    )
      return { tagged: block.text };
    if (block.role !== "tasks" || !block.taskList) continue;
    const steps = block.taskList.items.filter(
      (item) => item.status !== "cancelled",
    );
    if (!steps.length) continue;
    const summary = block.taskList.explanation?.trim();
    const checklist = steps
      .map(
        (item) => `- [${item.status === "completed" ? "x" : " "}] ${item.text}`,
      )
      .join("\n");
    return {
      title:
        (summary && proposedPlanTitle(summary)) ||
        (steps.find((s) => s.status !== "completed") ?? steps[0]).text,
      description: summary ? summary + "\n\n" + checklist : checklist,
    };
  }
}
