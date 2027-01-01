import type { DifferenceRowKind } from "evomix-native";

/** The most rows in one block of the list: a long file is drawn one block at a time. */
export const BLOCK_ROWS = 100;

/** `@@ -old,count +new,count @@`, where a count left out means one line. */
const HUNK = /^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@/gm;

/** The items in blocks of at most `BLOCK_ROWS`, in their order. */
export function blocksOf<T>(items: readonly T[]): T[][] {
  const blocks: T[][] = [];
  for (let start = 0; start < items.length; start += BLOCK_ROWS) {
    blocks.push(items.slice(start, start + BLOCK_ROWS));
  }
  return blocks;
}

/** The sign in front of a line of the file; the rows between lines have none. */
export function signOf(kind: DifferenceRowKind): string {
  if (kind === "added") return "+";
  if (kind === "removed") return "-";
  return kind === "unchanged" ? " " : "";
}

/** How many characters of `charWidth` points fit in `width` points, and at least one. */
export function columnsFor(width: number, charWidth: number): number {
  if (!(charWidth > 0)) {
    throw new Error("The width of one character must be measured before the rows are broken.");
  }
  return Math.max(1, Math.floor(width / charWidth));
}

/** The digits of the largest line number that the hunks of a patch reach. */
export function lineDigits(patch: string): number {
  let largest = 1;
  for (const [, oldStart, oldCount = "1", newStart, newCount = "1"] of patch.matchAll(HUNK)) {
    largest = Math.max(
      largest,
      Number(oldStart) + Number(oldCount) - 1,
      Number(newStart) + Number(newCount) - 1,
    );
  }
  return String(largest).length;
}

/** The columns before the text: two numbers of `digits` each, then a sign and the blank after it. */
export function gutterColumns(digits: number): number {
  return 2 * digits + 2;
}

/** A line number in plain digits, as code editors show them; a row without one shows none. */
export function numberText(line: number | null): string {
  return line === null ? "" : String(line);
}
