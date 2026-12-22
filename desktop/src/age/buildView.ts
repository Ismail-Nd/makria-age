/** Messages from src/age/gameBridge.js. A game writes them, so check every field. */
export type Selection = {
  /** Scene names from the outermost object to the clicked part. */
  path: string[];
  level: number;
  kind: string;
  position: number[];
  size: number[];
  copy: number | null;
  copies: number | null;
};
export type Pose = { position: number[]; yaw: number; pitch: number };
export type BuildEvent =
  | { event: "ready" | "unavailable" }
  | { event: "selected"; selected: Selection | null }
  | { event: "pose"; pose: Pose };

const text = (value: unknown) =>
  typeof value === "string"
    ? // eslint-disable-next-line no-control-regex
      value
        .replace(/[\u0000-\u001f\u007f-\u009f\u2028\u2029]+/g, " ")
        .trim()
        .slice(0, 80)
    : "";
const number = (value: unknown): value is number =>
  typeof value === "number" && Number.isFinite(value);
const vector = (value: unknown): value is number[] =>
  Array.isArray(value) && value.length === 3 && value.every(number);
const count = (value: unknown) =>
  number(value) && Number.isInteger(value) && value >= 0 ? value : null;

export function readBuildEvent(data: unknown): BuildEvent | undefined {
  const message = data as Record<string, unknown> | null;
  if (!message || message.type !== "age:build") return;
  if (message.event === "ready" || message.event === "unavailable")
    return { event: message.event };
  if (message.event === "pose") {
    const pose = message.pose as Pose | null;
    if (pose && vector(pose.position) && number(pose.yaw) && number(pose.pitch))
      return { event: "pose", pose };
    return;
  }
  if (message.event !== "selected") return;
  if (message.selected === null) return { event: "selected", selected: null };
  const raw = message.selected as Selection | undefined;
  if (!raw || !Array.isArray(raw.path) || !raw.path.length) return;
  if (!vector(raw.position) || !vector(raw.size)) return;
  const path = raw.path.slice(0, 20).map((name) => text(name) || "Unnamed");
  const level = count(raw.level) ?? 0;
  return {
    event: "selected",
    selected: {
      path,
      level: Math.min(level, path.length - 1),
      kind: text(raw.kind),
      position: raw.position,
      size: raw.size,
      copy: count(raw.copy),
      copies: count(raw.copies),
    },
  };
}

/** The agent request: the person's words first, then where they pointed. */
export function buildPrompt(
  wish: string,
  manifest: string,
  selected: Selection | null,
) {
  const lines = [wish.trim(), "", `Browser game: ${manifest}`];
  if (selected) {
    const { path, level, copy, copies } = selected;
    lines.push(
      "Selected in AGE's Build view (names and numbers come from the running three.js scene):",
      `- Object: ${JSON.stringify(path[level])} (${selected.kind})`,
      `- Scene path: ${path
        .slice(0, level + 1)
        .map((name) => JSON.stringify(name))
        .join(" > ")}`,
      `- Center: ${selected.position.join(", ")}. Size: ${selected.size.join(", ")}.`,
    );
    if (copy !== null && copies !== null && copies > 1)
      lines.push(
        `- This is instance ${copy} of ${copies} drawn together. One visible thing, such as a tree, can use several.`,
      );
  }
  lines.push(
    "Make the change in the game's source files. AGE restarts the game when they are saved.",
  );
  return lines.join("\n");
}
