import { computed, locale } from "nsh";
import { t } from "nsh/i18n";

/**
 * A part of a text that people have to see as it is, or a mark for what they could not see; the parts
 * are drawn as they are, so whoever makes them has to find what is hidden.
 */
export interface ExactPiece {
  kind: "text" | "character" | "emptyLines" | "spaces" | "tabs" | "blanks";
  /** The text, or the name of the hidden character, such as "U+202E". */
  text: string;
  /** How many characters or lines a mark stands for. Blanks are spaces and tabs. */
  count: number;
}

export interface Run {
  text: string;
  /** What is invisible takes part in the order of the text, but nobody sees, copies or hears it. */
  look: "plain" | "mark" | "invisible";
}

const FROM_RIGHT =
  "[\\u0590-\\u08ff\\ufb1d-\\ufdff\\ufe70-\\ufefe\\u{10800}-\\u{10fff}\\u{1e800}-\\u{1efff}]+";
const PHRASES = new RegExp(`${FROM_RIGHT}(?: +${FROM_RIGHT})*`, "gu");

// Without this mark, words from right to left also turn the numbers and quotation marks after them.
const LEFT_TO_RIGHT: Run = { text: "\u200e", look: "invisible" };

/** Making one takes much longer than using it. */
const numbers = computed(() => new Intl.NumberFormat(locale()));

/** What is drawn, one after the other from left to right. */
export function runs(pieces: readonly ExactPiece[]): Run[] {
  return pieces.flatMap((piece) =>
    piece.kind === "text" ? textRuns(piece.text) : [{ text: `⟨${words(piece)}⟩`, look: "mark" }],
  );
}

function textRuns(text: string): Run[] {
  const found: Run[] = [];
  let start = 0;
  for (const phrase of text.matchAll(PHRASES)) {
    const end = phrase.index + phrase[0].length;
    found.push({ text: text.slice(start, end), look: "plain" }, LEFT_TO_RIGHT);
    start = end;
  }
  if (start < text.length) found.push({ text: text.slice(start), look: "plain" });
  return found;
}

function words({ kind, text, count }: ExactPiece): string {
  const many = numbers().format(count);
  if (kind !== "text" && kind !== "character") return t(`ui.${kind}`, { count: many });
  return count > 1 ? t("ui.repeated", { text, count: many }) : text;
}

/** What screen readers say in place of a text with marks. */
export function spokenText(pieces: readonly ExactPiece[]): string | undefined {
  if (pieces.every(({ kind }) => kind === "text")) return undefined;
  return pieces.map(spokenPiece).join("");
}

function spokenPiece(piece: ExactPiece): string {
  if (piece.kind === "text") return piece.text;
  if (piece.kind !== "character") return ` ${words(piece)} `;
  return ` ${t("ui.hiddenCharacter", { name: words(piece) })} `;
}
