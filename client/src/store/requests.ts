import { batch, cleanup, computed, signal, untracked } from "nsh";
import type { Accessor } from "nsh";
import { Host } from "evomix-native";
import type { Answer, OpenRequest, Problem } from "evomix-native";
import { hasFailure } from "../failure";
import { mistake } from "./mistake";
import { quitQuestion } from "./quitting";
import type { Rows } from "./rows";
import { session } from "./sessions";
import { askedAbout } from "./trust";

/** One open request, with what the person has done about it so far. */
export class Asked {
  readonly number: number;
  /** Undefined until it has been read. */
  readonly content = signal<OpenRequest | undefined>(undefined);
  /** Why it cannot be read. */
  readonly gap = signal<Problem | null>(null);
  /** Why the last answer did not reach the agent. */
  readonly failure = signal<Problem | null>(null);
  /** The places of the offers that the person has checked. */
  readonly checked = signal<readonly number[]>([]);
  /** What the agent should do instead. Null while nobody wants to write that. */
  readonly reason = signal<string | null>(null);
  /** What was in the field for the reason before somebody went back from it. */
  #written = "";
  readonly #session: string;

  constructor(session: string, number: number) {
    this.#session = session;
    this.number = number;
  }

  /** Without `whole`, a long text has a gap. */
  async read(whole = false) {
    this.gap.set(null);
    const unread = (error: unknown) => ({ request: null, problem: mistake(error) });
    const { request, problem } = await Host.request(this.#session, this.number, whole).catch(unread);
    batch(() => {
      if (request) this.content.set(request);
      this.gap.set(problem);
    });
  }

  writeReason() {
    this.reason.set(this.#written);
  }

  leaveReason() {
    this.#written = untracked(this.reason) ?? "";
    this.reason.set(null);
  }

  check(place: number, isChecked: boolean) {
    const others = untracked(this.checked).filter((other) => other !== place);
    this.checked.set(isChecked ? [...others, place].sort((one, other) => one - other) : others);
  }
}

/** The open requests of one session. */
export class OpenRequests {
  /** An answer is on its way to the host, and the next one waits. */
  readonly isSending = signal(false);
  /** The agent waits for a message since the person has refused something. */
  readonly isToldToWait = signal(false);
  /** Somebody comes from elsewhere for the request on the screen, so that one gets the focus. */
  readonly isSought = signal(false);
  /** Whether nothing stands in front of the one that shows. */
  isInView = false;
  readonly #session: string;
  readonly #known = new Map<number, Asked>();
  /** The one that was on the screen last, which can be over by now. */
  readonly #place = signal(0);
  /** How often the person has gone to another one. */
  #moves = 0;
  /** These are over, and the list of sessions does not know it yet. */
  readonly #over = signal<readonly number[]>([]);

  constructor(session: string) {
    this.#session = session;
  }

  /** The oldest first. */
  numbers(): readonly number[] {
    const open = session(this.#session)?.requests ?? [];
    return open.filter((number) => !this.#over().includes(number));
  }

  /** The one on the screen: the oldest, until the person goes to another one or answers it. */
  shown(): Asked | undefined {
    const numbers = this.numbers();
    const number = numbers.find((open) => open >= this.#place()) ?? numbers[0];
    return number === undefined ? undefined : this.#asked(number);
  }

  /** Keeps the one that shows now, so that a newer one never takes its place. */
  stay() {
    const shown = untracked(() => this.shown());
    if (shown) this.#place.set(shown.number);
  }

  /**
   * Whether the agent itself waits for an answer. While only its subagents do, it goes on. `rows` are
   * those of the conversation, and only the request on the screen has been read.
   */
  isAgentWaiting(rows: Rows): boolean {
    return this.numbers().some((number) => {
      const request = rows.request(number) ?? this.#asked(number).content();
      return request?.subagent === null;
    });
  }

  #asked(number: number): Asked {
    const asked = this.#known.get(number) ?? new Asked(this.#session, number);
    this.#known.set(number, asked);
    return asked;
  }

  /** Goes to the one after the one on the screen, or with -1 to the one before. */
  go(step: 1 | -1) {
    untracked(() => {
      const numbers = this.numbers();
      const place = numbers.indexOf(this.shown()?.number ?? 0);
      const next = numbers[place + step];
      if (next !== undefined) this.#goTo(next);
    });
  }

  #goTo(number: number) {
    this.#moves += 1;
    this.#place.set(number);
  }

  /** Leads somebody here from elsewhere: to this request, or to the one that they left. */
  seek(number?: number) {
    batch(() => {
      if (number !== undefined) this.#goTo(number);
      this.isSought.set(true);
    });
  }

  /**
   * Gives the answer to the agent. Returns whether the request is over and the person has not gone to
   * another one meanwhile.
   */
  async answer(asked: Asked, answer: Answer): Promise<boolean> {
    if (untracked(this.isSending)) return false;
    this.isSending.set(true);
    asked.failure.set(null);
    const { number } = asked;
    const moves = this.#moves;
    const problem = await Host.answer(this.#session, number, answer).catch(mistake);
    const isOver = problem === null || problem.code === "settled";
    const hasStayed = this.#moves === moves;
    batch(() => {
      this.isSending.set(false);
      if (!isOver) return asked.failure.set(problem);
      if (problem === null) {
        asked.reason.set(null);
        if (answer.kind === "refuse" && !answer.goesOn) this.isToldToWait.set(true);
      }
      this.#over.update((numbers) => [...numbers, number]);
    });
    return isOver && hasStayed;
  }

  /** What the person was writing for requests that have ended without it. Gives it once. */
  takeUnsent(): string[] {
    // The list can know that a request is over before the host has answered.
    if (this.isSending()) return [];
    const open = this.numbers();
    const over = [...this.#known.values()].filter(({ number }) => !open.includes(number));
    for (const { number } of over) this.#known.delete(number);
    return over.flatMap(({ reason }) => untracked(reason) || []);
  }
}

const all = new Map<string, OpenRequests>();

/** What somebody has filled in stays while they look at another session. */
export function requestsOf(session: string): OpenRequests {
  const known = all.get(session) ?? new OpenRequests(session);
  all.set(session, known);
  return known;
}

/** Whether a question or a message of EvoMix stands in front of the request. */
export const isCovered = () =>
  askedAbout() !== null || quitQuestion() !== null || hasFailure();

/** The two buttons with which a person decides, for the menus and their keys. */
export interface Decision {
  /** What the button on the right says, such as "Allow Once". */
  allow: string;
  /** What the button on the left says. */
  refuse: string;
  onAllow: () => void;
  onRefuse: () => void;
}

const offered = signal<{ next: () => Decision | null } | null>(null);

/** Null while no request is in view, or while only its agent can be stopped. */
export const decision: Accessor<Decision | null> = computed(() => offered()?.next() ?? null);

/**
 * Gives back what tells the menus that a request is on the screen now. They forget it when its
 * component goes away.
 */
export function offerDecision(next: () => Decision | null) {
  const offer = { next };
  // Another request can have taken its place by then.
  cleanup(() => offered.update((current) => (current === offer ? null : current)));
  return () => offered.set(offer);
}
