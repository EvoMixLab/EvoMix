import { signal, Storage } from "nsh";
import { Host } from "evomix-native";
import type { Problem } from "evomix-native";
import { failure } from "../attachment-problems";
import { readStored } from "./draft-read";
import type { Entry } from "./draft-read";
import { areKnown, session } from "./sessions";

/** What keeping or cleaning the attachments could not do. Shown beside the sessions. */
export const sweepProblems = signal<Problem[]>([]);

let started = false;

/**
 * Once the sessions are known, tells the host which attachments the drafts still hold. Runs once.
 * A draft that cannot be read keeps no list, so then nothing that is unsent is removed.
 */
export function startAttachmentSweep() {
  if (started || !areKnown()) return;
  started = true;
  void sweep().catch((error: unknown) => {
    sweepProblems.set([failure("attachmentLeftovers", {}, error)]);
  });
}

async function sweep() {
  const keys = (await Storage.keys()).filter((key) => key.startsWith("draft."));
  const kept: string[] = [];
  let isUnreadable = false;
  for (const key of keys) {
    const id = key.slice("draft.".length);
    const isNew = id === "new";
    // A draft of a session that is not known is on no screen, so it does not count.
    const counts = isNew || session(id) !== undefined;
    const entry = readStored(await Storage.getItem(key), isNew);
    if (entry.unreadable !== undefined) {
      if (counts) isUnreadable = true;
    } else {
      kept.push(...idsOf(entry));
    }
  }
  const problems = isUnreadable ? await Host.cleanAttachments() : await Host.keepAttachments(kept);
  sweepProblems.set(problems);
}

/** The attachments a draft holds, also those of a text that was on its way. */
function idsOf(entry: Entry): string[] {
  return [...entry.typed.attachments, ...(entry.sent?.attachments ?? [])].map(
    (attachment) => attachment.id,
  );
}
