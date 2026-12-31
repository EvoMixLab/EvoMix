/** The screens as the app shows them, with sessions that a test tells. */
import { host, mount } from "nsh";
import { Window } from "nsh/desktop";
import type { SessionSummary } from "evomix-native";
import { Shell } from "./components/Shell";
import { openSessions, take } from "./store/sessions";

host.on<SessionSummary[]>("sessions", take);

mount(() => {
  void openSessions();
  return (
    <Window id="main">
      <Shell />
    </Window>
  );
});
