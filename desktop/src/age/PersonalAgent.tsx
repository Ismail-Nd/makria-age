import { SearchableSelect } from "../shared/ui/SearchableSelect";
import { useState } from "react";

export type AgentConfig = {
  id: string;
  handle: string;
  owner: string;
  status: string;
  version: number;
  instructions: string;
  tools: string[];
  harness_preference: string[];
  writable_paths: string[];
  subscriptions: string[];
  limits: { max_turns: number; max_wall_minutes: number };
};
export type RunContext = {
  attempt: number;
  status: string;
  config_version: number;
  limits: AgentConfig["limits"];
  started_at: string | null;
  ended_at: string | null;
  deadline: string | null;
  prompt: string | null;
  sources: {
    how: string;
    kind: string;
    ref_id: string;
    version: number;
    title: string;
    note: string;
  }[];
  denials: { at: string; tool: string }[];
};

const harnesses = [
  { value: "codex", label: "Codex" },
  { value: "claude_code", label: "Claude Code" },
  { value: "codex,claude_code", label: "Codex, then Claude Code" },
  { value: "claude_code,codex", label: "Claude Code, then Codex" },
];
const tools = [
  ["search_knowledge", "Search project knowledge"],
  ["read_artifact", "Read documents"],
  ["propose_artifact_version", "Propose documents"],
  ["post_message", "Message other agents"],
  ["ask_owner", "Ask you questions"],
  ["request_dependency", "Ask other agents for work"],
] as const;
const subscriptions = [
  ["task.ready", "Start a run when everything its task needs is done"],
  ["document.changed", "Tell you when a document it used has a new version"],
] as const;

/** Read the form back into the Studio's shape. */
export function agentSettings(form: FormData) {
  return {
    instructions: String(form.get("instructions") ?? ""),
    harness_preference: String(form.get("harness")).split(","),
    tools: form.getAll("tools").map(String),
    subscriptions: form.getAll("subscriptions").map(String),
    limits: {
      max_turns: Number(form.get("max_turns")),
      max_wall_minutes: Number(form.get("max_wall_minutes")),
    },
  };
}

export function AgentFields({ agent }: { agent?: AgentConfig }) {
  const [harness, setHarness] = useState(
    agent?.harness_preference.join(",") ?? "codex",
  );
  const [active, setActive] = useState(agent?.status !== "paused");
  return (
    <>
      <label className="mk-field">
        Instructions
        <textarea
          className="age-field"
          name="instructions"
          maxLength={20000}
          rows={5}
          defaultValue={agent?.instructions}
        />
      </label>
      <div className="mk-field">
        <span>Runs with</span>
        <SearchableSelect
          label="Runs with"
          value={harness}
          options={harnesses}
          onChange={setHarness}
        />
        <input type="hidden" name="harness" value={harness} />
      </div>
      <div className="mk-pair">
        <label className="mk-field">
          Time limit (minutes)
          <input
            className="age-field"
            type="number"
            name="max_wall_minutes"
            min={1}
            max={120}
            required
            defaultValue={agent?.limits.max_wall_minutes ?? 30}
          />
        </label>
        <label className="mk-field">
          Turn limit (Claude Code)
          <input
            className="age-field"
            type="number"
            name="max_turns"
            min={1}
            max={200}
            required
            defaultValue={agent?.limits.max_turns ?? 40}
          />
        </label>
      </div>
      <div className="mk-field" role="group" aria-label="Allowed tools">
        <span>Allowed tools</span>
        {tools.map(([value, label]) => (
          <label key={value} className="mk-actions">
            <input
              className="age-field mk-check"
              type="checkbox"
              name="tools"
              value={value}
              defaultChecked={agent?.tools.includes(value) ?? true}
            />{" "}
            {label}
          </label>
        ))}
      </div>
      <div className="mk-field" role="group" aria-label="Automatic steps">
        <span>Automatic steps</span>
        {subscriptions.map(([value, label]) => (
          <label key={value} className="mk-actions">
            <input
              className="age-field mk-check"
              type="checkbox"
              name="subscriptions"
              value={value}
              defaultChecked={agent?.subscriptions.includes(value)}
            />{" "}
            {label}
          </label>
        ))}
      </div>
      {!!agent?.writable_paths.length && (
        <p>Can change files in {agent.writable_paths.join(", ")}</p>
      )}
      {agent && (
        <label className="mk-actions">
          <input
            className="age-field mk-check"
            type="checkbox"
            checked={active}
            onChange={(event) => setActive(event.target.checked)}
          />{" "}
          Active
          <input
            type="hidden"
            name="agent_status"
            value={active ? "active" : "paused"}
          />
        </label>
      )}
    </>
  );
}

function toolLabel(name: string) {
  return tools.find(([value]) => value === name)?.[1] ?? "An unknown tool";
}
function kindLabel(kind: string) {
  return kind === "attempt"
    ? "Earlier attempt"
    : kind === "search"
      ? "Found by searching"
      : kind[0].toUpperCase() + kind.slice(1);
}

/** What the agent was given, what it opened, and what it was refused. */
export function RunContextView({ context }: { context: RunContext }) {
  const time = (value: string) =>
    new Date(value).toLocaleTimeString(undefined, {
      hour: "2-digit",
      minute: "2-digit",
    });
  const list = (how: string, title: string) => {
    const rows = context.sources.filter((s) => s.how === how);
    if (!rows.length) return null;
    return (
      <>
        <small className="age-section-label">{title}</small>
        <div className="mk-list">
          {rows.map((s) => (
            <div className="mk-row" key={s.kind + s.ref_id + s.version}>
              <div className="mk-item">
                <strong>{s.title}</strong>
                <span>
                  {[
                    kindLabel(s.kind),
                    s.version > 0 && `version ${s.version}`,
                    s.note,
                  ]
                    .filter(Boolean)
                    .join(" · ")}
                </span>
              </div>
            </div>
          ))}
        </div>
      </>
    );
  };
  return (
    <>
      <p>
        {[
          `Attempt ${context.attempt}`,
          `settings version ${context.config_version}`,
          `${context.limits.max_wall_minutes} minute limit`,
          context.started_at && `started ${time(context.started_at)}`,
          context.ended_at
            ? `ended ${time(context.ended_at)}`
            : context.deadline && `stops by ${time(context.deadline)}`,
        ]
          .filter(Boolean)
          .join(" · ")}
      </p>
      {list("given", "Given to the agent")}
      {context.prompt && (
        <details>
          <summary>Exact task text</summary>
          <pre>{context.prompt}</pre>
        </details>
      )}
      {list("opened", "Opened by the agent")}
      {!!context.denials.length && (
        <>
          <small className="age-section-label">Refused</small>
          <div className="mk-list">
            {context.denials.map((d, i) => (
              <div className="mk-row" key={i}>
                <div className="mk-item">
                  <strong>{toolLabel(d.tool)}</strong>
                  <span>Not allowed · {time(d.at)}</span>
                </div>
              </div>
            ))}
          </div>
        </>
      )}
    </>
  );
}
