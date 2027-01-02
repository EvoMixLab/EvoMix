import { Clipboard } from "nsh";
import { t } from "nsh/i18n";
import { tellFailure } from "../failure";

/** Copies a text, or says that this did not work. */
export async function copy(text: string) {
  const result = await Clipboard.writeText(text).catch(() => "failed");
  if (result === "failed") await tellFailure(t("ui.notCopied"), t("ui.copyAgain"));
}
