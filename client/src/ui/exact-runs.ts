import { computed, locale } from "nsh";
import { t } from "nsh/i18n";

/**
 * A part of a text that people have to see as it is, or a mark for what they could not see; the parts
 * are drawn as they are, so whoever makes them has to find what is hidden.
 */
export interface ExactPiece {
  kind:
    | "text"
    | "character"
    | "return"
    | "tab"
    | "space"
    | "emptyLines"
    | "spaces"
    | "tabs"
    | "blanks"
    | "gap";
  /** The text, the name of the hidden character, such as "U+202E", or how large a gap is. */
  text: string;
  /** How many characters or lines a mark stands for. Blanks are spaces and tabs. */
  count: number;
}

export interface Run {
  text: string;
  /** What is invisible takes part in the order of the text, but nobody sees, copies or hears it. */
  look: "plain" | "mark" | "invisible";
}

/** Characters written from right to left: the Unicode bidi classes R and AL, in these blocks. */
const FROM_RIGHT =
  "\\u0590-\\u08ff\\ufb1d-\\ufdff\\ufe70-\\ufefe\\u{10800}-\\u{10fff}\\u{1e800}-\\u{1efff}";
/** A character from right to left, with the marks and joiners that belong to it. */
const LETTER = `[${FROM_RIGHT}][\\p{Mn}\\p{Me}\\u200c\\u200d]*`;
const PHRASE = `(?:${LETTER})+(?: +(?:${LETTER})+)*`;
const BREAKS = new RegExp(`${PHRASE}|\\t`, "gu");
const WORDS_FROM_RIGHT = new RegExp(LETTER, "u");

/** Whether a text needs runs to keep its order, because some of its words go from right to left. */
export const goesFromRight = (text: string) => WORDS_FROM_RIGHT.test(text);

// Without this mark, words from right to left also turn the numbers and quotation marks after them.
const LEFT_TO_RIGHT: Run = { text: "\u200e", look: "invisible" };

// macOS gives a tab no width beyond its last tab stop, so this blank keeps the words apart.
const BLANK: Run = { text: " ", look: "invisible" };

/** Making one takes much longer than using it. */
const numbers = computed(() => new Intl.NumberFormat(locale()));

/** What is drawn, one after the other from left to right. */
export function runs(pieces: readonly ExactPiece[]): Run[] {
  return pieces.flatMap((piece, place) => {
    if (piece.kind === "text") return textRuns(piece.text);
    const mark: Run = { text: `⟨${words(piece)}⟩`, look: "mark" };
    // What is typed after a Return begins a line of its own.
    const isOver = piece.kind === "return" && place < pieces.length - 1;
    return isOver ? [mark, { text: "\n", look: "plain" }] : [mark];
  });
}

function textRuns(text: string): Run[] {
  const found: Run[] = [];
  let start = 0;
  for (const match of text.matchAll(BREAKS)) {
    const end = match.index + match[0].length;
    const behind = match[0] === "\t" ? BLANK : LEFT_TO_RIGHT;
    found.push({ text: text.slice(start, end), look: "plain" }, behind);
    start = end;
  }
  if (start < text.length) found.push({ text: text.slice(start), look: "plain" });
  return found;
}

function words({ kind, text, count }: ExactPiece): string {
  const many = numbers().format(count);
  const repeated = (name: string) =>
    count > 1 ? t("ui.repeated", { text: name, count: many }) : name;
  switch (kind) {
    case "text":
    case "character":
      return repeated(text);
    case "return":
    case "tab":
    case "space":
      return repeated(t(`ui.${kind}`));
    case "gap":
      return t("ui.gap", { size: text });
    default:
      return t(`ui.${kind}`, { count: many });
  }
}

/** What screen readers say for a text: its words, and each mark in words. */
export function spokenText(pieces: readonly ExactPiece[]): string {
  return pieces.map(spokenPiece).join("");
}

function spokenPiece(piece: ExactPiece): string {
  if (piece.kind === "text") return piece.text;
  if (piece.kind !== "character") return ` ${words(piece)} `;
  return ` ${t("ui.hiddenCharacter", { name: words(piece) })} `;
}
