import { revealPath } from "nsh/desktop";
import { t } from "nsh/i18n";
import { tellFailure } from "./failure";

/** Shows a file or folder in the Finder, or says why that does not work. */
export async function showInFinder(path: string) {
  try {
    await revealPath(path);
  } catch (error) {
    const reason = error instanceof Error ? error.message : String(error);
    await tellFailure(t("finder.failed"), `${path}\n${reason}`);
  }
}
