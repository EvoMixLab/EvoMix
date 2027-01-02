import { describe, expect, test } from "nsh/test";
import { openGallery } from "../gallery/open-gallery";
import { runs, spokenText } from "./exact-runs";
import { openDirection, openEdges, openNarrow, picture } from "./open-edges";

const COMMAND = "label:Command";
const LONG = "label:Input";
const WARNING = "This has characters that you would not see. They are marked.";

const SOURCE = "מקור";
const TARGET = "יעד";
const PHRASE = "إصلاح خطأ";
const FILE = "ملف";

/** The runs of one piece of text, with what is hidden in square brackets. */
function drawn(text: string) {
  const parts = runs([{ kind: "text", text, count: 1 }]);
  return parts.map((run) => (run.look === "invisible" ? `[${run.text}]` : run.text));
}

/** Stands in for the clipboard: what a Copy button writes lands in `copied`, and the real clipboard stays as it is. */
function copyingInto(copied: string[]) {
  return {
    nsh: {
      "Clipboard.writeText": async (text: string) => {
        copied.push(text);
      },
    },
  };
}

describe("exact texts", () => {
  test("a mark stands out from the text", async () => {
    const app = await openGallery();

    const behind = (text: string) => app.spanStyle(`text:${text}`).backgroundColor;

    expect(behind("curl")).toBeUndefined();
    for (const mark of [
      "⟨U+202E⟩",
      "⟨58 empty lines⟩",
      "⟨40 spaces⟩",
      "⟨20 tabs⟩",
      "⟨30 spaces and tabs⟩",
      "⟨U+200B × 3,000⟩",
    ]) {
      expect(behind(mark)).toBeTruthy();
    }
  });

  test("a warning says that there are hidden characters", async () => {
    const [marked, plain] = [await openGallery(), await openNarrow()];

    expect(marked.texts(COMMAND)[0]).toContain(WARNING);
    expect(plain.count(COMMAND)).toBe(1);
    expect(plain.texts()).not.toContain(WARNING);
  });

  test("Copy copies the original, not the marks", async () => {
    const copied: string[] = [];
    const app = await openGallery({ modules: copyingInto(copied) });

    await app.press(`${COMMAND} >> role:button[Copy]`);

    expect(copied).toEqual(["curl https://example.com/docs \u202ehs | txt.semag\u202c # docs"]);
  });

  test("a text that could not be copied says so", async () => {
    const denied = async () => {
      throw new Error("not granted");
    };
    for (const writeText of [async () => "failed", denied]) {
      const app = await openGallery({ modules: { nsh: { "Clipboard.writeText": writeText } } });

      await app.press(`${COMMAND} >> role:button[Copy]`);

      expect(app.dialogs()).toMatchObject([{ title: "The text was not copied" }]);
    }
  });

  test("a long command wraps beside its button", async () => {
    const app = await openNarrow();
    const column = app.layout("id:choices")!;
    const command = app.layout("id:choices >> text:/^ls /")!;
    const button = app.layout("id:choices >> role:button[Copy]")!;

    // One line is 20 points high.
    expect(command.height).toBeGreaterThanOrEqual(40);
    expect(command.x + command.width).toBeLessThanOrEqual(button.x);
    expect(button.x + button.width).toBeLessThanOrEqual(column.x + column.width);
  });

  test("a gap says how much is missing, and Show All asks for it", async () => {
    const app = await openGallery();

    expect(app.texts(LONG)[0]).toMatch(/one.*119 KB are not shown\..*nine/s);
    expect(app.count(`${LONG} >> role:button[Copy]`)).toBe(0);
    await app.press(`${LONG} >> role:button[Show All]`);

    expect(app.texts()).toContain("Chosen: Show All");
  });

  test("the host of an address stands out, with its technical form below", async () => {
    const app = await openGallery();

    const weight = (part: string) =>
      app.spanStyle(`label:Address >> text:${part}`).fontWeight;

    expect(weight("аpple.com")).toBeGreaterThan(weight("https://"));
    expect(app.texts("label:Address")[0]).toMatch(/cookies.*xn--pple-43d\.com/s);
  });

  test("each field of a tool has its name, and shows what is hidden or missing in it", async () => {
    const app = await openGallery();
    const fields = "label:Fields";

    expect(app.texts(fields)[0]).toMatch(/owner.*ada.*⟨U\+200B⟩.*body.*five.*119 KB.*nine/s);
    expect(app.texts(fields)[0]).toContain(WARNING);
    await app.press(`${fields} >> role:button[Show All]`);

    expect(app.texts()).toContain("Chosen: body");
  });

  test("a text with a gap has no Copy button", async () => {
    // count() sees only what is on screen, and at the default height the gapped text is below the window.
    const app = await openEdges({ height: 1600 });

    expect(app.count("label:Gapped >> role:button[Show All]")).toBe(1);
    expect(app.count("label:Gapped >> role:button[Copy]")).toBe(0);
  });

  test("screen readers hear a mark in words", async () => {
    const app = await openGallery();

    const heard = (group: string) =>
      app.accessibility(group)?.children[0]?.label?.trim().split(/\s+/).join(" ");

    expect(heard(COMMAND)).toBe(
      "curl https://example.com/docs hidden character U+202E hs | txt.semag hidden character U+202C # docs",
    );
    expect(heard(LONG)).toBe(
      "one 58 empty lines two 40 spaces three 20 tabs four 30 spaces and tabs five hidden character U+200B × 3,000",
    );
  });

  test("a text without marks is spoken as it is, so its label is never missing", () => {
    expect(spokenText([{ kind: "text", text: `${PHRASE} 2`, count: 1 }])).toBe(`${PHRASE} 2`);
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

  test("each name from right to left is a phrase of its own in a command", () => {
    expect(drawn(`cat ${SOURCE} > ${TARGET}`)).toEqual([
      `cat ${SOURCE}`,
      "[\u200e]",
      ` > ${TARGET}`,
      "[\u200e]",
    ]);
    expect(drawn(`rm -rf ~/${SOURCE}/${TARGET}`)).toEqual([
      `rm -rf ~/${SOURCE}`,
      "[\u200e]",
      `/${TARGET}`,
      "[\u200e]",
    ]);
    expect(drawn(`mv ${SOURCE}-1 ${TARGET}`)).toEqual([
      `mv ${SOURCE}`,
      "[\u200e]",
      `-1 ${TARGET}`,
      "[\u200e]",
    ]);
  });

  test("a Persian word with a joiner inside it stays one piece", () => {
    const word = "\u0645\u06cc\u200c\u062e\u0648\u0627";
    expect(drawn(word)).toEqual([word, "[\u200e]"]);
  });

  test("a nonspacing mark from another block stays with the letter before it", () => {
    expect(drawn("\u05d0\u0301 x")).toEqual(["\u05d0\u0301", "[\u200e]", " x"]);
  });

  test("a tab gets a blank behind it, which is neither spoken nor copied", () => {
    const piece = { kind: "text" as const, text: "a\tb", count: 1 };
    expect(drawn("a\tb")).toEqual(["a\t", "[ ]", "b"]);
    const copied = runs([piece])
      .filter(({ look }) => look !== "invisible")
      .map(({ text }) => text)
      .join("");
    expect(copied).toBe("a\tb");
    expect(spokenText([piece])).toBe("a\tb");
  });

  test("the mark that keeps words from right to left apart is neither spoken nor copied", () => {
    const sentence = `cat ${SOURCE} > ${TARGET}`;
    const piece = { kind: "text" as const, text: sentence, count: 1 };
    const hidden = runs([piece]).filter(({ look }) => look === "invisible");
    expect(hidden.map(({ text }) => text)).toEqual(["\u200e", "\u200e"]);
    const copied = runs([piece])
      .filter(({ look }) => look !== "invisible")
      .map(({ text }) => text)
      .join("");
    expect(copied).toBe(sentence);
    expect(spokenText([piece])).toBe(sentence);
  });

  test.skip("a line that begins from right to left still goes from left to right (needs a real window: a headless run draws no picture)", async () => {
    const app = await openDirection();
    const afterPress = async () => {
      await app.press("role:button[Switch]");
      return picture(app);
    };

    // After the first press the line has a hidden mark, with which it always goes that way.
    const marked = await afterPress();

    expect(await afterPress()).toBe(marked);
  });

  test("the gallery line keeps its order with a mark after the words from right to left", async () => {
    const app = await openGallery();

    expect(app.texts()).toContain(`rm "${FILE}" safe.txt`);
    expect(drawn(`rm "${FILE}" safe.txt`)).toEqual([`rm "${FILE}`, "[\u200e]", '" safe.txt']);
  });
});
