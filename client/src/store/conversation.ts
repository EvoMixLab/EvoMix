import { batch, computed, signal, untracked } from "nsh";
import type { Attachment, Conversation, News, Part, Problem, Row, RowKind } from "evomix-native";
import { isPicture } from "../attachments";
import type { PictureAttachment } from "../attachments";
import { mistake } from "./mistake";
import { Rows } from "./rows";
import { ToolCalls } from "./tool-calls";

/** What reads one session: the class of the module, or what a test has in its place. */
export type Source = Pick<Conversation, "earlier" | "follow" | "toolText">;

/** The pictures of one message, and the one of them that is shown large. */
export interface LargePictures {
  pictures: readonly PictureAttachment[];
  /** The identifier of the picture that shows. Null closes the large view. */
  shown: string | null;
}

/** After this time, a person may wonder why the agent does not react. */
const PATIENCE = 1_000;
const TROUBLES: readonly RowKind[] = ["problem", "ended", "interrupted"];
/** After one of these, sending the last message again could repeat work. */
const WORK: readonly RowKind[] = ["answer", "tool", "request"];

export const isTrouble = (kind: RowKind) => TROUBLES.includes(kind);

const unread = (error: unknown): Part => ({ rows: [], more: true, problem: mistake(error) });

/** One session on the screen. */
export class OpenConversation {
  readonly rows = new Rows();
  readonly calls: ToolCalls;
  /** Whether the end of the conversation has been read. */
  readonly isRead = signal(false);
  /** Why the rows before the known ones cannot be read. */
  readonly gap = signal<Problem | null>(null);
  /** Why nothing new comes any more. `follow` tries again. */
  readonly loss = signal<Problem | null>(null);
  /** The picture that is shown large, with the others of its message. */
  readonly large = signal<LargePictures>({ pictures: [], shown: null });
  readonly #source: Source;
  readonly #lastMessage: number;
  readonly #onTrouble: (row: Row) => void;
  /** Messages up to this number have been waiting for a while. */
  readonly #late = signal(0);
  #hasMore = true;
  /** The part that is being read. */
  #reading: Promise<void> | undefined;
  #isClosed = false;
  /** Without a reference to this function, no more news would come. */
  #stop: (() => void) | undefined;

  /** `lastMessage` is the time of the last message. `onTrouble` gets problems as they happen. */
  constructor(source: Source, lastMessage: number, onTrouble: (row: Row) => void) {
    this.#source = source;
    this.#lastMessage = lastMessage;
    this.#onTrouble = onTrouble;
    this.calls = new ToolCalls((event, whole) => source.toolText(event, whole));
  }

  /** Reads the rows before those that are known. The first call reads the end of the session. */
  async earlier() {
    if (this.#reading || this.#isClosed || !this.#hasMore) return;
    this.#reading = this.#readPart();
    await this.#reading;
  }

  async #readPart() {
    this.gap.set(null);
    const { rows, more, problem } = await this.#source.earlier().catch(unread);
    this.#reading = undefined;
    if (this.#isClosed) return;
    this.#hasMore = more;
    const isEnd = !untracked(this.isRead) && (problem === null || rows.length > 0);
    batch(() => {
      this.rows.addEarlier(rows);
      this.gap.set(problem);
      if (!isEnd) return;
      this.isRead.set(true);
      this.#waitFor(rows.at(-1)?.number ?? 0, this.#lastMessage + PATIENCE - Date.now());
    });
    if (isEnd) void this.follow();
  }

  /** Shows what happens from now on, or first reads the end if nobody could do that yet. */
  async follow() {
    // What began before a message was sent can fail without it.
    await this.#reading;
    if (!untracked(this.isRead)) return this.earlier();
    if (this.#stop || this.#isClosed) return;
    this.loss.set(null);
    this.#stop = this.#source.follow((news) => this.#take(news));
  }

  /** Nothing changes any more. */
  close() {
    this.#isClosed = true;
    this.#stop?.();
  }

  /** Shows a picture of a message large, with the other pictures of that message. */
  openLarge(attachments: readonly Attachment[], shown: string) {
    this.large.set({ pictures: attachments.filter(isPicture), shown });
  }

  /** Whether a large picture stands in front of the conversation. */
  hasLarge(): boolean {
    const { pictures, shown } = this.large();
    return pictures.some(({ id }) => id === shown);
  }

  /** Shows another of those pictures large, or none. */
  showLarge(shown: string | null) {
    this.large.update((state) => ({ ...state, shown }));
  }

  /** The mark of a message. Until it is late, nobody wonders whether the agent has taken it. */
  mark(row: Row) {
    const mark = this.rows.mark(row);
    return mark === "waiting" && row.number > this.#late() ? null : mark;
  }

  /** The last message, if only problems came after it. `row` is the last of them. */
  readonly unanswered = computed(() => {
    const entries = this.rows.all();
    const last = entries.at(-1);
    if (!last || !isTrouble(last.kind)) return undefined;
    const before = entries.findLast(({ kind }) => kind === "message" || WORK.includes(kind));
    if (before?.kind !== "message") return undefined;
    const { text, attachments } = before.row();
    return { row: last.number, text, attachments };
  });

  #take(news: News) {
    if (this.#isClosed) return;
    batch(() => {
      this.rows.take(news);
      if (news.problem) {
        this.#stop = undefined;
        this.loss.set(news.problem);
      }
    });
    news.tools.forEach((result) => this.calls.finish(result));
    for (const row of news.rows) {
      if (row.kind === "message") this.#waitFor(row.number, PATIENCE);
      if (isTrouble(row.kind)) this.#onTrouble(row);
    }
  }

  #waitFor(message: number, time: number) {
    const giveUp = () => this.#late.update((known) => Math.max(known, message));
    if (time <= 0) giveUp();
    else setTimeout(giveUp, time);
  }
}
