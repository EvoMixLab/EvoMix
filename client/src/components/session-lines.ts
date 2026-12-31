import { CircleAlert, CircleCheck, MessageCircleQuestionMark } from "lucide";
import { computed, locale, localeSettings } from "nsh";
import type { Accessor } from "nsh";
import { t } from "nsh/i18n";
import type { SessionState, SessionSummary } from "evomix-native";
import { folderName, when } from "../format";
import { isNews, sessions } from "../store/sessions";
import type { ListItem } from "../ui/list";

type Sign = Pick<ListItem, "icon" | "tone" | "busy">;

/** A session that has finished or was stopped waits for nobody, so it has none. */
const SIGNS: Partial<Record<SessionState, Sign>> = {
  working: { busy: true },
  needsAnswer: { icon: MessageCircleQuestionMark, tone: "warning" },
  failed: { icon: CircleAlert, tone: "destructive" },
};
const NEWS: Sign = { icon: CircleCheck, tone: "success" };

function line(session: SessionSummary, now: number): ListItem {
  const { id, title, state, folder, lastMessage } = session;
  return {
    id,
    title,
    detail: [t(`states.${state}`), folderName(folder)].join(t("separator")),
    trailing: when(lastMessage, now),
    ...SIGNS[state],
  };
}

/**
 * A line for each session, the newest message first. There can be thousands, so only the line of a
 * session that has changed is made again.
 */
export function sessionLines(now: Accessor<number>) {
  const made = computed(() => {
    // Every line depends on these.
    void [now(), locale(), localeSettings()];
    return new WeakMap<SessionSummary, ListItem>();
  });
  return computed(() =>
    sessions().map((session) => {
      const known = made().get(session) ?? line(session, now());
      made().set(session, known);
      return session.state === "finished" && isNews(session.id) ? { ...known, ...NEWS } : known;
    }),
  );
}
