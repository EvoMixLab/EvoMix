import { describe, expect, test } from "nsh/test";
import { openGallery } from "../gallery/open-gallery";
import { finishWhileStopFocused, openLive, waitForStopToFinish } from "./open-edges";

const FINISHING = "composer-finishing";
const REPEATED = "composer-repeated";

async function finishAfterOneStop(app: Awaited<ReturnType<typeof openLive>>) {
  await app.type("label:To the agent", "draft");
  await app.keyboard.press("tab");
  await app.keyboard.press("enter");
  await app.keyboard.press("tab");
  await waitForStopToFinish(app, FINISHING);
}

describe("the composer while Stop finishes", () => {
  test("the text takes the focus when Stop goes away by itself", async () => {
    const app = await openLive();

    await app.type("label:To the agent", "a");
    await finishWhileStopFocused(app, FINISHING);
    await app.keyboard.press("b");

    expect(app.value("label:To the agent")).toBe("ab");
  });

  test("the first Return after Stop goes away does not send the draft", async () => {
    const app = await openLive();

    await app.type("label:To the agent", "draft");
    await finishWhileStopFocused(app, FINISHING);
    await app.keyboard.press("enter");

    expect(app.texts()).not.toContain("agent sent");
    expect(app.value("label:To the agent")).toContain("draft");

    await app.keyboard.press("enter");
    expect(app.texts()).toContain("agent sent");
  });

  for (const key of [
    "left",
    "right",
    "up",
    "down",
    "home",
    "end",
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

      await app.type("label:To the agent", "draft");
      await finishWhileStopFocused(app, FINISHING);
      await app.keyboard.press(key);
      await app.keyboard.press("enter");

      expect(app.texts()).toContain("agent sent");
    });
  }

  test("editing the draft lets Return send after Stop went away", async () => {
    const app = await openLive();

    await app.type("label:To the agent", "draft");
    await finishWhileStopFocused(app, FINISHING);
    await app.keyboard.press("x");
    await app.keyboard.press("enter");

    expect(app.texts()).toContain("agent sent");
  });

  test("leaving the field lets Return send after Stop went away", async () => {
    const app = await openLive();

    await app.type("label:To the agent", "draft");
    await finishWhileStopFocused(app, FINISHING);
    await app.keyboard.press("tab");
    await app.keyboard.press("shift+tab");
    await app.keyboard.press("enter");

    expect(app.texts()).toContain("agent sent");
  });

  test("clicking the field lets Return send after Stop went away", async () => {
    const app = await openLive();

    await app.type("label:To the agent", "draft");
    await finishWhileStopFocused(app, FINISHING);
    await app.press("label:To the agent");
    await app.keyboard.press("enter");

    expect(app.texts()).toContain("agent sent");
  });

  test("Send still sends the draft after Stop went away", async () => {
    const app = await openLive();

    await app.type("label:To the agent", "draft");
    await finishWhileStopFocused(app, FINISHING);
    await app.press("id:composer-finishing >> role:button[Send]");

    expect(app.texts()).toContain("agent sent");
  });

  test("Return stays protected after Stop was pressed more than once", async () => {
    const app = await openLive();

    await app.press("role:button[Start repeated]");
    await app.type("label:Stop twice", "draft");
    await app.keyboard.press("tab");
    await app.keyboard.press("enter");
    await app.keyboard.press("tab");
    await app.keyboard.press("enter");
    await waitForStopToFinish(app, REPEATED, false);
    await app.keyboard.press("enter");

    expect(app.texts()).not.toContain("repeated sent");
    expect(app.value("label:Stop twice")).toContain("draft");
  });

  test("Stop pressed twice with the mouse keeps Return protected", async () => {
    const app = await openLive();

    await app.press("role:button[Start repeated]");
    await app.type("label:Stop twice", "draft");
    await app.press("id:composer-repeated >> role:button[Stop]");
    await app.press("id:composer-repeated >> role:button[Stop]");
    await waitForStopToFinish(app, REPEATED, false);
    await app.keyboard.press("enter");

    expect(app.texts()).not.toContain("repeated sent");
    expect(app.value("label:Stop twice")).toContain("draft");
  });

  test("a new run does not inherit the previous Stop's focus", async () => {
    const app = await openLive();

    await app.press("role:button[Start repeated]");
    await app.type("label:Stop twice", "first run");
    await finishWhileStopFocused(app, REPEATED);

    await app.press("role:button[Start repeated]");
    await app.type("label:Stop twice", "second run");
    await app.waitFor("id:composer-repeated >> role:button[Stop]", { state: "gone" });
    await app.keyboard.press("enter");

    expect(app.texts()).toContain("repeated sent");
  });

  test("the text keeps the focus after one Stop and focus returns to Stop", async () => {
    const app = await openLive();

    await finishAfterOneStop(app);
    await app.keyboard.press("x");
    await app.keyboard.press("enter");

    expect(app.value("label:To the agent")).toBe("draftx");
    expect(app.texts()).toContain("agent sent");
  });

  test("the first Return after one Stop and focus returns to Stop does not send", async () => {
    const app = await openLive();

    await finishAfterOneStop(app);
    await app.keyboard.press("enter");

    expect(app.texts()).not.toContain("agent sent");
    expect(app.value("label:To the agent")).toContain("draft");

    await app.keyboard.press("enter");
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

  test("a stopping agent shows Stop as busy", async () => {
    const app = await openGallery();

    expect(app.accessibility("id:composer-stopping >> role:button[Stop]")?.busy).toBe(true);
  });

  test("a stopping agent ignores further presses of Stop", async () => {
    const app = await openGallery();

    await app.press("id:composer-stopping >> role:button[Stop]");

    expect(app.texts()).not.toContain("Chosen: Stop");
  });

  test("a stopping agent sends nothing, and Return keeps the text", async () => {
    const app = await openGallery();

    await app.type("label:Message to a stopping agent", "Fix it");
    await app.submit("label:Message to a stopping agent");

    expect(app.value("label:Message to a stopping agent")).toBe("Fix it");
    expect(app.enabled("id:composer-stopping >> role:button[Send]")).toBe(false);
    expect(app.texts()).not.toContain("Chosen: Fix it");
  });
});
