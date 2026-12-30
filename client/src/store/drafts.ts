import { signal, Storage, untracked } from "nsh";
import type { Accessor } from "nsh";
import { randomUUID } from "crypto";
import type { AgentKind, Model, Problem } from "evomix-native";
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
  /** Undefined until the storage has been read. */
  draft: Accessor<Draft | undefined>;
  /** Stored 300 ms after the last change. */
  change: (change: Partial<Omit<Draft, "message">>) => void;
  /**
   * Empties the composer and hands its text to the host. The draft stays stored until the host has
   * it. After a refusal the text comes back, above what was typed since, and this returns false.
   */
  send: (attempt: Attempt) => Promise<boolean>;
  /** A text is on its way to the host, and the next one waits. */
  isSending: Accessor<boolean>;
  /** Why the host has refused the last text. */
  problem: Accessor<Problem | null>;
  /** Empties the composer when the host has its message already. */
  clear: () => void;
  /** Stores what has changed, without waiting. */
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

/** Stores every text that is not stored yet. */
export async function storeDrafts() {
  await Promise.all([...boxes.values()].map((box) => box.store()));
}

function openBox(key: string, isNew: boolean): DraftBox {
  const draft = signal<Draft | undefined>(undefined);
  const problem = signal<Problem | null>(null);
  const sending = signal<UnderWay | undefined>(undefined);
  const slot = openSlot(key, () => unsent(untracked(draft), untracked(sending)));

  void Storage.getItem(key).then((stored) => draft.set(read(stored, isNew)));
  const handOver = async (sent: Draft, attempt: Attempt) => {
    const emptied = named({ ...sent, text: "" });
    sending.set({ sent, emptied });
    problem.set(null);
    draft.set(emptied);
    await slot.store();
    const refusal = await withTrust(() => attempt(sent));
    const back = refusal ? unsent(untracked(draft), { sent, emptied }) : undefined;
    // A name that belongs to another message never works.
    if (back) draft.set(refusal?.code === "reused" ? named(back) : back);
    sending.set(undefined);
    // Whoever has said no to a folder knows why nothing was sent.
    problem.set(refusal?.code === "notTrusted" ? null : refusal);
    void slot.store();
    return refusal === null;
  };
  return {
    draft,
    problem,
    isSending: () => sending() !== undefined,
    isFull: slot.isFull,
    store: slot.flush,
    async send(attempt) {
      const next = untracked(draft);
      return next && !untracked(sending) ? handOver(next, attempt) : false;
    },
    clear() {
      draft.set(named({ ...untracked(draft), text: "" }));
      void slot.store();
    },
    change(change) {
      const known = untracked(draft);
      if (!known) return;
      if (change.setup) problem.set(null);
      draft.set(named({ ...known, ...change }));
      slot.storeSoon();
    },
  };
}

/** A draft on its way to the host, and what the composer had right after that. */
interface UnderWay {
  sent: Draft;
  emptied: Draft;
}

/** What the host does not have yet. The text that was sent stands above what was typed since. */
function unsent(typed: Draft | undefined, underWay: UnderWay | undefined): Draft | undefined {
  if (!typed || !underWay) return typed;
  const { sent, emptied } = underWay;
  // Only another text needs another name.
  if (typed === emptied) return sent;
  return named({ ...typed, text: [sent.text, typed.text].filter(Boolean).join("\n") });
}

/** Gives a text, and the session that it begins, names of their own. */
function named({ text, setup }: { text: string; setup?: Choices }): Draft {
  const draft = { text, message: randomUUID() };
  return setup ? { ...draft, setup: { ...setup, session: randomUUID() } } : draft;
}

/** One entry of the app's storage. */
function openSlot(key: string, current: () => Draft | undefined) {
  const isFull = signal(false);
  let timer: ReturnType<typeof setTimeout> | undefined;
  const store = async () => {
    clearTimeout(timer);
    timer = undefined;
    const draft = current();
    if (!draft) return;
    try {
      const isEmpty = draft.text === "" && !draft.setup;
      await (isEmpty ? Storage.removeItem(key) : Storage.setItem(key, JSON.stringify(draft)));
      isFull.set(false);
    } catch {
      // Nothing else makes it fail.
      isFull.set(true);
    }
  };
  return {
    isFull,
    store,
    storeSoon() {
      clearTimeout(timer);
      timer = setTimeout(() => void store(), PAUSE);
    },
    flush: async () => {
      if (timer !== undefined) await store();
    },
  };
}

/** Another version of the app can have written it. Nobody loses a text because of that. */
function read(stored: string | null, isNew: boolean): Draft {
  const { text: written, message, setup } = entries(parsed(stored));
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
