import { describe, expect, test } from "nsh/test";
import type { App, OpenOptions } from "nsh/test";
import { openGallery } from "../gallery/open-gallery";
import { openAttachments } from "./open-edges";

const SENT = "id:attachments-sent";

/** The gallery with its first picture large. */
async function openLarge(options: OpenOptions = {}): Promise<App> {
  const app = await openGallery(options);
  await app.press(`${SENT} >> role:button[Picture login.png]`);
  return app;
}

describe("the large picture", () => {
  test("takes most of the window, also of the smallest one", async () => {
    for (const [width, height] of [
      [1280, 800],
      [720, 480],
    ] as const) {
      const app = await openLarge({ width, height });

      const picture = app.layout("role:image[Picture login.png]")!;
      const close = app.layout("role:button[Close]")!;

      // The box has 90 percent of the window, and 17 points between its edge and the picture.
      expect(picture.width).toBeCloseTo(width * 0.9 - 34, 0);
      expect(picture.height).toBeGreaterThan(height * 0.9 - 130);
      expect(close.y + close.height).toBeCloseTo(height * 0.95 - 17, 0);
    }
  });

  test("the buttons go through the pictures", async () => {
    const app = await openLarge();
    expect(app.texts()).toContain("1 of 3");
    expect(app.enabled("role:button[Previous Picture]")).toBe(false);

    await app.press("role:button[Next Picture]");
    expect(app.count("role:dialog[whiteboard.png]")).toBe(1);
    await app.press("role:button[Next Picture]");

    expect(app.texts()).toContain("3 of 3");
    expect(app.enabled("role:button[Next Picture]")).toBe(false);
    await app.press("role:button[Previous Picture]");
    expect(app.texts()).toContain("2 of 3");
  });

  test("the arrow keys do the same, and stop at both ends", async () => {
    const app = await openLarge();

    // The screen has to know which one shows, too.
    const show = "role:button[Show in Finder]";
    await app.keyboard.press("left");
    expect(app.texts()).toContain("1 of 3");
    await app.press(show);
    expect(app.texts()).toContain("Chosen: login.png");
    for (let press = 0; press < 4; press++) await app.keyboard.press("right");
    expect(app.texts()).toContain("3 of 3");
    await app.press(show);
    expect(app.texts()).toContain("Chosen: old.png");
    await app.keyboard.press("left");

    expect(app.texts()).toContain("2 of 3");
  });

  test("the keyboard stays in the dialog when Next goes off", async () => {
    const app = await openLarge();

    // The focus is on Next, because Previous is off.
    await app.keyboard.press("enter");
    await app.keyboard.press("enter");
    expect(app.texts()).toContain("3 of 3");
    await app.keyboard.press("enter");

    expect(app.texts()).toContain("3 of 3");
    await app.keyboard.press("tab");
    await app.keyboard.press("enter");
    expect(app.texts()).toContain("2 of 3");
  });

  test("one picture has no arrows", async () => {
    const app = await openAttachments();

    await app.press("role:button[Show one]");
    await app.keyboard.press("right");

    expect(app.count("role:dialog[one.png]")).toBe(1);
    expect(app.count("role:button[Next Picture]")).toBe(0);
    expect(app.texts()).not.toContain("1 of 1");
  });

  test("it follows a list that gets shorter", async () => {
    const app = await openAttachments();
    await app.press("role:button[Show the last]");
    expect(app.texts()).toContain("3 of 3");

    await app.press("role:button[Keep 2]");
    expect(app.count("role:image[Picture two.png]")).toBe(1);
    expect(app.texts()).toContain("2 of 2");
    // The screen has to know, too.
    expect(app.texts()).toContain("Shown: 1");
    expect(app.enabled("role:button[Next Picture]")).toBe(false);
    await app.press("role:button[Keep 1]");
    expect(app.count("role:image[Picture one.png]")).toBe(1);

    await app.press("role:button[Keep 0]");
    expect(app.count("role:button[Keep 0]")).toBe(0);
    expect(app.texts()).toContain("Shown: none");
  });

  test("Escape and Close close it, and the focus returns to the picture", async () => {
    const app = await openGallery();
    // The buttons of this composer are off, so Tab goes from its text to the first picture.
    await app.type("label:Message under something that is dragged", "x");
    await app.keyboard.press("tab");
    for (const close of [
      () => app.keyboard.press("escape"),
      () => app.press("role:button[Close]"),
    ]) {
      await app.keyboard.press("enter");
      expect(app.count("role:dialog[login.png]")).toBe(1);

      await close();

      expect(app.count("role:dialog[login.png]")).toBe(0);
    }
    await app.keyboard.press("enter");
    expect(app.count("role:dialog[login.png]")).toBe(1);
  });

  test("the arrow keys do nothing once it is closed", async () => {
    const app = await openLarge();
    await app.keyboard.press("escape");

    await app.keyboard.press("right");

    expect(app.count("role:dialog[login.png]")).toBe(0);
    expect(app.count("role:dialog[whiteboard.png]")).toBe(0);
  });

  test("its buttons act on the picture that shows", async () => {
    const app = await openLarge();

    await app.keyboard.press("right");
    await app.press("role:button[Show in Finder]");

    expect(app.texts()).toContain("Chosen: whiteboard.png");
  });

  test("a picture that cannot be shown says so, and the next one shows", async () => {
    const app = await openLarge();
    await app.failImages("file:///no/such/*");
    const dialog = "role:dialog[old.png]";

    await app.keyboard.press("right");
    await app.keyboard.press("right");
    expect(app.texts(dialog).join("\n")).toContain("This picture cannot be shown.");
    await app.keyboard.press("left");

    expect(app.count("role:image[Picture whiteboard.png]")).toBe(1);
  });
});
