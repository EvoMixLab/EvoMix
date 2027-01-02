import { signal, Storage, untracked } from "nsh";
import type { Accessor } from "nsh";
import type { Attachment, Problem } from "evomix-native";
import { openFiles } from "./draft-files";
import type { Files } from "./draft-files";
import { named, readStored, together } from "./draft-read";
import type { Draft, Entry, Unreadable } from "./draft-read";
import { mistake } from "./mistake";
import { withTrust } from "./trust";

export type { Choices, Draft, Setup } from "./draft-read";

const PAUSE = 300;

/** Asks the host to take a draft. */
type Attempt = (draft: Draft) => Promise<Problem | null>;

/** What one composer holds. */
export interface DraftBox {
  /** Undefined until the storage has been read, and while there is a `doubtful` one. */
  draft: Accessor<Draft | undefined>;
  /** Stored 300 ms after the last change. */
  change: (change: Partial<Omit<Draft, "message">>) => void;
  /**
   * Empties the composer and hands its text and files to the host. After a refusal they come back,
   * above what was typed since, and this returns false.
   */
  send: (attempt: Attempt) => Promise<boolean>;
  /** Hands over a text from the conversation with its files, and leaves the composer as it is. */
  sendAgain: (text: string, attachments: readonly Attachment[], attempt: Attempt) => Promise<boolean>;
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
  /** What of the stored draft could not be read. Nothing is written over it until the text changes. */
  unreadable: Accessor<Unreadable | null>;
  /** The files of the message: added, removed and being prepared. */
  files: Files;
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

function openBox(key: string, isNew: boolean): DraftBox {
  const entry = signal<Entry | undefined>(undefined);
  const problem = signal<Problem | null>(null);
  const isSending = signal(false);
  const slot = openSlot(key, () => untracked(entry));
  const draft = () => (entry()?.isInDoubt ? undefined : entry()?.typed);
  const files = openFiles({
    draft,
    change: (change) => box.change(change),
  });

  void Storage.getItem(key).then((stored) => entry.set(readStored(stored, isNew)));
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
  const box: DraftBox = {
    draft,
    doubtful: () => (entry()?.isInDoubt ? entry()?.sent : undefined),
    problem,
    isSending,
    isFull: slot.isFull,
    unreadable: () => entry()?.unreadable ?? null,
    files,
    store: slot.flush,
    async send(attempt) {
      const now = untracked(entry);
      if (!now || untracked(isSending) || untracked(files.preparing).length > 0) return false;
      const sent = now.typed;
      const emptied = named({ ...sent, text: "", attachments: [] });
      files.clear();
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
    async sendAgain(text, attachments, attempt) {
      if (untracked(isSending)) return false;
      return (await handOver(named({ text, attachments: [...attachments] }), attempt)) === null;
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
      entry.set({ ...now, typed: named({ ...now.typed, ...change }), unreadable: undefined });
      slot.storeSoon();
    },
  };
  return box;
}

/** A draft without files is stored as it was before files could be added: without a list of them. */
const toStorage = (draft: Draft) =>
  draft.attachments.length > 0 ? draft : { ...draft, attachments: undefined };

/** One entry of the app's storage. */
function openSlot(key: string, current: () => Entry | undefined) {
  const isFull = signal(false);
  let timer: ReturnType<typeof setTimeout> | undefined;
  let newest = Promise.resolve();
  const write = async () => {
    clearTimeout(timer);
    timer = undefined;
    const now = current();
    // A draft that this version cannot read stays as it is until its text changes.
    if (!now || now.unreadable) return;
    const { typed, sent } = now;
    try {
      const isEmpty = typed.text === "" && !typed.setup && !sent && typed.attachments.length === 0;
      const content = JSON.stringify({ ...toStorage(typed), sent: sent && toStorage(sent) });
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
