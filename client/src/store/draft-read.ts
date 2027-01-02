import { randomUUID } from "crypto";
import type { AgentKind, Attachment, Model } from "evomix-native";

/** What a person writes for an agent, before the host has it. */
export interface Draft {
  text: string;
  /** Names the message. Any other text gets another name, so that no message is ever sent twice. */
  message: string;
  /** Only for a session that has not begun. */
  setup?: Setup;
  /** What is added to the message, in the order it is sent. */
  attachments: Attachment[];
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

/** What of a stored draft EvoMix cannot read. Nothing is written over it until the text changes. */
export type Unreadable = "draft" | "attachments";

/** What is stored for one composer. */
export interface Entry {
  /** What it holds. */
  typed: Draft;
  /** What it held before. The host has been asked to take it, and has not answered. */
  sent?: Draft;
  /** The answer never comes, because EvoMix has ended since. */
  isInDoubt?: boolean;
  unreadable?: Unreadable;
}

/**
 * A draft that cannot be read shows as empty, and nothing is written over it until its text changes.
 * A list of attachments that cannot be read keeps the text, and the attachments are not sent.
 */
export function readStored(stored: string | null, isNew: boolean): Entry {
  const all: Record<string, unknown> | null = stored === null ? {} : parse(stored);
  if (all === null) return { typed: draftFrom({}, isNew, []), unreadable: "draft" };
  const attachments = readAttachments(all.attachments);
  const typed = draftFrom(all, isNew, attachments ?? []);
  const sent = entries(all.sent);
  if (!isText(sent.text)) {
    return attachments === null ? { typed, unreadable: "attachments" } : { typed };
  }
  const sentAttachments = readAttachments(sent.attachments);
  const unreadable = attachments === null || sentAttachments === null ? "attachments" : undefined;
  const sentDraft = draftFrom(sent, isNew, sentAttachments ?? []);
  return { typed, sent: sentDraft, isInDoubt: true, unreadable };
}

/** Gives a text, the files of the message, and the session that it begins, names of their own. */
export function named({
  text,
  setup,
  attachments = [],
}: {
  text: string;
  setup?: Choices;
  attachments?: Attachment[];
}): Draft {
  const draft: Draft = { text, message: randomUUID(), attachments };
  return setup ? { ...draft, setup: { ...setup, session: randomUUID() } } : draft;
}

/** The text that was sent stands above what was typed since, and so do its files. */
export function together(sent: Draft, typed: Draft): Draft {
  const text = [sent.text, typed.text].filter(Boolean).join("\n");
  return named({ ...typed, text, attachments: [...sent.attachments, ...typed.attachments] });
}

function draftFrom(stored: Record<string, unknown>, isNew: boolean, attachments: Attachment[]) {
  const { text: written, message, setup } = stored;
  const text = isText(written) ? written : "";
  if (!isNew) {
    return isText(message) ? { text, message, attachments } : named({ text, attachments });
  }
  const [choices, { session }] = [readChoices(setup), entries(setup)];
  return isText(message) && isText(session)
    ? { text, message, attachments, setup: { session, ...choices } }
    : named({ text, attachments, setup: choices });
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

/** A list without a list is the draft of an older version: it has no files. */
function readAttachments(value: unknown): Attachment[] | null {
  if (value === undefined) return [];
  if (!Array.isArray(value)) return null;
  const found = value.filter(isAttachment);
  return found.length === value.length ? found : null;
}

const KINDS: readonly unknown[] = ["picture", "file", "folder"];

function isAttachment(value: unknown): value is Attachment {
  const { id, kind, name, path, size, copy } = entries(value);
  return (
    isText(id) &&
    isText(name) &&
    KINDS.includes(kind) &&
    (path === null || isText(path)) &&
    (size === null || typeof size === "number") &&
    (copy === null || isText(copy))
  );
}

/** The stored object, or null when it is not one. */
function parse(stored: string): Record<string, unknown> | null {
  try {
    const value: unknown = JSON.parse(stored);
    return isRecord(value) ? value : null;
  } catch {
    return null;
  }
}

const isRecord = (value: unknown): value is Record<string, unknown> =>
  typeof value === "object" && value !== null && !Array.isArray(value);

const isText = (value: unknown): value is string => typeof value === "string";

/** Whatever it is, reading one of its entries does not fail. */
const entries = (value: unknown): Record<string, unknown> => Object(value ?? {});
