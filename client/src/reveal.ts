import { revealPath } from "nsh/desktop";
import { t } from "nsh/i18n";
import { tellFailure } from "./failure";

/** Shows a file or folder in the Finder, or says why that does not work. */
export async function showInFinder(path: string) {
  await showFirstInFinder([path]);
}

/** Shows the first of these that the Finder can show, or says why none of them can. */
export async function showFirstInFinder(paths: Iterable<string>) {
  const reasons: string[] = [];
  for (const path of paths) {
    try {
      await revealPath(path);
      return;
    } catch (error) {
      const reason = error instanceof Error ? error.message : String(error);
      reasons.push(`${path}\n${reason}`);
    }
  }
  await tellFailure(t("finder.failed"), reasons.join("\n\n"));
}
