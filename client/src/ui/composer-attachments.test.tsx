import { describe, expect, test } from "nsh/test";
import { openGallery } from "../gallery/open-gallery";
import { openAttachments } from "./open-edges";

const ADDING = "id:attachments-adding";
const SEND = `${ADDING} >> role:button[Send]`;
const TEXT = "label:Message with attachments";
const THEME = new URL("./theme.json", import.meta.url).href;

describe("a composer with attachments", () => {
  test("something besides the text can be sent", async () => {
    const app = await openGallery();
    await app.press(`${ADDING} >> role:button[Remove photo.heic]`);

    await app.press(SEND);
    expect(app.texts()).toContain("Chosen: Send");

    for (const name of ["login.png", "old.png", "requirements.pdf", "design"]) {
      await app.press(`${ADDING} >> role:button[Remove ${name}]`);
    }
    expect(app.enabled(SEND)).toBe(true);
    await app.press(`${ADDING} >> role:button[Remove Requirements for the new web shop.pdf]`);
    expect(app.enabled(SEND)).toBe(false);
  });

  test("nothing is sent while something is being prepared", async () => {
    const app = await openGallery();
    expect(app.enabled(SEND)).toBe(false);

    await app.submit(TEXT);
    expect(app.texts()).not.toContain("Chosen: Send");

    await app.press(`${ADDING} >> role:button[Remove photo.heic]`);
    expect(app.enabled(SEND)).toBe(true);
  });

  test("Return sends it, also without a text", async () => {
    const app = await openGallery();
    await app.press(`${ADDING} >> role:button[Remove photo.heic]`);

    await app.submit(TEXT);

    expect(app.texts()).toContain("Chosen: Send");
  });

  test("nothing is sent while the screen says no", async () => {
    const app = await openGallery();

    expect(app.enabled("id:attachments-many >> role:button[Send]")).toBe(false);
  });

  test("pasted files go to the screen and not into the text", async () => {
    const app = await openGallery();

    await app.paste(TEXT, {
      text: "my notes.md\rdesigns",
      uris: ["file:///work/my%20notes.md", "file:///work/designs/"],
    });
    await app.paste(TEXT, { files: [THEME] });

    expect(app.value(TEXT)).toBe("");
    for (const name of ["my notes.md", "designs", "theme.json"]) {
      expect(app.count(`${ADDING} >> role:button[${name}, PDF, 2.4 MB]`)).toBe(1);
    }
  });

  test("a picture that comes with a text does not count", async () => {
    const app = await openGallery();

    // Word and spreadsheets copy both.
    await app.paste(TEXT, { text: "a table", files: [THEME] });

    expect(app.value(TEXT)).toBe("a table");
    expect(app.count(`${ADDING} >> role:button[theme.json, PDF, 2.4 MB]`)).toBe(0);
  });

  test("a picture that comes with its address counts", async () => {
    const app = await openGallery();
    const address = "https://example.com/theme";

    // Some browsers copy both.
    await app.paste(TEXT, { text: address, files: [THEME] });
    expect(app.value(TEXT)).toBe("");
    expect(app.count(`${ADDING} >> role:button[theme.json, PDF, 2.4 MB]`)).toBe(1);

    await app.paste(TEXT, { text: address });
    expect(app.value(TEXT)).toBe(address);
  });

  test("two attachments can have the same name", async () => {
    const app = await openGallery();
    const notes = `${ADDING} >> role:button[notes.md, PDF, 2.4 MB]`;
    await app.paste(TEXT, { uris: ["file:///work/notes.md", "file:///home/notes.md"] });
    await app.keyboard.press("shift+tab");

    await app.keyboard.press("backspace");
    expect(app.count(notes)).toBe(1);
    await app.keyboard.press("backspace");

    expect(app.count(notes)).toBe(0);
  });

  test("the text gets the focus when the last attachment goes", async () => {
    const app = await openGallery();
    await app.type(TEXT, "x");
    await app.keyboard.press("shift+tab");

    for (let left = 6; left > 0; left--) await app.keyboard.press("backspace");
    await app.keyboard.press("y");

    expect(app.value(TEXT)).toBe("xy");
  });

  test("the text keeps the focus when an attachment goes with a click", async () => {
    const app = await openGallery();
    await app.type(TEXT, "x");

    await app.press(`${ADDING} >> role:button[Remove login.png]`);
    await app.keyboard.press("y");

    expect(app.value(TEXT)).toBe("xy");
  });

  test("the next attachment gets the focus of one that goes with a click", async () => {
    const app = await openGallery();
    const next = `${ADDING} >> role:button[Requirements for the new web shop.pdf, PDF, 119 KB]`;
    await app.type(TEXT, "x");
    await app.keyboard.press("shift+tab");
    await app.press(`${ADDING} >> role:button[Remove design]`);
    expect(app.count(next)).toBe(1);

    // It was the last one, so the one before it has the focus now.
    await app.keyboard.press("delete");

    expect(app.count(next)).toBe(0);
  });

  test("the focus stays where it is when they did not have it", async () => {
    const app = await openAttachments();
    await app.type("label:Counting", "x");
    await app.keyboard.press("shift+tab");
    await app.type("label:Before", "x");
    const tile = "role:button[counted.txt, TXT, 1 KB]";
    expect(app.count(tile)).toBe(1);

    await app.press("role:button[Take it away]");
    await app.keyboard.press("y");

    expect(app.count(tile)).toBe(0);
    expect(app.value("label:Counting")).toBe("x");
  });

  test("without attachments, the composer looks like any other", async () => {
    const app = await openGallery();
    const names = ["login.png", "old.png", "requirements.pdf", "photo.heic", "design"];
    for (const name of [...names, "Requirements for the new web shop.pdf"]) {
      await app.press(`${ADDING} >> role:button[Remove ${name}]`);
    }

    const box = app.layout(`${ADDING} >> id:composer-box`)!;
    const plain = app.layout("id:attachments-dropping >> id:composer-box")!;

    expect(box.height).toBe(plain.height);
  });

  test("the attachments are built once", async () => {
    const app = await openAttachments();

    await app.press("role:button[Count]");

    expect(app.texts()).toContain("Built 1 times");
  });

  test("pasted text goes into the text", async () => {
    const app = await openGallery();

    await app.type(TEXT, "one two");
    await app.paste(TEXT, { text: " three" });

    expect(app.value(TEXT)).toBe("one two three");
  });

  test("a composer that wants nothing else takes the pasted text", async () => {
    const app = await openGallery();

    await app.paste("label:Message", { text: "a text", files: [THEME] });

    expect(app.value("label:Message")).toBe("a text");
  });

  test("many attachments scroll, and the text stays below them", async () => {
    const app = await openGallery();

    const box = app.layout("id:attachments-many >> id:composer-box")!;
    const text = app.layout("label:Message with many attachments")!;

    // Two and a half rows of 56 points with 8 between them, and 12 above.
    expect(text.y - box.y).toBeGreaterThanOrEqual(12 + 156);
    expect(text.y - box.y).toBeLessThanOrEqual(12 + 156 + 12);
  });

  test("Tab stops at each attachment and not at the area that scrolls", async () => {
    const app = await openGallery();
    await app.press(`${ADDING} >> role:button[Remove photo.heic]`);
    await app.type("label:Message with many attachments", "x");

    // Back over all 20 to Send of the composer above.
    for (let stop = 0; stop < 21; stop++) await app.keyboard.press("shift+tab");
    await app.keyboard.press("enter");

    expect(app.texts()).toContain("Chosen: Send");
  });

  test("the focus ring of an attachment at the edge has room", async () => {
    const app = await openGallery();

    const area = app.layout(`${ADDING} >> id:composer-above`)!;
    const tile = app.layout(`${ADDING} >> role:button[Picture login.png]`)!;

    // Without it, nsh draws the ring inside the tile, where the picture hides it.
    expect(tile.x - area.x).toBeGreaterThanOrEqual(2);
    expect(tile.y - area.y).toBeGreaterThanOrEqual(2);
  });

  test("a few attachments take only the room that they need", async () => {
    const app = await openGallery({ width: 900 });
    for (const name of ["login.png", "old.png", "requirements.pdf", "photo.heic"]) {
      await app.press(`${ADDING} >> role:button[Remove ${name}]`);
    }

    const box = app.layout(`${ADDING} >> id:composer-box`)!;
    const text = app.layout(TEXT)!;

    expect(text.y - box.y).toBeLessThanOrEqual(12 + 56 + 12);
  });

  test("while something is dragged, the box says what happens", async () => {
    const app = await openGallery();

    const box = app.layout("id:attachments-dropping >> id:composer-box")!;
    const hint = app.layout("role:alert[Drop to add to your message]")!;

    expect(hint.width).toBeGreaterThanOrEqual(box.width - 2);
    expect(hint.height).toBeGreaterThanOrEqual(box.height - 2);
  });
});
