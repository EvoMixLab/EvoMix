import { AlertDialog } from "nsh/base";
import { revealPath } from "nsh/desktop";
import { t } from "nsh/i18n";

/** Shows a file or folder in the Finder, or says why that does not work. */
export async function showInFinder(path: string) {
  try {
    await revealPath(path);
  } catch (error) {
    await AlertDialog.show({
      title: t("finder.failed"),
      description: `${path}\n${error instanceof Error ? error.message : String(error)}`,
      actions: [{ id: "ok", label: t("finder.ok"), role: "cancel" }],
    });
  }
}
