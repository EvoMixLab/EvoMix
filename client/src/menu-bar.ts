import { cleanup, computed, effect, keymap, lifecycle, untracked } from "nsh";
import { Menu } from "nsh/desktop";
import { t } from "nsh/i18n";
import { reopenWindow } from "./store/quitting";
import { askForTitle, leaveTitle } from "./store/renaming";
import { decision, isCovered } from "./store/requests";
import { canStop, page, session, show, stopAgent } from "./store/sessions";

/** Each does the same as a button of the request on the screen. */
const ALLOW_KEYS = "mod+alt+enter";
const REFUSE_KEYS = "mod+alt+backspace";

const fileMenu = () => ({
  label: t("menuBar.file"),
  submenu: [
    {
      label: t("sidebar.newSession"),
      shortcut: "mod+n",
      onSelect: () => {
        leaveTitle();
        show({ name: "new" });
        reopenWindow();
      },
    },
  ],
});

/** Shows the menus of EvoMix. nsh adds the standard ones, such as Edit and Window. */
export function showMenus() {
  /** The open session, if the list knows it. */
  const opened = () => {
    const current = page();
    return current.name === "session" ? session(current.id) : undefined;
  };
  /** The open session, if its agent can be stopped. */
  const stoppable = computed(() => {
    const open = opened();
    return open && canStop(open) ? open.id : null;
  });
  /** The open session, if it can get a new title now. */
  const renamable = computed(() => (isCovered() ? null : (opened()?.id ?? null)));
  const isInView = () => lifecycle() !== "background" && !isCovered();
  /** What the person can decide. */
  const decidable = computed(() => (isInView() ? decision() : null));
  const allow = () => untracked(decidable)?.onAllow();
  const refuse = () => untracked(decidable)?.onRefuse();
  // Without a request they still take their keys, so that a late press deletes no text.
  const keys = { [ALLOW_KEYS]: allow, [REFUSE_KEYS]: refuse };
  cleanup(keymap.bind(keys, { when: "always" }));
  effect(() => {
    const id = stoppable();
    const renamed = renamable();
    const buttons = decidable();
    Menu.setApplicationMenu([
      fileMenu(),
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
          {
            label: buttons?.allow ?? t("panel.allowOnce"),
            shortcut: ALLOW_KEYS,
            disabled: buttons === null,
            onSelect: allow,
          },
          {
            label: buttons?.refuse ?? t("panel.refuse"),
            shortcut: REFUSE_KEYS,
            disabled: buttons === null,
            onSelect: refuse,
          },
          { type: "separator" },
          {
            label: t("rename.ask"),
            disabled: renamed === null,
            onSelect: () => {
              if (renamed !== null) askForTitle(renamed);
              reopenWindow();
            },
          },
        ],
      },
    ]);
  });
}
