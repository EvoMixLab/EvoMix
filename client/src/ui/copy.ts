import { Clipboard } from "nsh";
import { AlertDialog } from "nsh/base";
import { t } from "nsh/i18n";

/** Copies a text, or says that this did not work. */
export async function copy(text: string) {
  const result = await Clipboard.writeText(text).catch(() => "failed");
  if (result !== "failed") return;
  await AlertDialog.show({
    title: t("ui.notCopied"),
    description: t("ui.copyAgain"),
    actions: [{ id: "close", label: t("ui.close"), role: "cancel" }],
  });
}
