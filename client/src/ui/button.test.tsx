import { describe, expect, test } from "nsh/test";
import { openGallery } from "../gallery/open-gallery";
import { openEdges } from "./open-edges";

describe("buttons", () => {
  test("every kind reports its press", async () => {
    const app = await openGallery();

    const names = ["Primary", "Outline", "Secondary", "Ghost", "Destructive", "Small", "With icon"];
    for (const name of names) {
      await app.press(`role:button[${name}]`);
      expect(app.texts()).toContain(`Chosen: ${name}`);
    }
  });

  test("a disabled button takes no press", async () => {
    const app = await openGallery();

    await expect(app.press("role:button[Disabled]")).rejects.toMatchObject({
      code: "ERR_NSH_TEST_DISABLED",
    });
  });

  test("a loading button says it is busy and does nothing when pressed", async () => {
    const app = await openGallery();

    // Shift+Tab from the first field goes back to the loading button.
    await app.type("label:Name", "x");
    await app.keyboard.press("shift+tab");
    await app.keyboard.press("enter");

    expect(app.accessibility("role:button[Saving…]")?.busy).toBe(true);
    expect(app.texts()).not.toContain("Chosen: Saving…");
  });

  test("a loading button is not dimmed, so that its focus ring stays clear", async () => {
    const app = await openGallery();

    const button = app.layout("role:button[Saving…]");
    expect(button).not.toBeNull();
    expect(app.viewStyle("role:button[Saving…]")?.opacity).toBe(1);
  });

  test("hover changes the fill of a secondary button", async () => {
    const app = await openGallery();
    const fill = () => app.viewStyle("role:button[Secondary]")?.backgroundColor;
    const resting = fill();

    await app.hover("role:button[Secondary]");

    expect(fill()).not.toEqual(resting);
  });

  test("a button keeps the focus while it loads", async () => {
    const app = await openEdges();

    await app.type("label:Before", "x");
    await app.keyboard.press("tab");
    await app.keyboard.press("enter");
    await app.keyboard.press("tab");
    await app.keyboard.press("enter");

    expect(app.texts()).toContain("Pressed After");
  });

  test("a press on a loading button does not reach what is around it", async () => {
    const app = await openEdges();

    await app.press("role:button[Busy]");

    expect(app.texts()).not.toContain("Pressed the row");
  });

  test("a long label stays inside its button", async () => {
    const app = await openEdges();
    const name = "A label that is far too long for the button it is in";

    const text = app.layout(`text:${name}`);
    const button = app.layout(`role:button[${name}]`);

    expect(text!.width).toBeLessThanOrEqual(button!.width);
  });

  test("a button that shows only an icon is still named", async () => {
    const app = await openGallery();

    await app.press("role:button[Remove]");

    expect(app.texts()).toContain("Chosen: Remove");
    expect(app.texts()).not.toContain("Remove");
  });

  test("a button that shows only an icon says what it does", async () => {
    const app = await openGallery();

    await app.hover("role:button[Remove]");
    await app.waitFor("text:Remove");
  });

  test("a button with a label shows no tooltip", async () => {
    const app = await openGallery();

    await app.hover("role:button[Outline]");
    await app.wait(800);

    expect(app.count("text:Outline")).toBe(1);
  });

  test("a button can say its own tooltip", async () => {
    const app = await openGallery();

    await app.hover("role:button[Share]");
    await app.waitFor("text:Share the session");
  });
});
