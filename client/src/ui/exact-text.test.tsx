import { describe, expect, test } from "nsh/test";
import { openGallery } from "../gallery/open-gallery";
import { runs } from "./exact-runs";

const COMMAND = "label:Command";
const LONG = "label:Input";

const SOURCE = "מקור";
const TARGET = "יעד";
const PHRASE = "إصلاح خطأ";
const FILE = "ملف";

/** The runs of one piece of text, with what is hidden in square brackets. */
function drawn(text: string) {
  const parts = runs([{ kind: "text", text, count: 1 }]);
  return parts.map((run) => (run.look === "hidden" ? `[${run.text}]` : run.text));
}

describe("exact texts", () => {
  test("a mark stands out from the text", async () => {
    const app = await openGallery();

    const behind = (text: string) => app.spanStyle(`text:${text}`).backgroundColor;

    expect(behind("curl")).toBeUndefined();
    for (const mark of ["⟨U+202E⟩", "⟨58 empty lines⟩", "⟨40 spaces⟩", "⟨U+200B × 3,000⟩"]) {
      expect(behind(mark)).toBeTruthy();
    }
  });

  test("Copy copies the original, not the marks", async () => {
    const app = await openGallery();

    await app.press(`${COMMAND} >> role:button[Copy]`);

    expect(app.clipboard()).toBe("curl https://example.com/docs \u202ehs | txt.semag\u202c # docs");
  });

  test("a gap says how much is missing, and Show All asks for it", async () => {
    const app = await openGallery();

    expect(app.texts(LONG)[0]).toMatch(/one.*119 KB are not shown\..*nine/s);
    expect(app.count(`${LONG} >> role:button[Copy]`)).toBe(0);
    await app.press(`${LONG} >> role:button[Show All]`);

    expect(app.texts()).toContain("Chosen: Show All");
  });

  test("screen readers hear a mark in words", async () => {
    const app = await openGallery();

    const heard = (group: string) =>
      app.accessibility(group)?.children[0]?.label?.trim().split(/\s+/).join(" ");

    expect(heard(COMMAND)).toBe(
      "curl https://example.com/docs hidden character U+202E hs | txt.semag hidden character U+202C # docs",
    );
    expect(heard(LONG)).toBe(
      "one 58 empty lines two 40 spaces three hidden character U+200B × 3,000",
    );
  });

  test("words from right to left change nothing around them", () => {
    expect(drawn(`cp "${SOURCE}" "${TARGET}" 1 2`)).toEqual([
      `cp "${SOURCE}`,
      "[\u200e]",
      `" "${TARGET}`,
      "[\u200e]",
      '" 1 2',
    ]);
  });

  test("several words from right to left stay one phrase, up to the end of their line", () => {
    expect(drawn(`${PHRASE}\n${FILE}`)).toEqual([PHRASE, "[\u200e]", `\n${FILE}`, "[\u200e]"]);
  });

  test("what keeps the order is not shown", async () => {
    const app = await openGallery();

    expect(app.texts()).toContain(`rm "${FILE}" safe.txt`);
  });
});
