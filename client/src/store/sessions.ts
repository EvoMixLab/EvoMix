import { batch, computed, signal, untracked } from "nsh";
import type { Accessor } from "nsh";
import { Host } from "evomix-native";
import type { Problem, SessionSummary } from "evomix-native";
import { lookForAgents } from "./agents";
import { mistake } from "./mistake";

/** What stands beside the list. */
export type Page =
  | { name: "new" }
  | { name: "session"; id: string }
  | { name: "server" }
  | { name: "gallery" };

const shown = signal<Page>({ name: "new" });
/** Undefined until the host has told its sessions. */
const known = signal<ReadonlyMap<string, SessionSummary> | undefined>(undefined);
const news = signal<ReadonlySet<string>>(new Set());
const trouble = signal<Problem | null>(null);
const isBusy = signal(false);

/** Without a reference to this function, no more news would come. */
let stopListening: (() => void) | undefined;

export const page: Accessor<Page> = shown;

export function show(next: Page) {
  shown.set(next);
  if (next.name === "session") {
    news.update((marked) => new Set([...marked].filter((id) => id !== next.id)));
  }
}

/** The newest message first. */
export const sessions = computed(() =>
  [...(known()?.values() ?? [])].sort((one, other) => other.lastMessage - one.lastMessage),
);

export const session = (id: string) => known()?.get(id);

/** Whether the host has told its sessions. */
export const areKnown = () => known() !== undefined;

/** Whether a session has finished and the person has not opened it since. */
export const isNews = (id: string) => news().has(id);

/** What keeps the sessions from opening. */
export const problem: Accessor<Problem | null> = trouble;
export const isOpening: Accessor<boolean> = isBusy;

/** Opens the sessions and follows them. After a problem, it tries again. */
export async function openSessions() {
  if (untracked(isBusy)) return;
  isBusy.set(true);
  try {
    const found = await Host.open();
    if (found === null) {
      stopListening ??= Host.onSessions(take);
      // Reading the person's shell can take a second, so this does not wait for the first session.
      void lookForAgents();
    }
    trouble.set(found);
  } catch (error) {
    trouble.set(mistake(error));
  } finally {
    isBusy.set(false);
  }
}

/** Takes sessions that are new or have changed. */
export function take(changed: readonly SessionSummary[]) {
  untracked(() => {
    const before = known();
    const next = new Map(before);
    const finished = new Set(news());
    const current = shown();
    for (const session of changed) {
      next.set(session.id, session);
      const isOpen = current.name === "session" && current.id === session.id;
      // Those that the host tells first have finished in an earlier run of the app.
      if (before && !isOpen && hasFinished(before.get(session.id), session)) {
        finished.add(session.id);
      }
    }
    batch(() => {
      known.set(next);
      news.set(finished);
    });
  });
}

/** It can start and finish so fast that nobody sees it work. Then only its last message is new. */
function hasFinished(before: SessionSummary | undefined, now: SessionSummary) {
  const isSame = before?.state === "finished" && before.lastMessage === now.lastMessage;
  return now.state === "finished" && !isSame;
}
