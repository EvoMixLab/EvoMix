import { describe, expect, test } from "nsh/test";
import {
  BLOCK_ROWS,
  blocksOf,
  columnsFor,
  gutterColumns,
  lineDigits,
  numberText,
  signOf,
} from "./difference-rows";

describe("difference rows", () => {
  test("rows are drawn in blocks of at most one hundred, in their order", () => {
    const rows = Array.from({ length: 250 }, (_, index) => index);

    const blocks = blocksOf(rows);

    expect(BLOCK_ROWS).toBe(100);
    expect(blocks.map((block) => block.length)).toEqual([100, 100, 50]);
    expect(blocks.flat()).toEqual(rows);
  });

  test("a file without rows has no block", () => {
    expect(blocksOf([])).toEqual([]);
  });

  test("a changed line has its sign, and the rows between lines have none", () => {
    expect(signOf("added")).toBe("+");
    expect(signOf("removed")).toBe("-");
    expect(signOf("unchanged")).toBe(" ");
    expect(signOf("gap")).toBe("");
    expect(signOf("noLineBreak")).toBe("");
    expect(signOf("cut")).toBe("");
  });

  test("the columns are the whole characters that fit, and at least one", () => {
    expect(columnsFor(100, 8)).toBe(12);
    expect(columnsFor(3, 8)).toBe(1);
  });

  test("without a measured character there are no columns", () => {
    expect(() => columnsFor(100, 0)).toThrow();
  });

  test("line numbers have as many digits as the last line that a hunk reaches", () => {
    expect(lineDigits("")).toBe(1);
    expect(lineDigits("@@ -1,3 +1,4 @@\n")).toBe(1);
    expect(lineDigits("@@ -9999 +9999 @@\n")).toBe(4);
    expect(lineDigits("@@ -10000 +10000 @@\n")).toBe(5);
    expect(lineDigits("@@ -9998,3 +9999,4 @@\n")).toBe(5);
  });

  test("the gutter holds two numbers, a sign and the blank after it", () => {
    expect(gutterColumns(1)).toBe(4);
    expect(gutterColumns(5)).toBe(12);
  });

  test("a line number is written in plain digits, and a missing one is empty", () => {
    expect(numberText(12)).toBe("12");
    expect(numberText(null)).toBe("");
  });
});
