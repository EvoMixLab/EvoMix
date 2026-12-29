import { describe, expect, test } from "nsh/test";
import { openGallery } from "../gallery/open-gallery";

const SEND = "id:composer-idle >> role:button[Send]";

describe("the composer", () => {
  test("Send is off until there is text, then sends it", async () => {
    const app = await openGallery();

    await expect(app.press(SEND)).rejects.toMatchObject({ code: "ERR_NSH_TEST_DISABLED" });
    await app.type("label:Message", "Add a test");
    await app.press(SEND);

    expect(app.texts()).toContain("Chosen: Add a test");
    expect(app.value("label:Message")).toBe("");
  });

  test("spaces alone are nothing to send", async () => {
    const app = await openGallery();

    await app.type("label:Message", "   ");

    await expect(app.press(SEND)).rejects.toMatchObject({ code: "ERR_NSH_TEST_DISABLED" });
  });

  test("Return sends, and Shift+Return starts a new line", async () => {
    const app = await openGallery();

    await app.type("label:Message", "one");
    await app.keyboard.press("shift+enter");
    await app.type("label:Message", "two");
    expect(app.value("label:Message")).toBe("one\ntwo");
    await app.submit("label:Message");

    expect(app.value("label:Message")).toBe("");
  });

  test("a working agent can be stopped", async () => {
    const app = await openGallery();

    await app.press("id:composer-working >> role:button[Stop]");

    expect(app.texts()).toContain("Chosen: Stop");
  });

  test("a disabled composer sends nothing", async () => {
    const app = await openGallery();

    await expect(app.press("id:composer-disabled >> role:button[Send]")).rejects.toMatchObject({
      code: "ERR_NSH_TEST_DISABLED",
    });
    expect(app.accessibility("label:Message to a stopped session")?.disabled).toBe(true);
  });

  test("Return while an input method composes does not send", async () => {
    const app = await openGallery();

    await app.type("label:Message", "hello ");
    await app.compose("label:Message", "nihao");
    await app.keyboard.press("enter");
    await app.compose("label:Message", "");

    // Return puts the composed letters into the text, as an input method does.
    expect(app.value("label:Message")).toBe("hello nihao");
    expect(app.texts()).not.toContain("Chosen: hello nihao");
  });
});
