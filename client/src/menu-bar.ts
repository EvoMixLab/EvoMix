import { computed, effect } from "nsh";
import { Menu } from "nsh/desktop";
import { t } from "nsh/i18n";
import { reopenWindow } from "./store/quitting";
import { canStop, page, session, show, stopAgent } from "./store/sessions";

/** Shows the menus of EvoMix. nsh adds the standard ones, such as Edit and Window. */
export function showMenus() {
  /** The open session, if its agent can be stopped. */
  const stoppable = computed(() => {
    const current = page();
    const open = current.name === "session" ? session(current.id) : undefined;
    return open && canStop(open) ? open.id : null;
  });
  effect(() => {
    const id = stoppable();
    Menu.setApplicationMenu([
      {
        label: t("menuBar.file"),
        submenu: [
          {
            label: t("sidebar.newSession"),
            shortcut: "mod+n",
            onSelect: () => {
              show({ name: "new" });
              reopenWindow();
            },
          },
        ],
      },
      {
        label: t("menuBar.session"),
        submenu: [
          {
            label: t("session.stopAgent"),
            shortcut: "mod+.",
            disabled: id === null,
            onSelect: () => {
              if (id !== null) void stopAgent(id);
            },
          },
        ],
      },
    ]);
  });
}
