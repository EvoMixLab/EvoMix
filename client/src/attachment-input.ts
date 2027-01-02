import { untracked } from "nsh";
import type { PasteEvent } from "nsh";
import { t } from "nsh/i18n";
import { FileDialog } from "nsh/desktop";
import type { Problem } from "evomix-native";
import { NOT_SAVED_AS_FILE, failure } from "./attachment-problems";
import type { Files, Source } from "./store/draft-files";
import type { DraftBox } from "./store/drafts";

/** A text longer than this is not typed into the field. It becomes a text file of its own. */
const LONGEST_TEXT = 1_000_000;
const ADDRESS = /^https?:\/\/\S+$/;

/** What a paste or a drop leaves for the text field, and the files and problems it brings. */
export interface Taken {
  text: string;
  sources: Source[];
  problems: Problem[];
}

/** What a drop brings. A file with an address is added by it, and one without is added by its bytes. */
export interface Dropped {
  uris: string[];
  links: string[];
  files: { file: File | null; name: string; status: "read" | "tooLarge" }[];
}

/** The rules of a paste: copied files are added, and a picture is kept as a picture. */
export function takenFromPaste(pasted: PasteEvent): Taken {
  const problems = pasted.tooLarge.map((file) => largeProblem(file.name));
  if (pasted.uris.length > 0) {
    return { text: "", sources: pasted.uris.map(fileSource), problems };
  }
  // Browsers copy the address of a picture as text, so that address is not what the person pastes.
  const trimmed = pasted.text.trim();
  const isPicture = pasted.files.length > 0 && (trimmed === "" || ADDRESS.test(trimmed));
  if (isPicture) return { text: "", sources: pasted.files.map(pictureSource), problems };
  if (pasted.text.length > LONGEST_TEXT) {
    return { text: "", sources: [textSource(pasted.text)], problems };
  }
  return { text: pasted.text, sources: [], problems };
}

/** The rules of a drop: files are added, and web links go into the text. */
export function takenFromDrop(dropped: Dropped): Taken {
  const problems = dropped.files
    .filter((file) => file.status === "tooLarge")
    .map((file) => largeProblem(file.name));
  const text = dropped.links.join("\n");
  if (dropped.uris.length > 0) return { text, sources: dropped.uris.map(fileSource), problems };
  const sources = dropped.files.flatMap(({ file, name, status }) =>
    file !== null && status === "read" ? [dataSource(name, file)] : [],
  );
  return { text, sources, problems };
}

/** Adds what a paste brings, and returns the text that goes into the field. */
export function pasteInto(box: DraftBox, pasted: PasteEvent): string {
  const taken = takenFromPaste(pasted);
  box.files.add(taken.sources);
  box.files.report(taken.problems);
  return taken.text;
}

/** Whether the message can take files now. While it is in doubt, whether it has been sent, it cannot. */
export function canTakeFiles(box: DraftBox): boolean {
  return untracked(box.draft) !== undefined;
}

/** Adds what a drop brings. Links are added to the end of the text. A message in doubt takes nothing. */
export function dropInto(box: DraftBox, dropped: Dropped) {
  if (!canTakeFiles(box)) return;
  const taken = takenFromDrop(dropped);
  box.files.add(taken.sources);
  box.files.report(taken.problems);
  if (taken.text === "") return;
  const text = untracked(box.draft)?.text ?? "";
  box.change({ text: [text, taken.text].filter((part) => part !== "").join("\n") });
}

/** The paperclip and the menu: the files that are chosen are added to the message. */
export async function chooseFiles(files: Files): Promise<void> {
  const paths = await FileDialog.openFiles().catch((error: unknown) => {
    files.report([failure("attachmentAccess", {}, error)]);
    return [];
  });
  if (paths.length > 0) files.add(paths.map(fileSource));
}

const fileSource = (file: string): Source => ({ kind: "file", file });

function pictureSource(file: File): Source {
  return dataSource(t("attachment.pastedPicture"), file);
}

function textSource(text: string): Source {
  return {
    kind: "data",
    name: t("attachment.pastedText"),
    bytes: async () => new TextEncoder().encode(text),
  };
}

function dataSource(name: string, file: File): Source {
  return { kind: "data", name, bytes: async () => new Uint8Array(await file.arrayBuffer()) };
}

/** The problem of data that is too large. It is not a file yet, so the person saves it as one first. */
function largeProblem(name: string): Problem {
  return {
    code: "attachmentLarge",
    path: name,
    reason: NOT_SAVED_AS_FILE,
    repository: null,
    attachment: null,
  };
}
