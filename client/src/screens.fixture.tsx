/** The screens as the app shows them. A test tells the sessions and what is in them. */
import { host, mount } from "nsh";
import { Window } from "nsh/desktop";
import type { News, Part, SessionSummary, ToolText } from "evomix-native";
import { Shell } from "./components/Shell";
import type { Source } from "./store/conversation";
import { openSessions, take } from "./store/sessions";

host.on<SessionSummary[]>("sessions", take);

const source = (session: string): Source => ({
  earlier: () => host.call<Part>("earlier", session),
  follow: (listener) => {
    const stop = host.on<News>(`news.${session}`, (news) => {
      // As in the host, nothing comes after a problem.
      if (news.problem) stop();
      listener(news);
    });
    return stop;
  },
  toolText: (event, whole) => host.call<ToolText>("toolText", { event, whole }),
});

mount(() => {
  void openSessions();
  return (
    <Window id="main">
      <Shell source={source} />
    </Window>
  );
});
