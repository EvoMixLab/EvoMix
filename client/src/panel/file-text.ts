import { t } from "nsh/i18n";
import type { Exact, FileChange } from "evomix-native";
import { folderName, shortPath } from "../format";
import type { ExactPiece } from "../ui/exact-runs";
import { flow, plain } from "./names";

/** A path as people know it: from the folder of the session, or from their own folder. */
export function pathPieces(path: Exact, folder: string): readonly ExactPiece[] {
  const pieces = flow(path);
  const [first, ...others] = pieces;
  if (first?.kind !== "text") return pieces;
  const inside = `${folder}/`;
  // The folder itself can have a slash at its end, and nothing would be left of it.
  const isFolder = first.text === inside && others.length === 0;
  const isInside = first.text.startsWith(inside) && !isFolder;
  const text = isInside ? first.text.slice(inside.length) : shortPath(first.text);
  return [{ ...first, text }, ...others];
}

/** Whether a path leads out of the folder of the session. One like "src/a.ts" begins in there. */
export function isOutside({ original }: Exact, folder: string): boolean {
  // Nobody knows where a path leads whose middle is missing.
  if (original === null) return true;
  const isInside =
    !/^[/~]/.test(original) || original === folder || original.startsWith(`${folder}/`);
  return !isInside || original.split("/").includes("..");
}

/** What happens to a file, unless its content changes. */
export function fate({ kind, to }: FileChange): string {
  if (kind === "create") return t("panel.new");
  if (kind === "delete") return t("panel.deleted");
  return to ? t("panel.moved", { path: shortPath(plain(to)) }) : "";
}

export const outside = (folder: string) => t("panel.outside", { folder: folderName(folder) });

/** Why somebody should look twice at a file. */
export function fileWarnings(file: FileChange, folder: string): string[] {
  const { leadsTo, path, to } = file;
  return [
    file.isOutside ? outside(folder) : "",
    leadsTo ? t("panel.leadsTo", { path: shortPath(plain(leadsTo)) }) : "",
    [path, to, leadsTo].some((name) => name?.hasMarks) ? t("ui.hasHidden") : "",
  ].filter(Boolean);
}
