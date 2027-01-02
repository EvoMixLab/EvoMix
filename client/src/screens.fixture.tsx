/** The screens as the app shows them. A test tells the sessions and what is in them. */
import { host, mount } from "nsh";
import { Window } from "nsh/desktop";
import type { News, Part, SessionSummary, ToolText } from "evomix-native";
import { Shell } from "./components/Shell";
import { showMenus } from "./menu-bar";
import type { Source } from "./store/conversation";
import { listenForQuitting } from "./store/quitting";
import { askForTitle } from "./store/renaming";
import { openSessions, take } from "./store/sessions";
import { isWindowOpen, windowClosed } from "./store/window";

host.on<SessionSummary[]>("sessions", take);
// A test cannot choose Rename… in the menu bar.
host.on<string>("rename", askForTitle);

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
  listenForQuitting();
  showMenus();
  return (
    <Window
      id="main"
      open={isWindowOpen()}
      onOpenChange={({ open }) => {
        if (!open) windowClosed();
      }}
    >
      <Shell source={source} />
    </Window>
  );
});
