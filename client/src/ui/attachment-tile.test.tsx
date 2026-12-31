import { describe, expect, test } from "nsh/test";
import type { App } from "nsh/test";
import { openGallery } from "../gallery/open-gallery";
import { openAttachments } from "./open-edges";

const ADDING = "id:attachments-adding";
const SENT = "id:attachments-sent";
const SHOP = "Requirements for the new web shop.pdf, PDF, 119 KB";
const BROKEN = "This picture cannot be shown.";
const PERSIAN = "درخواست‌های فروشگاه اینترنتی جدید.pdf";
const SHALOM = "\u05e9\u05dc\u05d5\u05dd";

/** The gallery with the focus on the last thing that was added to the message. */
async function openAtTheLastTile(): Promise<App> {
  const app = await openGallery();
  await app.type("label:Message with attachments", "x");
  await app.keyboard.press("shift+tab");
  return app;
}

describe("the tile of an attachment", () => {
  test("a picture opens with a click", async () => {
    const app = await openGallery();

    await app.press(`${ADDING} >> role:button[Picture login.png]`);

    expect(app.texts()).toContain("Chosen: login.png");
  });

  test("a picture opens with Return", async () => {
    const app = await openAtTheLastTile();
    for (let tile = 5; tile > 0; tile--) await app.keyboard.press("shift+tab");

    await app.keyboard.press("enter");

    expect(app.texts()).toContain("Chosen: login.png");
  });

  test("a card says what it is, and opens with Return", async () => {
    const app = await openAtTheLastTile();

    expect(app.count(`${ADDING} >> role:button[requirements.pdf, PDF, 2.4 MB]`)).toBe(1);
    expect(app.count(`${ADDING} >> role:button[design, Folder]`)).toBe(1);
    await app.keyboard.press("enter");

    expect(app.texts()).toContain("Chosen: design");
  });

  test("the cross takes it out and does not open it", async () => {
    const app = await openGallery();

    await app.press("role:button[Remove login.png]");

    expect(app.count(`${ADDING} >> role:button[Picture login.png]`)).toBe(0);
    expect(app.texts()).not.toContain("Chosen: login.png");
  });

  test("the Delete keys take it out", async () => {
    const app = await openAtTheLastTile();

    await app.keyboard.press("backspace");
    expect(app.count(`${ADDING} >> role:button[design, Folder]`)).toBe(0);
    expect(app.count(`${ADDING} >> role:button[${SHOP}]`)).toBe(1);

    // The gallery gives the focus to the one before it, as the composer will.
    await app.keyboard.press("delete");
    expect(app.count(`${ADDING} >> role:button[${SHOP}]`)).toBe(0);
  });

  test("the Delete keys do nothing once the focus has left", async () => {
    const app = await openAtTheLastTile();
    // Send is off while something is being prepared.
    await app.press("role:button[Remove photo.heic]");
    // From the last tile over the text to Send.
    await app.keyboard.press("tab");
    await app.keyboard.press("tab");
    await app.keyboard.press("backspace");
    await app.keyboard.press("delete");

    expect(app.count(`${ADDING} >> role:button[design, Folder]`)).toBe(1);
  });

  test("the Delete keys do nothing once the tile is gone", async () => {
    const app = await openAttachments();
    await app.type("label:Before", "x");
    await app.keyboard.press("shift+tab");

    await app.keyboard.press("delete");
    expect(app.count("role:button[only.txt, TXT, 1 KB]")).toBe(0);
    await app.keyboard.press("delete");

    expect(app.texts()).toContain("Removed 1 times");
  });

  test("what was sent has no cross and cannot be taken out", async () => {
    const app = await openGallery();

    expect(app.count(`${SENT} >> role:button[Remove login.png]`)).toBe(0);
  });

  test("Tab goes from tile to tile and not to the crosses", async () => {
    const app = await openAtTheLastTile();

    await app.keyboard.press("shift+tab");
    await app.keyboard.press("enter");

    expect(app.texts()).toContain("Chosen: Requirements for the new web shop.pdf");
  });

  test("what is being prepared says so, and can be taken out but not opened", async () => {
    const app = await openGallery();
    const tile = "role:button[photo.heic, Preparing…]";

    await app.press(tile);
    expect(app.texts()).not.toContain("Chosen: photo.heic");
    expect(app.accessibility(tile)?.busy).toBe(true);
    await app.press("role:button[Remove photo.heic]");

    expect(app.count(tile)).toBe(0);
  });

  test("a picture that cannot be shown says so", async () => {
    const app = await openGallery();

    await app.failImages("file:///no/such/*");

    expect(app.count(`${ADDING} >> role:button[old.png, ${BROKEN}]`)).toBe(1);
    expect(app.count(`${SENT} >> role:button[old.png, ${BROKEN}]`)).toBe(1);
    expect(app.texts().filter((shown) => shown === BROKEN)).toHaveLength(2);
    // The card has room for both lines.
    expect(app.layout(`${ADDING} >> text:${BROKEN}`)!.height).toBeGreaterThanOrEqual(32);
    expect(app.count(`${ADDING} >> role:button[Picture login.png]`)).toBe(1);
  });

  test("another picture in the same tile gets its own chance", async () => {
    const app = await openAttachments();

    await app.failImages("file:///gone/*");
    expect(app.count(`role:button[a.png, ${BROKEN}]`)).toBe(1);
    await app.press("role:button[Another picture]");

    expect(app.count("role:button[Picture a.png]")).toBe(1);
  });

  test("a picture is a square in the composer and has a frame in a conversation", async () => {
    const app = await openGallery();

    const added = app.layout(`${ADDING} >> role:button[Picture login.png]`);
    const sent = app.layout(`${SENT} >> role:button[Picture whiteboard.png]`);

    expect(added).toMatchObject({ width: 56, height: 56 });
    expect(sent).toMatchObject({ width: 152, height: 96 });
  });

  test("a long name stays on one line of its card", async () => {
    const app = await openAttachments();
    const line = app.layout("id:short >> text:a.c")!.height;

    for (const [id, name] of [
      ["word", `${"x".repeat(200)}.txt`],
      ["words", "Requirements for the new web shop.pdf"],
      ["wide", "\u{8981}\u{6c42}".repeat(15)],
      ["persian", PERSIAN],
      ["mixed", `Requirements for the new ${SHALOM}.pdf`],
      ["family", `Holiday with ${"👨‍👩‍👧‍👦".repeat(3)}`],
    ]) {
      const card = app.layout(`id:${id}`)!;
      expect(card).toMatchObject({ width: 200, height: 56 });
      // nsh cuts it in its middle, which the tests cannot see.
      const shown = app.layout(`id:${id} >> text:${name}`)!;
      expect(shown.height).toBe(line);
      // The cross has 28 points.
      expect(shown.x + shown.width).toBeLessThanOrEqual(card.x + card.width - 28);
    }
  });

  test("a name cannot hide its ending with a mark for the writing direction", async () => {
    const app = await openAttachments();

    expect(app.texts("id:tricky").join("")).toContain("invoicegpj.exe");
  });
});
