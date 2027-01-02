import { signal, untracked } from "nsh";
import type { Accessor } from "nsh";
import { Host } from "evomix-native";
import type { Problem } from "evomix-native";
import { mistake } from "./mistake";
import { session } from "./sessions";

/** A session that is about to get a new title. */
export interface Renaming {
  session: string;
  /** What people saw when the dialog opened. */
  before: string;
  /** What is in the field. */
  title: string;
  isSaving: boolean;
  /** Why the last try did not work. */
  problem: Problem | null;
}

const current = signal<Renaming | null>(null);
export const renaming: Accessor<Renaming | null> = current;

/** Asks for a new title of this session. */
export function askForTitle(id: string) {
  untracked(() => {
    const before = session(id)?.title;
    // The menu bar can ask once more while the dialog is open.
    if (before === undefined || current() !== null) return;
    current.set({ session: id, before, title: before, isSaving: false, problem: null });
  });
}

export function writeTitle(title: string) {
  current.update((asked) => asked && { ...asked, title });
}

/** The session keeps its title. Nobody can take back one that the host is saving. */
export const leaveTitle = () => current.update((asked) => (asked?.isSaving ? asked : null));

export async function saveTitle() {
  const asked = untracked(current);
  if (!asked || asked.isSaving) return;
  // Stored as the person's own, an automatic title could not change any more.
  if (asked.title.trim() === asked.before) return leaveTitle();
  current.set({ ...asked, isSaving: true, problem: null });
  const problem = await Host.rename(asked.session, asked.title).catch(mistake);
  // Somebody can have gone on writing.
  const now = untracked(current) ?? asked;
  current.set(problem ? { ...now, isSaving: false, problem } : null);
}
