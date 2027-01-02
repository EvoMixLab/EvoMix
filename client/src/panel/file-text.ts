import { t } from "nsh/i18n";
import type { Exact, FileChange } from "evomix-native";
import { folderName, shortPath } from "../format";
import type { ExactPiece } from "../ui/exact-runs";
import { flow, plain } from "./names";

/** A whole path, where "~" is the person's own folder. */
export function wholePath(path: Exact): readonly ExactPiece[] {
  const [first, ...others] = flow(path);
  if (first?.kind !== "text") return flow(path);
  return [{ ...first, text: shortPath(first.text) }, ...others];
}

/** A path from the folder of the session, or the whole one if it is somewhere else. */
export function pathPieces(path: Exact, folder: string): readonly ExactPiece[] {
  const [first, ...others] = flow(path);
  const inside = `${folder}/`;
  // The folder itself can have a slash at its end, and nothing would be left of it.
  const isFolder = first?.text === inside && others.length === 0;
  const isInside = first?.kind === "text" && first.text.startsWith(inside) && !isFolder;
  if (!isInside) return wholePath(path);
  return [{ ...first, text: first.text.slice(inside.length) }, ...others];
}

/** The names of a file and of everywhere it leads. */
export const placesOf = ({ path, to, leadsTo, toLeadsTo }: FileChange): (Exact | null)[] => [
  path,
  to,
  leadsTo,
  toLeadsTo,
];

/** Why else somebody should look twice at a file. */
export function fileWarnings(file: FileChange, folder: string): string[] {
  const replaced = file.difference.pieces.length > 0 ? "replaced" : "emptied";
  return [
    file.kind === "replace" ? t(`panel.${replaced}`) : "",
    file.isOutside ? t("panel.outside", { folder: folderName(folder) }) : "",
    placesOf(file).some((name) => name?.hasMarks) ? t("ui.hasHidden") : "",
  ].filter(Boolean);
}
