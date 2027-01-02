import { randomUUID } from "crypto";
import { basename } from "path";
import { fileURLToPath } from "url";
import { signal, untracked } from "nsh";
import type { Accessor } from "nsh";
import { Host } from "evomix-native";
import type { Attachment, Problem } from "evomix-native";
import type { Draft } from "./draft-read";
import { mistake } from "./mistake";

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

/** The files of one message. They are prepared one after another, so that they keep their order. */
export interface Files {
  add: (sources: Source[]) => void;
  /** Takes an attachment out of the message, and tells the host that it is gone. */
  remove: (id: string) => void;
  /** Stops preparing a file. If the host has prepared it already, its copy is removed. */
  cancel: (key: string) => void;
  report: (problems: Problem[]) => void;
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

export function openFiles(owner: FilesOwner): Files {
  const preparing = signal<Preparing[]>([]);
  const problems = signal<Problem[]>([]);
  let queue: Promise<void> = Promise.resolve();
  const isWanted = (key: string) => untracked(preparing).some((item) => item.key === key);
  const stop = (key: string) =>
    preparing.set(untracked(preparing).filter((item) => item.key !== key));
  const report = (found: Problem[]) => problems.set([...untracked(problems), ...found]);
  const release = (id: string) => {
    void Host.detach(id)
      .catch(mistake)
      .then((gone) => {
        if (gone) report([gone]);
      });
  };

  /** Adds the file if it is still wanted. Otherwise the host's copy of it is removed. */
  const prepare = async ({ key, source }: Item) => {
    if (!isWanted(key)) return;
    const answer = await attach(source).catch((error: unknown) => ({
      attachment: null,
      problem: mistake(error),
    }));
    const wanted = isWanted(key);
    stop(key);
    const now = untracked(owner.draft);
    if (answer.attachment && wanted && now) {
      owner.change({ attachments: [...now.attachments, answer.attachment] });
    } else if (answer.attachment) {
      release(answer.attachment.id);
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
    const items = sources.map((source) => ({ key: randomUUID(), source }));
    const started = items.map(({ key, source }) => ({ key, name: nameOfSource(source) }));
    preparing.set([...untracked(preparing), ...started]);
    for (const item of items) {
      queue = queue.then(() => prepare(item)).catch((error: unknown) => report([mistake(error)]));
    }
  };

  return {
    add,
    remove(id) {
      const now = untracked(owner.draft);
      if (!now) return;
      const attachments: Attachment[] = now.attachments.filter((attachment) => attachment.id !== id);
      owner.change({ attachments });
      release(id);
    },
    cancel: stop,
    report,
    preparing,
    problems,
  };
}
