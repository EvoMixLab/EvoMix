import { computed, untracked } from "nsh";
import { Host } from "evomix-native";
import type { AgentKind } from "evomix-native";
import { agents } from "./agents";
import { draftOf } from "./drafts";
import type { Choices } from "./drafts";
import { areKnown, page, sessions, show } from "./sessions";

const FOLDERS = 8;

/** The text and the choices for the next session. */
export const box = draftOf(null);

const setup = () => box.draft()?.setup;
export const folder = () => setup()?.folder ?? null;
export const model = () => setup()?.model ?? null;

/** The agents that can be used. Undefined while EvoMix looks for them. */
const ready = computed(() => {
  const usable = agents()?.agents.filter((report) => report.status === "ready");
  return usable?.map((report) => report.agent);
});

/** The chosen one, if it can be used. Without a choice, the only one that can. */
export const agent = computed((): AgentKind | null => {
  const chosen = setup()?.agent ?? null;
  const usable = ready();
  if (!usable) return chosen;
  if (chosen) return usable.includes(chosen) ? chosen : null;
  return usable.length === 1 ? usable[0]! : null;
});

/** The folders of the latest sessions, and the chosen one. */
export const folders = computed(() => {
  const chosen = folder();
  const last = [...new Set(sessions().map((session) => session.folder))].slice(0, FOLDERS);
  return chosen === null || last.includes(chosen) ? last : [chosen, ...last];
});

export function choose(change: Partial<Choices>) {
  const known = untracked(setup);
  // The only agent that can be used is chosen with the first choice, and then stays.
  if (known) box.change({ setup: { ...known, agent: known.agent ?? untracked(agent), ...change } });
}

/** Whether the session could start, apart from its text. */
export const canStart = () =>
  areKnown() &&
  !box.isSending() &&
  box.files.preparing().length === 0 &&
  folder() !== null &&
  agent() !== null;

/** Starts the session and shows it. */
export async function start() {
  // The next session has this agent too, also when it was the only one.
  if (!untracked(setup)?.agent) choose({});
  const chosen = untracked(setup);
  if (!chosen?.agent || chosen.folder === null) return;
  const { session: id, model: choice } = chosen;
  const begun = { id, agent: chosen.agent, folder: chosen.folder, model: choice?.id ?? null };
  const hasBegun = await box.send(({ text, message, attachments }) =>
    Host.start({
      ...begun,
      message,
      text,
      attachments: attachments.map((attachment) => attachment.id),
    }),
  );
  if (hasBegun && untracked(page).name === "new") {
    show({ name: "session", id, hasJustBegun: true });
  }
}
