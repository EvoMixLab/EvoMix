import { t } from "nsh/i18n";
import type { Exact, FileChange } from "evomix-native";
import { folderName, shortPath } from "../format";
import type { ExactPiece } from "../ui/exact-runs";
import { plain } from "./names";

/** A path as people know it: from the folder of the session, or from their own folder. */
export function pathPieces({ pieces }: Exact, folder: string): ExactPiece[] {
  const [first, ...others] = pieces;
  if (first?.kind !== "text") return pieces;
  const inside = `${folder}/`;
  const isInside = first.text.startsWith(inside);
  const text = isInside ? first.text.slice(inside.length) : shortPath(first.text);
  return [{ ...first, text }, ...others];
}

/** Whether a path leads out of the folder of the session. One without a folder begins in there. */
export function isOutside(path: Exact, folder: string): boolean {
  const text = plain(path);
  const isInside = !text.startsWith("/") || text === folder || text.startsWith(`${folder}/`);
  return !isInside || text.split("/").includes("..");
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
