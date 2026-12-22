import type { ReactNode } from "react";

export type DependencyRequest = {
  id: string;
  title: string;
  needs: string;
  task: string;
  from: string;
  to: string;
  owner: string;
  asker?: string;
};
export type Notice = {
  id: string;
  task: string;
  agent: string;
  text: string;
};
export type Remark = {
  id: string;
  at: string;
  author: string;
  to?: string;
  kind?: string;
  human: boolean;
  body: string;
};
type InboxTask = {
  id: string;
  key: string;
  title: string;
  needs_person?: boolean;
};
type Question = { id: string; agent: string; title: string; question: string };

function Row({
  title,
  detail,
  children,
}: {
  title: string;
  detail: string;
  children: ReactNode;
}) {
  return (
    <div className="mk-row">
      <div className="mk-item">
        <strong>{title}</strong>
        <span>{detail}</span>
      </div>
      {children}
    </div>
  );
}

/** Everything agents cannot continue without this person. */
export function Inbox<Q extends Question, T extends InboxTask>({
  requests,
  questions,
  notices,
  tasks,
  busy,
  canAccept,
  onAnswer,
  onDecide,
  onDiscuss,
  onDismiss,
}: {
  requests: DependencyRequest[];
  questions: Q[];
  notices: Notice[];
  tasks: T[];
  busy: boolean;
  canAccept: boolean;
  onAnswer: (run: Q) => void;
  onDecide: (request: DependencyRequest, accept: boolean) => void;
  onDiscuss: (task: T) => void;
  onDismiss: (notice: Notice) => void;
}) {
  const quiet = tasks.filter((t) => t.needs_person);
  if (!requests.length && !questions.length && !notices.length && !quiet.length)
    return null;
  const key = (id: string) => tasks.find((t) => t.id === id)?.key;
  const button = (
    text: string,
    title: string,
    onClick: () => void,
    variant?: string,
  ) => (
    <button
      className="age-button"
      data-variant={variant}
      aria-label={`${text}: ${title}`}
      disabled={busy}
      onClick={onClick}
    >
      {text}
    </button>
  );
  return (
    <div className="mk-stack">
      <h2 className="age-section-label">Waiting for you</h2>
      <div className="mk-list">
        {questions.map((r) => (
          <Row
            key={r.id}
            title={r.question}
            detail={`@${r.agent} asks about ${r.title}`}
          >
            {button("Answer", r.title, () => onAnswer(r))}
          </Row>
        ))}
        {requests.map((r) => (
          <Row
            key={r.id}
            title={r.title}
            detail={[
              `@${r.from} asks @${r.to}`,
              key(r.task) && `for ${key(r.task)}`,
              r.needs,
            ]
              .filter(Boolean)
              .join(" · ")}
          >
            {canAccept && button("Accept", r.title, () => onDecide(r, true))}
            {button("Decline", r.title, () => onDecide(r, false), "ghost")}
          </Row>
        ))}
        {quiet.map((t) => (
          <Row
            key={t.id}
            title={t.title}
            detail={`${t.key} · Agents wrote many messages. They continue after a person joins.`}
          >
            {button("Discuss", t.title, () => onDiscuss(t))}
          </Row>
        ))}
        {notices.map((n) => (
          <Row
            key={n.id}
            title={n.text}
            detail={[`@${n.agent}`, key(n.task)].filter(Boolean).join(" · ")}
          >
            {button("Dismiss", n.text, () => onDismiss(n), "ghost")}
          </Row>
        ))}
      </div>
    </div>
  );
}

/** What people and agents wrote about one task, oldest first. */
export function Discussion({ remarks }: { remarks: Remark[] }) {
  if (!remarks.length) return <p>Nobody has written here yet.</p>;
  return remarks.map((r) => (
    <div key={r.id}>
      <small className="age-section-label">
        {[
          r.to ? `${r.author} to ${r.to}` : r.author,
          !r.human && "Agent",
          new Date(r.at).toLocaleString(undefined, {
            month: "short",
            day: "numeric",
            hour: "2-digit",
            minute: "2-digit",
          }),
        ]
          .filter(Boolean)
          .join(" · ")}
      </small>
      <pre>{r.body}</pre>
    </div>
  ));
}
