import { describe, expect, test } from "nsh/test";
import { openGallery } from "../gallery/open-gallery";

describe("dialogs", () => {
  test("a dialog is named by its title and closes with its actions", async () => {
    const app = await openGallery();

    await app.press("role:button[Open dialog]");
    expect(app.count("role:dialog[New session]")).toBe(1);
    await app.press("role:button[Cancel]");
    expect(app.count("role:dialog[New session]")).toBe(0);

    await app.press("role:button[Open dialog]");
    await app.press("role:button[Create]");
    expect(app.texts()).toContain("Chosen: Create");
    expect(app.count("role:dialog[New session]")).toBe(0);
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
