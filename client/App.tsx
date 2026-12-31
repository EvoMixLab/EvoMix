import { mount } from "nsh";
import { Window } from "nsh/desktop";
import { Shell } from "./src/components/Shell";
import { openSessions } from "./src/store/sessions";

mount(() => {
  void openSessions();
  return (
    <Window id="main">
      <Shell />
    </Window>
  );
});
