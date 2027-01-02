import { computed, lifecycle, untracked } from "nsh";
import { reopenWindow } from "./quitting";
import { requestsOf } from "./requests";
import { page, sessions, show } from "./sessions";

/** The sessions that need an answer, the one that has waited longest first. */
export const waiting = computed(() =>
  sessions()
    .filter(({ state }) => state === "needsAnswer")
    .sort((one, other) => (one.waitsSince ?? 0) - (other.waitsSince ?? 0)),
);

const openSession = () => {
  const current = page();
  return current.name === "session" ? current.id : null;
};

/** Those of them that are not on the screen. */
export const waitingElsewhere = computed(() => waiting().filter(({ id }) => id !== openSession()));

/** Opens the one of those that has waited longest. */
export function openLongest() {
  const [longest] = untracked(waitingElsewhere);
  if (!longest) return;
  requestsOf(longest.id).seek();
  show({ name: "session", id: longest.id });
}

/**
 * Goes to the open request after the one that the person sees, and from the last one to the first. If
 * they see none, it begins with the first.
 */
export function goToNext() {
  const next = untracked(() => {
    const all = waiting().flatMap(({ id }) =>
      requestsOf(id)
        .numbers()
        .map((number) => ({ id, number })),
    );
    const open = openSession();
    const requests = open === null ? undefined : requestsOf(open);
    const isMinimized = lifecycle() === "background";
    const seen = !isMinimized && requests?.isInView ? requests.shown()?.number : undefined;
    const place = all.findIndex(({ id, number }) => id === open && number === seen);
    return all[(place + 1) % all.length];
  });
  if (!next) return;
  requestsOf(next.id).seek(next.number);
  show({ name: "session", id: next.id });
  reopenWindow();
}
