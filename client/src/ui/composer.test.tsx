import { describe, expect, test } from "nsh/test";
import type { App } from "nsh/test";
import { openGallery } from "../gallery/open-gallery";
import { openLive } from "./open-edges";

const SEND = "id:composer-idle >> role:button[Send]";

/** Stop leaves with the focus, so wait for the composer to take it back before sending keys. */
async function waitForStopToFinish(app: App, testID: string, expectFocus = true) {
  const box = `id:${testID} >> id:composer-box`;
  const resting = JSON.stringify(app.viewStyle(box)?.borderColors);
  await app.waitFor(`id:${testID} >> role:button[Stop]`, { state: "gone" });
  if (expectFocus) {
    await app.waitUntil(() => JSON.stringify(app.viewStyle(box)?.borderColors) !== resting);
  }
}

async function finishWhileStopFocused(app: App, testID: string) {
  await app.keyboard.press("tab");
  await waitForStopToFinish(app, testID);
}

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
    await app.submit("label:Message");
    expect(app.value("label:Message")).toBe("   ");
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

    expect(app.count("id:composer-idle >> role:button[Stop]")).toBe(0);
    await app.press("id:composer-working >> role:button[Stop]");

    expect(app.texts()).toContain("Chosen: Stop");
  });

  test("a disabled composer takes no text and sends nothing", async () => {
    const app = await openGallery();

    // The headless run refuses the keys, and a real window drops them.
    await app.type("label:Message to a stopped session", "x").catch((error: unknown) => {
      expect(String(error)).toContain("is not editable");
    });
    await expect(app.press("id:composer-disabled >> role:button[Send]")).rejects.toMatchObject({
      code: "ERR_NSH_TEST_DISABLED",
    });
    expect(app.value("label:Message to a stopped session")).toBe("");
    expect(app.accessibility("label:Message to a stopped session")?.disabled).toBe(true);
  });

  test("the text keeps the focus after Send and Stop", async () => {
    const app = await openGallery();

    await app.type("label:Message", "hi");
    await app.press(SEND);
    await app.keyboard.press("x");
    expect(app.value("label:Message")).toBe("x");
    await app.press("id:composer-working >> role:button[Stop]");
    await app.keyboard.press("y");

    expect(app.value("label:Message to a working agent")).toBe("y");
  });

  test("the text takes the focus when Stop goes away by itself", async () => {
    const app = await openLive();

    await app.type("label:To the agent", "a");
    await finishWhileStopFocused(app, "composer-finishing");
    await app.keyboard.press("b");

    expect(app.value("label:To the agent")).toBe("ab");
  });

  // Only a real window (`--target macos`) fails this: a headless run takes any key for keyboard use.
  test("Tab from the composer shows the focus, also after the mouse was used", async () => {
    const app = await openLive();
    const edge = () => app.viewStyle("id:after-multiline")?.borderColors;
    const resting = edge();

    await app.press("id:after-multiline");
    await app.type("label:To the agent", "x");
    await app.keyboard.press("shift+tab");

    expect(edge()).not.toEqual(resting);
  });

  test("the first Return after Stop goes away does not send the draft", async () => {
    const app = await openLive();

    await app.type("label:To the agent", "keep this draft");
    await finishWhileStopFocused(app, "composer-finishing");
    await app.keyboard.press("enter");

    expect(app.texts()).not.toContain("agent sent");
    expect(app.value("label:To the agent")).toContain("keep this draft");

    await app.keyboard.press("enter");
    expect(app.texts()).toContain("agent sent");
  });

  test("moving the caret lets Return send after Stop went away", async () => {
    const app = await openLive();

    await app.type("label:To the agent", "keep this draft");
    await finishWhileStopFocused(app, "composer-finishing");

    await app.keyboard.press("left");
    await app.keyboard.press("enter");
    expect(app.texts()).toContain("agent sent");
  });

  for (const key of [
    "shift+left",
    "shift+right",
    "shift+up",
    "shift+down",
    "shift+home",
    "shift+end",
    "alt+left",
    "alt+right",
    "alt+up",
    "alt+down",
    "pageup",
    "pagedown",
  ]) {
    test(`${key} lets Return send after Stop went away`, async () => {
      const app = await openLive();

      await app.type("label:To the agent", "keep this draft");
      await finishWhileStopFocused(app, "composer-finishing");
      await app.keyboard.press(key);
      await app.keyboard.press("enter");

      expect(app.texts()).toContain("agent sent");
    });
  }

  test("editing the draft lets Return send after Stop went away", async () => {
    const app = await openLive();

    await app.type("label:To the agent", "keep this draft");
    await finishWhileStopFocused(app, "composer-finishing");
    await app.keyboard.press("x");
    await app.keyboard.press("enter");

    expect(app.texts()).toContain("agent sent");
  });

  test("leaving the field lets Return send after Stop went away", async () => {
    const app = await openLive();

    await app.type("label:To the agent", "keep this draft");
    await finishWhileStopFocused(app, "composer-finishing");
    await app.keyboard.press("tab");
    await app.keyboard.press("shift+tab");
    await app.keyboard.press("enter");

    expect(app.texts()).toContain("agent sent");
  });

  test("clicking the field lets Return send after Stop went away", async () => {
    const app = await openLive();

    await app.type("label:To the agent", "keep this draft");
    await finishWhileStopFocused(app, "composer-finishing");
    await app.press("label:To the agent");
    await app.keyboard.press("enter");

    expect(app.texts()).toContain("agent sent");
  });

  test("Send still sends the draft after Stop went away", async () => {
    const app = await openLive();

    await app.type("label:To the agent", "keep this draft");
    await finishWhileStopFocused(app, "composer-finishing");
    await app.press("id:composer-finishing >> role:button[Send]");

    expect(app.texts()).toContain("agent sent");
  });

  test("Return stays protected after Stop was pressed more than once", async () => {
    const app = await openLive();

    await app.press("role:button[Start repeated]");
    await app.type("label:Stop twice", "keep this too");
    await app.keyboard.press("tab");
    await app.keyboard.press("enter");
    await app.keyboard.press("tab");
    await app.keyboard.press("enter");
    await waitForStopToFinish(app, "composer-repeated", false);
    await app.keyboard.press("enter");

    expect(app.texts()).not.toContain("repeated sent");
    expect(app.value("label:Stop twice")).toContain("keep this too");
  });

  test("Stop pressed twice with the mouse keeps Return protected", async () => {
    const app = await openLive();

    await app.press("role:button[Start repeated]");
    await app.type("label:Stop twice", "keep this too");
    await app.press("id:composer-repeated >> role:button[Stop]");
    await app.press("id:composer-repeated >> role:button[Stop]");
    await waitForStopToFinish(app, "composer-repeated", false);
    await app.keyboard.press("enter");

    expect(app.texts()).not.toContain("repeated sent");
    expect(app.value("label:Stop twice")).toContain("keep this too");
  });

  test("a new run does not inherit the previous Stop's focus", async () => {
    const app = await openLive();

    await app.press("role:button[Start repeated]");
    await app.type("label:Stop twice", "first run");
    await finishWhileStopFocused(app, "composer-repeated");

    await app.press("role:button[Start repeated]");
    await app.type("label:Stop twice", "second run");
    await app.waitFor("id:composer-repeated >> role:button[Stop]", { state: "gone" });
    await app.keyboard.press("enter");

    expect(app.texts()).toContain("repeated sent");
  });

  test("the text keeps the focus after one Stop and focus returns to Stop", async () => {
    const app = await openLive();

    await app.type("label:To the agent", "keep this draft");
    await app.keyboard.press("tab");
    await app.keyboard.press("enter");
    await app.keyboard.press("tab");
    await waitForStopToFinish(app, "composer-finishing");
    await app.keyboard.press("x");
    await app.keyboard.press("enter");

    expect(app.value("label:To the agent")).toBe("keep this draftx");
    expect(app.texts()).toContain("agent sent");
  });

  test("Return sends after Stop was pressed by hand", async () => {
    const app = await openLive();

    await app.type("label:Manually stopped", "x");
    await app.keyboard.press("tab");
    await app.keyboard.press("enter");
    await app.keyboard.press("enter");

    expect(app.texts()).toContain("manual sent");
  });

  test("Return sends after a single Stop finishes later", async () => {
    const app = await openLive();

    await app.press("id:composer-delayed >> role:button[Stop]");
    await app.waitFor("id:composer-delayed >> role:button[Stop]", { state: "gone" });
    await app.keyboard.press("enter");

    expect(app.texts()).toContain("delayed sent");
  });

  test("the box marks the focus of the text, not of its buttons", async () => {
    const app = await openGallery();
    const edge = () => app.viewStyle("id:composer-idle >> id:composer-box")?.borderColors;
    const resting = edge();

    await app.type("label:Message", "x");
    const typing = edge();
    await app.keyboard.press("tab");

    expect(typing).not.toEqual(resting);
    expect(edge()).toEqual(resting);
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
