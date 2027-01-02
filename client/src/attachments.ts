import type { Attachment } from "evomix-native";
import { t } from "nsh/i18n";
import { fileURLToPath } from "url";
import { size, tenths } from "./format";

/** A picture that has a copy to show, in a frame or large. */
export type PictureAttachment = Attachment & { copy: string };

const ENDING = /\.([\p{L}\p{N}]{1,5})$/u;
const MEGABYTE = 1_000_000;
const GIGABYTE = 1_000_000_000;
// From here on, tenths of a megabyte would round up to 1,000.0 MB, so the gigabyte is shown.
const GIGABYTE_FROM = 999_950_000;

/** "PNG, 1.5 MB", "PDF, 119 KB", "File, 2 KB" or "Folder": what a tile says under its name. */
export function about(attachment: Attachment): string {
  if (attachment.kind === "folder") return t("attachment.folder");
  const kind = kindOf(attachment.name);
  if (attachment.size === null) return kind;
  return t("attachment.about", { kind, size: sizeOf(attachment.size) });
}

/** The ending of the name in capitals when it is short, otherwise "File". */
function kindOf(name: string): string {
  const ending = ENDING.exec(name)?.[1];
  return ending ? ending.toUpperCase() : t("attachment.file");
}

function sizeOf(bytes: number): string {
  if (bytes >= GIGABYTE_FROM) return t("attachment.gigabytes", { number: tenths(bytes / GIGABYTE) });
  if (bytes >= MEGABYTE) return t("attachment.megabytes", { number: tenths(bytes / MEGABYTE) });
  return size(bytes);
}

/** A picture that has a copy to show. */
export function isPicture(attachment: Attachment): attachment is PictureAttachment {
  return attachment.kind === "picture" && attachment.copy !== null;
}

/**
 * Where the Finder can show an attachment, in the order to try: the person's own file, then the copy.
 * The copy is converted only when it is reached, so a file that the Finder shows from its own path
 * never needs its copy.
 */
export function* finderPaths(attachment: Attachment): Generator<string> {
  if (attachment.path !== null) yield attachment.path;
  if (attachment.copy !== null) yield fileURLToPath(attachment.copy);
}
