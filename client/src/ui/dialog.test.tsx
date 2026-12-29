import { describe, expect, test } from "nsh/test";
import { openGallery } from "../gallery/open-gallery";
import { openEdges, openNarrow } from "./open-edges";

describe("dialogs", () => {
  test("a dialog is named by its title and closes with its actions", async () => {
    const app = await openGallery();

    await app.press("role:button[Open dialog]");
    expect(app.count("role:dialog[New session]")).toBe(1);
    expect(app.accessibility("role:dialog[New session]")?.description).toBe(
      "The agent starts in the folder you choose.",
    );
    await app.press("role:button[Cancel]");
    expect(app.count("role:dialog[New session]")).toBe(0);

    await app.press("role:button[Open dialog]");
    await app.press("role:button[Create]");
    expect(app.texts()).toContain("Chosen: Create");
    expect(app.count("role:dialog[New session]")).toBe(0);
  });

  test("the keyboard starts in the dialog, stays there, and returns to the button", async () => {
    const app = await openGallery();

    // Tab goes from the notes past the two menus to the dialog button.
    await app.type("label:Notes", "x");
    for (let stop = 0; stop < 3; stop++) await app.keyboard.press("tab");
    await app.keyboard.press("enter");
    await app.keyboard.press("a");
    expect(app.value("label:Session name")).toBe("a");
    // Cancel, Create and round to the field again, not to the page behind.
    for (let stop = 0; stop < 3; stop++) await app.keyboard.press("tab");
    await app.keyboard.press("b");
    expect(app.value("label:Session name")).toContain("b");
    await app.keyboard.press("escape");
    await app.keyboard.press("enter");

    expect(app.count("role:dialog[New session]")).toBe(1);
  });

  test("a dialog taller than the window keeps its buttons in it", async () => {
    const app = await openEdges({ width: 600, height: 400 });

    await app.press("role:button[Show a long dialog]");
    const close = app.layout("role:button[Close]");

    expect(close!.y + close!.height).toBeLessThanOrEqual(400);
  });

  test("the keyboard reaches the content of a dialog that has to scroll", async () => {
    const app = await openEdges({ width: 600, height: 400 });

    await app.press("role:button[Show a long dialog]");
    await app.keyboard.press("tab");
    await app.keyboard.press("enter");

    // Tab went from the only button to the content, so Return did not close the dialog.
    expect(app.count("role:dialog[Long]")).toBe(1);
  });

  test("long buttons stay inside the dialog", async () => {
    const app = await openNarrow();

    await app.press("role:button[Ask]");
    // The title starts where the content of the card does.
    const title = app.layout("text:Changes")!;
    const first = app.layout("role:button[Abbrechen und zurück]")!;

    const last = app.layout(
      "role:button[Save this session and start a new one with the changes that were made]",
    )!;
    // The card has 24 points of padding around its title.
    for (const button of [first, last]) {
      expect(button.x).toBeGreaterThanOrEqual(title.x - 24);
      expect(button.x + button.width).toBeLessThanOrEqual(title.x + title.width + 24);
    }
  });

  test("Back closes the dialog", async () => {
    const app = await openGallery();

    await app.press("role:button[Open dialog]");
    await app.back();

    expect(app.count("role:dialog[New session]")).toBe(0);
  });

  test("Escape closes the dialog", async () => {
    const app = await openGallery();

    await app.press("role:button[Open dialog]");
    await app.keyboard.press("escape");

    expect(app.count("role:dialog[New session]")).toBe(0);
  });
});
