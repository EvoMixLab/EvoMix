import { describe, expect, test } from "nsh/test";
import { openGallery } from "../gallery/open-gallery";
import { openEdges, openLive, picture } from "./open-edges";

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

  // Only a real window (`--target macos`) fails this: a headless run takes any key for keyboard use.
  test("Tab from a field shows the focus, also after the mouse was used", async () => {
    const app = await openLive();
    const edge = () => app.viewStyle("id:after-field")?.borderColors;
    const resting = edge();

    await app.press("id:after-field");
    await app.type("label:Typed in", "x");
    await app.keyboard.press("tab");

    expect(edge()).not.toEqual(resting);
  });

  // Only a real window (`--target macos`) fails this: a headless run takes any key for keyboard use.
  test("Tab from a field of several lines shows the focus", async () => {
    const app = await openLive();
    const edge = () => app.viewStyle("id:after-multiline")?.borderColors;
    const resting = edge();

    await app.press("id:after-multiline");
    await app.type("label:Several lines", "x");
    await app.keyboard.press("tab");

    expect(edge()).not.toEqual(resting);
  });

  test("a field with an error has its own edge", async () => {
    const app = await openGallery();

    const edge = app.viewStyle("label:Project folder")?.borderColors;

    expect(edge).not.toEqual(app.viewStyle("label:Name")?.borderColors);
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

  test("a field without a visible label still has its name", async () => {
    const app = await openGallery();

    expect(app.count("label:Another time")).toBe(1);
    expect(app.count("text:Another time")).toBe(0);
  });

  test.skip("a secret looks the same whatever it is (needs a real window: a headless run draws no picture)", async () => {
    const app = await openGallery();
    const shown = async (secret: string) => {
      await app.clear("label:Access token");
      await app.type("label:Access token", secret);
      // The caret would blink in the picture.
      await app.keyboard.press("tab");
      return picture(app);
    };

    const first = await shown("abc");
    expect(await shown("xyz")).toBe(first);
    // Another number of dots shows that the field is in the picture.
    expect(await shown("abcdef")).not.toBe(first);
  });

  test("a secret has one line, because several could not be hidden", async () => {
    const app = await openEdges();

    await app.type("label:Private key", "one\ntwo");

    expect(app.value("label:Private key")).not.toContain("\n");
    expect(app.layout("label:Private key")!.height).toBe(32);
  });

  test("a secret with spaces warns, because a pasted line break becomes one", async () => {
    const app = await openGallery();
    const warning = "This has spaces. Pasted line breaks become spaces.";

    // When we tried it, app.paste did not work in a secret field, so this paste goes to a plain one.
    await app.paste("label:Name", { text: "one\ntwo" });
    expect(app.value("label:Name")).toBe("one two");
    await app.type("label:Access token", "one");
    expect(app.texts()).not.toContain(warning);
    await app.type("label:Access token", " two");

    expect(app.texts()).toContain(warning);
    expect(app.accessibility("label:Access token")?.description).toContain(warning);
  });

  test("screen readers hear dots for a secret, never its characters", async () => {
    const app = await openGallery();

    await app.type("label:Access token", "xyz");

    expect(app.accessibility("label:Access token")?.value).toBe("•••");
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
