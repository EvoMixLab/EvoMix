import { randomUUID } from "crypto";
import { basename } from "path";
import { fileURLToPath } from "url";
import { announce, signal, untracked } from "nsh";
import type { Accessor } from "nsh";
import { t } from "nsh/i18n";
import { Host } from "evomix-native";
import type { Attachment, Problem } from "evomix-native";
import { visibleName } from "../file-name";
import { failure } from "../attachment-problems";
import type { Draft } from "./draft-read";

/** The most attachments that one message can have. The host checks the same number. */
export const MOST_ATTACHMENTS = 50;

/** What is added: a file by its path or address, or the bytes of a picture or a text. */
export type Source =
  | { kind: "file"; file: string }
  | { kind: "data"; name: string; bytes: () => Promise<Uint8Array> };

/** A file that is being prepared. It is not in the message yet. */
export interface Preparing {
  key: string;
  name: string;
}

/** The files of one message. They are prepared at the same time, and are added in the order they were added. */
export interface Files {
  add: (sources: Source[]) => void;
  /** Takes an attachment out of the message, and tells the host that it is gone. */
  remove: (id: string) => void;
  /** Stops preparing a file. If the host has prepared it already, its copy is removed. */
  cancel: (key: string) => void;
  report: (problems: Problem[]) => void;
  /** The name of an attachment that was taken out, so that a problem about its copy can still name it. */
  takenOutName: (id: string) => string | undefined;
  /** Forgets the problems, because the message has been sent. */
  clear: () => void;
  preparing: Accessor<Preparing[]>;
  problems: Accessor<Problem[]>;
}

/** The part of a composer that the files change. */
export interface FilesOwner {
  draft: () => Draft | undefined;
  change: (change: Partial<Omit<Draft, "message">>) => void;
}

interface Item {
  key: string;
  source: Source;
  /** The place of the file in the order in which files were added. */
  order: number;
}

const COUNT_PROBLEM: Problem = {
  code: "attachmentCount",
  path: null,
  reason: null,
  repository: null,
  attachment: null,
};

/** The name that a source is shown with. */
export function nameOfSource(source: Source): string {
  if (source.kind === "data") return source.name;
  const path = source.file.startsWith("file:") ? fileURLToPath(source.file) : source.file;
  return basename(path);
}

const attach = (source: Source) =>
  source.kind === "file"
    ? Host.attachFile(source.file)
    : source.bytes().then((bytes) => Host.attachData(source.name, bytes));

/** Removes the host's copy of an attachment that the message does not keep. A problem names the attachment. */
function release(id: string, report: (found: Problem[]) => void) {
  void Host.detach(id).then(
    (gone) => {
      if (gone) report([{ ...gone, path: null, attachment: id }]);
    },
    (error: unknown) => report([failure("attachmentRemove", { attachment: id }, error)]),
  );
}

/**
 * Puts an attachment before the first one whose file was added later. Attachments that were already
 * there have no order, so they come first.
 */
function insertInOrder(
  held: Attachment[],
  added: Attachment,
  order: number,
  orders: ReadonlyMap<string, number>,
): Attachment[] {
  const later = held.findIndex((attachment) => (orders.get(attachment.id) ?? 0) > order);
  const at = later === -1 ? held.length : later;
  return [...held.slice(0, at), added, ...held.slice(at)];
}

export function openFiles(owner: FilesOwner): Files {
  const preparing = signal<Preparing[]>([]);
  const problems = signal<Problem[]>([]);
  const orders = new Map<string, number>();
  const takenOut = new Map<string, string>();
  let lastOrder = 0;
  const isWanted = (key: string) => untracked(preparing).some((item) => item.key === key);
  const stop = (key: string) =>
    preparing.set(untracked(preparing).filter((item) => item.key !== key));
  const report = (found: Problem[]) => problems.set([...untracked(problems), ...found]);

  /** Adds the file if it is still wanted. Otherwise the host's copy of it is removed. */
  const prepare = async ({ key, source, order }: Item) => {
    if (!isWanted(key)) return;
    const answer = await attach(source).catch((error: unknown) => ({
      attachment: null,
      problem: failure("attachmentStore", { path: nameOfSource(source) }, error),
    }));
    const wanted = isWanted(key);
    stop(key);
    const now = untracked(owner.draft);
    if (answer.attachment && wanted && now) {
      orders.set(answer.attachment.id, order);
      const attachments = insertInOrder(now.attachments, answer.attachment, order, orders);
      owner.change({ attachments });
      announce(t("attachment.added", { name: visibleName(answer.attachment.name) }));
    } else if (answer.attachment) {
      release(answer.attachment.id, report);
    }
    if (answer.problem && wanted) report([answer.problem]);
  };

  const add = (sources: Source[]) => {
    const now = untracked(owner.draft);
    problems.set([]);
    if (!now || sources.length === 0) return;
    const held = now.attachments.length + untracked(preparing).length;
    if (held + sources.length > MOST_ATTACHMENTS) {
      report([COUNT_PROBLEM]);
      return;
    }
    const items = sources.map((source): Item => {
      lastOrder += 1;
      return { key: randomUUID(), source, order: lastOrder };
    });
    const started = items.map(({ key, source }) => ({ key, name: nameOfSource(source) }));
    preparing.set([...untracked(preparing), ...started]);
    // Each file starts at once, so that a slow one does not hold up the others.
    for (const item of items) {
      void prepare(item).catch((error: unknown) => {
        stop(item.key);
        report([failure("attachmentStore", { path: nameOfSource(item.source) }, error)]);
      });
    }
  };

  return {
    add,
    remove(id) {
      const now = untracked(owner.draft);
      if (!now) return;
      const taken = now.attachments.find((attachment) => attachment.id === id);
      if (taken) {
        takenOut.set(id, taken.name);
        announce(t("attachment.removed", { name: visibleName(taken.name) }));
      }
      const attachments: Attachment[] = now.attachments.filter((attachment) => attachment.id !== id);
      owner.change({ attachments });
      release(id, report);
    },
    cancel: stop,
    report,
    takenOutName: (id) => takenOut.get(id),
    clear: () => problems.set([]),
    preparing,
    problems,
  };
}
