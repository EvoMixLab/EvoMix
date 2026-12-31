import { AlertDialog } from "nsh/base";
import { t } from "nsh/i18n";

/** Says why something did not work that has no place of its own on the screen. */
export async function tellFailure(title: string, reason?: string) {
  await AlertDialog.show({
    title,
    description: reason,
    actions: [{ id: "ok", label: t("failure.ok"), role: "cancel" }],
  });
}
