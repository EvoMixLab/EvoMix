import { signal, untracked } from "nsh";
import type { Signal } from "nsh";
import type {
  Blocked,
  News,
  RequestLine,
  RequestNews,
  Row,
  RowKind,
  ToolNews,
} from "evomix-native";

/** A row in its place. Only its content changes, and that has a signal of its own. */
export interface Entry {
  number: number;
  kind: RowKind;
  row: Signal<Row>;
}

/**
 * Rows that an agent's writing goes on across. A request of the agent itself ends an answer,
 * but a request of a subagent or of a server does not.
 */
export function isBelow({ kind, row }: Entry): boolean {
  if (kind === "message") return true;
  if (kind !== "request") return false;
  return row().requests.every(({ subagent, server }) => subagent !== null || server !== null);
}

/** What a conversation shows. New text changes one row, and only new rows change the list. */
export class Rows {
  /** The oldest first. */
  readonly all = signal<readonly Entry[]>([]);
  readonly #entries = new Map<number, Entry>();
  readonly #messages = new Set<string>();
  /** Results of tools whose rows are still on their way to the screen. */
  readonly #results = new Map<number, ToolNews>();
  /** The same for requests, the latest last. */
  readonly #requests = new Map<number, RequestNews[]>();
  readonly #taken = signal(0);
  readonly #blocked = signal<readonly Blocked[]>([]);

  /** The mark of a message. News can come before its row, so it depends on all of them. */
  mark({ number, mark }: Row): Row["mark"] {
    const isIn = ({ first, through }: Blocked) => first <= number && number <= through;
    if (mark === "blocked" || this.#blocked().some(isIn)) return "blocked";
    return number <= this.#taken() ? null : mark;
  }

  /** Whether the message with this identifier is among the rows. */
  has(message: string) {
    this.all();
    return this.#messages.has(message);
  }

  /** Whether the agent has not taken a message yet. It takes them in their order. */
  isMessageWaiting(): boolean {
    const last = this.all().findLast(({ kind }) => kind === "message");
    return last !== undefined && this.mark(last.row()) === "waiting";
  }

  /** What the conversation says about the request with this number, which is near its end. */
  request(number: number): RequestLine | undefined {
    const find = ({ row }: Entry) => row().requests.find((line) => line.number === number);
    const found = this.all().findLast(find);
    return found && find(found);
  }

  addEarlier(rows: readonly Row[]) {
    if (rows.length > 0) this.all.update((known) => [...rows.map(this.#enter), ...known]);
  }

  take({ text, taken, blocked, tools, requests, rows }: News) {
    if (text) this.#goOn(text);
    if (taken !== null) this.#taken.set(taken);
    if (blocked.length > 0) this.#blocked.update((known) => [...known, ...blocked]);
    tools.forEach(this.#finish);
    requests.forEach(this.#ask);
    if (rows.length > 0) this.all.update((known) => [...known, ...rows.map(this.#enter)]);
  }

  readonly #enter = (row: Row): Entry => {
    const { number, kind, message } = row;
    const entry = { number, kind, row: signal(row) };
    this.#entries.set(number, entry);
    if (message !== null) this.#messages.add(message);
    const result = this.#results.get(number);
    if (result) this.#finish(result);
    const waiting = this.#requests.get(number);
    this.#requests.delete(number);
    waiting?.forEach(this.#ask);
    return entry;
  };

  readonly #finish = (result: ToolNews) => {
    const { status, output } = result;
    const entry = this.#entries.get(result.row);
    if (entry) entry.row.update((row) => ({ ...row, status, output }));
    else this.#results.set(result.row, result);
  };

  /** A line takes the place of an earlier one about the same request. */
  readonly #ask = (news: RequestNews) => {
    const { row: number, line } = news;
    const entry = this.#entries.get(number);
    if (!entry) {
      this.#requests.set(number, [...(this.#requests.get(number) ?? []), news]);
      return;
    }
    entry.row.update((row) => {
      const isKnown = row.requests.some((known) => known.number === line.number);
      const requests = isKnown
        ? row.requests.map((known) => (known.number === line.number ? line : known))
        : [...row.requests, line];
      return { ...row, requests };
    });
  };

  #goOn(text: string) {
    const answer = untracked(this.all).findLast(({ kind }) => kind === "answer");
    answer?.row.update((row) => ({ ...row, text: row.text + text }));
  }
}
