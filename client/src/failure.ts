import { signal } from "nsh";
import { AlertDialog } from "nsh/base";
import { t } from "nsh/i18n";

const open = signal(0);

/** Whether such a message stands in front of everything else. */
export const hasFailure = () => open() > 0;

/** Says why something did not work that has no place of its own on the screen. */
export async function tellFailure(title: string, reason?: string) {
  open.update((count) => count + 1);
  try {
    await AlertDialog.show({
      title,
      description: reason,
      actions: [{ id: "ok", label: t("failure.ok"), role: "cancel" }],
    });
  } finally {
    open.update((count) => count - 1);
  }
}
