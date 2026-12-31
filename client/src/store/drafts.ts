import { signal, Storage, untracked } from "nsh";
import type { Accessor } from "nsh";
import { randomUUID } from "crypto";
import type { AgentKind, Model, Problem } from "evomix-native";
import { mistake } from "./mistake";
import { withTrust } from "./trust";

const PAUSE = 300;

/** What a person writes for an agent, before the host has it. */
export interface Draft {
  text: string;
  /** Names the message. Any other text gets another name, so that no message is ever sent twice. */
  message: string;
  /** Only for a session that has not begun. */
  setup?: Setup;
}

export interface Setup extends Choices {
  /** Names the session. Changes together with the name of the message. */
  session: string;
}

export interface Choices {
  folder: string | null;
  agent: AgentKind | null;
  /** Without one, the agent's own configuration decides. */
  model: Model | null;
}

/** Asks the host to take a draft. */
type Attempt = (draft: Draft) => Promise<Problem | null>;

/** What one composer holds. */
export interface DraftBox {
  /** Undefined until the storage has been read, and while there is a `doubtful` one. */
  draft: Accessor<Draft | undefined>;
  /** Stored 300 ms after the last change. */
  change: (change: Partial<Omit<Draft, "message">>) => void;
  /**
   * Empties the composer and hands its text to the host. After a refusal the text comes back, above
   * what was typed since, and this returns false.
   */
  send: (attempt: Attempt) => Promise<boolean>;
  /** Hands over a text from the conversation, and leaves the composer as it is. */
  sendAgain: (text: string, attempt: Attempt) => Promise<boolean>;
  /** A text is on its way to the host, and the next one waits. */
  isSending: Accessor<boolean>;
  /** Why the host has refused the last text. */
  problem: Accessor<Problem | null>;
  /** A text that was on its way when EvoMix ended. Only the host knows whether it has arrived. */
  doubtful: Accessor<Draft | undefined>;
  /** Ends the doubt. A text that the host does not have comes back. */
  settle: (hasArrived: boolean) => void;
  /** Stores what has changed now, and returns when everything is stored. */
  store: () => Promise<void>;
  /** Whether the storage has no room for the draft. */
  isFull: Accessor<boolean>;
}

const boxes = new Map<string, DraftBox>();

/** The draft for a session, or for the next one that begins. */
export function draftOf(session: string | null): DraftBox {
  const key = `draft.${session ?? "new"}`;
  const box = boxes.get(key) ?? openBox(key, session === null);
  boxes.set(key, box);
  return box;
}

/** Stores every text that is not stored yet. Returns false if there is no room for one. */
export async function storeDrafts() {
  const all = [...boxes.values()];
  await Promise.all(all.map((box) => box.store()));
  return all.every((box) => !untracked(box.isFull));
}

/** What is stored for one composer. */
interface Entry {
  /** What it holds. */
  typed: Draft;
  /** What it held before. The host has been asked to take it, and has not answered. */
  sent?: Draft;
  /** The answer never comes, because EvoMix has ended since. */
  isInDoubt?: boolean;
}

function openBox(key: string, isNew: boolean): DraftBox {
  const entry = signal<Entry | undefined>(undefined);
  const problem = signal<Problem | null>(null);
  const isSending = signal(false);
  const slot = openSlot(key, () => untracked(entry));

  void Storage.getItem(key).then((stored) => entry.set(read(stored, isNew)));
  const handOver = async (sent: Draft, attempt: Attempt) => {
    isSending.set(true);
    problem.set(null);
    await slot.store();
    const refusal = await withTrust(() => attempt(sent)).catch(mistake);
    isSending.set(false);
    // Whoever has said no to a folder knows why nothing was sent.
    problem.set(refusal?.code === "notTrusted" ? null : refusal);
    return refusal;
  };
  return {
    draft: () => (entry()?.isInDoubt ? undefined : entry()?.typed),
    doubtful: () => (entry()?.isInDoubt ? entry()?.sent : undefined),
    problem,
    isSending,
    isFull: slot.isFull,
    store: slot.flush,
    async send(attempt) {
      const now = untracked(entry);
      if (!now || untracked(isSending)) return false;
      const sent = now.typed;
      const emptied = named({ ...sent, text: "" });
      entry.set({ typed: emptied, sent });
      const refusal = await handOver(sent, attempt);
      const typed = untracked(entry)?.typed ?? emptied;
      // Only another text needs another name. A name that belongs to another message never works.
      const isSame = typed === emptied && refusal?.code !== "reused";
      const back = isSame ? sent : together(sent, typed);
      entry.set({ typed: refusal ? back : typed });
      void slot.store();
      return refusal === null;
    },
    async sendAgain(text, attempt) {
      if (untracked(isSending)) return false;
      return (await handOver(named({ text }), attempt)) === null;
    },
    settle(hasArrived) {
      const now = untracked(entry);
      if (!now?.isInDoubt || !now.sent) return;
      entry.set({ typed: hasArrived ? now.typed : together(now.sent, now.typed) });
      void slot.store();
    },
    change(change) {
      const now = untracked(entry);
      if (!now) return;
      if (change.setup) problem.set(null);
      entry.set({ ...now, typed: named({ ...now.typed, ...change }) });
      slot.storeSoon();
    },
  };
}

/** The text that was sent stands above what was typed since. */
function together(sent: Draft, typed: Draft): Draft {
  return named({ ...typed, text: [sent.text, typed.text].filter(Boolean).join("\n") });
}

/** Gives a text, and the session that it begins, names of their own. */
function named({ text, setup }: { text: string; setup?: Choices }): Draft {
  const draft = { text, message: randomUUID() };
  return setup ? { ...draft, setup: { ...setup, session: randomUUID() } } : draft;
}

/** One entry of the app's storage. */
function openSlot(key: string, current: () => Entry | undefined) {
  const isFull = signal(false);
  let timer: ReturnType<typeof setTimeout> | undefined;
  let newest = Promise.resolve();
  const write = async () => {
    clearTimeout(timer);
    timer = undefined;
    const now = current();
    if (!now) return;
    const { typed, sent } = now;
    try {
      const isEmpty = typed.text === "" && !typed.setup && !sent;
      const content = JSON.stringify({ ...typed, sent });
      await (isEmpty ? Storage.removeItem(key) : Storage.setItem(key, content));
      isFull.set(false);
    } catch {
      // Nothing else makes it fail.
      isFull.set(true);
    }
  };
  const store = () => (newest = write());
  return {
    isFull,
    store,
    storeSoon() {
      clearTimeout(timer);
      timer = setTimeout(() => void store(), PAUSE);
    },
    // The storage takes one after the other, so the newest is the last. There can be room by now.
    flush: () => (timer === undefined && !untracked(isFull) ? newest : store()),
  };
}

/** Another version of the app can have written it. Nobody loses a text because of that. */
function read(stored: string | null, isNew: boolean): Entry {
  const all = entries(parsed(stored));
  const typed = readDraft(all, isNew);
  const sent = entries(all.sent);
  return isText(sent.text) ? { typed, sent: readDraft(sent, isNew), isInDoubt: true } : { typed };
}

function readDraft(stored: Record<string, unknown>, isNew: boolean): Draft {
  const { text: written, message, setup } = stored;
  const text = isText(written) ? written : "";
  if (!isNew) return isText(message) ? { text, message } : named({ text });
  const [choices, { session }] = [readChoices(setup), entries(setup)];
  return isText(message) && isText(session)
    ? { text, message, setup: { session, ...choices } }
    : named({ text, setup: choices });
}

function readChoices(stored: unknown): Choices {
  const { folder, agent, model } = entries(stored);
  const known = agent === "codex" || agent === "claudeCode" ? agent : null;
  // The models of an agent that this version does not know are of no use.
  const { id, name } = entries(known && model);
  return {
    folder: isText(folder) ? folder : null,
    agent: known,
    model: isText(id) && isText(name) ? { id, name } : null,
  };
}

function parsed(stored: string | null): unknown {
  try {
    return JSON.parse(stored ?? "null");
  } catch {
    return null;
  }
}

const isText = (value: unknown): value is string => typeof value === "string";

/** Whatever it is, reading one of its entries does not fail. */
const entries = (value: unknown): Record<string, unknown> => Object(value ?? {});
