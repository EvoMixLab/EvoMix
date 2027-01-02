import { computed, effect } from "nsh";
import { Menu } from "nsh/desktop";
import { t } from "nsh/i18n";
import { chooseFiles } from "./attachment-input";
import { draftOf } from "./store/drafts";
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
  /** The message that the chosen files go to. Nothing goes while its storage is still read. */
  const target = computed(() => {
    const current = page();
    const sessionId =
      current.name === "new" ? null : current.name === "session" ? current.id : undefined;
    if (sessionId === undefined) return undefined;
    return draftOf(sessionId).draft() === undefined ? undefined : { session: sessionId };
  });
  effect(() => {
    const id = stoppable();
    const attach = target();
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
            label: t("attachment.menu"),
            shortcut: "mod+shift+a",
            disabled: attach === undefined,
            onSelect: () => {
              if (attach !== undefined) void chooseFiles(draftOf(attach.session).files);
            },
          },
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
