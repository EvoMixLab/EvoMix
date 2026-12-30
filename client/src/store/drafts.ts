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

export interface Setup {
  /** Names the session. Changes together with the name of the message. */
  session: string;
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
  /** On its way to the host. */
  const sending = signal<Draft | undefined>(undefined);
  const slot = openSlot(key, () => untracked(sending) ?? untracked(draft));

  void Storage.getItem(key).then((stored) => {
    const setup = isNew ? { session: "", folder: null, agent: null, model: null } : undefined;
    draft.set(parse(stored, isNew) ?? named({ text: "", setup }));
  });
  const handOver = async (sent: Draft, attempt: Attempt) => {
    const emptied = named({ ...sent, text: "" });
    sending.set(sent);
    problem.set(null);
    draft.set(emptied);
    await slot.store();
    const refusal = await withTrust(() => attempt(sent));
    sending.set(undefined);
    if (refusal) draft.set(putBack(sent, emptied, untracked(draft) ?? emptied, refusal));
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

/** What the composer has after a refusal. Only another text needs another name. */
function putBack(sent: Draft, emptied: Draft, typed: Draft, refusal: Problem): Draft {
  if (typed === emptied && refusal.code !== "reused") return sent;
  return named({ ...typed, text: [sent.text, typed.text].filter(Boolean).join("\n") });
}

function named({ text, setup }: Omit<Draft, "message">): Draft {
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

/** Null for a draft that this version of the app cannot read. */
function parse(stored: string | null, isNew: boolean): Draft | null {
  try {
    const draft: unknown = JSON.parse(stored ?? "null");
    return isDraft(draft) && Boolean(draft.setup) === isNew ? draft : null;
  } catch {
    return null;
  }
}

const isRecord = (value: unknown): value is Record<string, unknown> =>
  typeof value === "object" && value !== null;
const isText = (value: unknown) => typeof value === "string";

function isDraft(value: unknown): value is Draft {
  if (!isRecord(value) || !isText(value.text) || !isText(value.message)) return false;
  return value.setup === undefined || isSetup(value.setup);
}

function isSetup(value: unknown): value is Setup {
  if (!isRecord(value) || !isText(value.session)) return false;
  const { folder, agent, model } = value;
  return (
    (folder === null || isText(folder)) &&
    (agent === null || agent === "codex" || agent === "claudeCode") &&
    (model === null || (isRecord(model) && isText(model.id) && isText(model.name)))
  );
}
