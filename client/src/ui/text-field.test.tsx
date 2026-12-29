import { describe, expect, test } from "nsh/test";
import { openGallery } from "../gallery/open-gallery";

describe("text fields", () => {
  test("a field is named by its label and reports what is typed and sent", async () => {
    const app = await openGallery();

    await app.type("label:Name", "Ada");
    expect(app.value("label:Name")).toBe("Ada");
    await app.submit("label:Name");

    expect(app.texts()).toContain("Chosen: Ada");
  });

  test("Return in a field of one line keeps the focus in it", async () => {
    const app = await openGallery();

    await app.type("label:Name", "Ada");
    await app.keyboard.press("enter");
    await app.keyboard.press("x");

    expect(app.value("label:Name")).toBe("Adax");
  });

  test("an error is read as an alert", async () => {
    const app = await openGallery();

    expect(app.texts("role:alert")).toContain("That folder does not exist.");
  });

  test("screen readers hear a field's error and hint with the field", async () => {
    const app = await openGallery();

    expect(app.accessibility("label:Project folder")?.description).toBe(
      "That folder does not exist.",
    );
    expect(app.accessibility("label:Notes")?.description).toBe("Return starts a new line.");
  });

  test("a button can sit beside a field", async () => {
    const app = await openGallery();

    await app.type("label:Branch name", "fix-login");
    await app.press("role:button[Create branch]");

    expect(app.texts()).toContain("Chosen: fix-login");
  });

  test("a field of several lines keeps them", async () => {
    const app = await openGallery();

    await app.type("label:Notes", "one\ntwo");

    expect(app.value("label:Notes")).toBe("one\ntwo");
  });

  test("a disabled field takes no text, and says so to screen readers", async () => {
    const app = await openGallery();

    // The headless run refuses the keys, and a real window drops them.
    await app.type("label:Locked", "x").catch((error: unknown) => {
      expect(String(error)).toContain("is not editable");
    });

    expect(app.value("label:Locked")).toBe("Set by your team");
    expect(app.accessibility("label:Locked")?.disabled).toBe(true);
  });
});
