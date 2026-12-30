import { signal, untracked } from "nsh";
import type { Row, ToolNews, ToolText } from "evomix-native";

/** Reads the input or output of a tool that is in an event. */
export type ReadToolText = (event: number, whole: boolean) => Promise<ToolText>;

/** Which tool calls of a conversation are open, and what they show. */
export class ToolCalls {
  readonly #read: ReadToolText;
  readonly #open = signal<ReadonlySet<number>>(new Set());
  readonly #texts = signal<ReadonlyMap<number, ToolText>>(new Map());

  constructor(read: ReadToolText) {
    this.#read = read;
  }

  isOpen(row: Row) {
    return this.#open().has(row.number);
  }

  toggle({ number, output }: Row) {
    const open = new Set(untracked(this.#open));
    if (!open.delete(number)) {
      open.add(number);
      void this.load(number);
      if (output !== null) void this.load(output);
    }
    this.#open.set(open);
  }

  /** The output of an open call has come. */
  finish({ row, output }: ToolNews) {
    if (output !== null && untracked(this.#open).has(row)) void this.load(output);
  }

  /** The input or output in this event. Undefined until it has been read. */
  text(event: number) {
    return this.#texts().get(event);
  }

  /** Reads it, unless it is known. */
  async load(event: number) {
    if (untracked(this.#texts).get(event)?.problem === null) return;
    this.#put(event, await this.#read(event, false));
  }

  /** The whole text without a gap. If it cannot be read, that shows in its place. */
  async whole(event: number) {
    const all = await this.#read(event, true);
    if (all.problem === null) return all.text;
    this.#put(event, all);
    return undefined;
  }

  #put(event: number, text: ToolText) {
    this.#texts.update((known) => new Map(known).set(event, text));
  }
}
