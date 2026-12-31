import { mount } from "nsh";
import { Application, Window } from "nsh/desktop";
import { Shell } from "./src/components/Shell";
import { showMenus } from "./src/menu-bar";
import { listenForQuitting, reopenWindow } from "./src/store/quitting";
import { openSessions } from "./src/store/sessions";
import { isWindowOpen, windowClosed } from "./src/store/window";

mount(() => {
  void openSessions();
  listenForQuitting();
  showMenus();
  Application.on("reopen", reopenWindow);
  return (
    <Window
      id="main"
      open={isWindowOpen()}
      onOpenChange={({ open }) => {
        if (!open) windowClosed();
      }}
    >
      <Shell />
    </Window>
  );
});
