import { describe, expect, test } from "nsh/test";
import { openGallery } from "../gallery/open-gallery";
import { openEdges } from "./open-edges";

describe("menus", () => {
  test("choosing an item reports it and closes the menu", async () => {
    const app = await openGallery();

    await app.press("role:button[Session actions]");
    await app.press("role:menuitem[Rename]");

    expect(app.texts()).toContain("Chosen: Rename");
    // The menu goes with a short transition.
    await app.waitUntil(() => app.count("role:menuitem[Rename]") === 0);
  });

  test("a disabled item takes no press, and a destructive one does", async () => {
    const app = await openGallery();

    await app.press("role:button[Session actions]");
    await expect(app.press("role:menuitem[Export]")).rejects.toMatchObject({
      code: "ERR_NSH_TEST_DISABLED",
    });
    await app.press("role:menuitem[Delete]");

    expect(app.texts()).toContain("Chosen: Delete");
  });

  test("a choice says which one is checked", async () => {
    const app = await openGallery();

    await app.press("role:button[Model]");
    await app.press("role:menuitemradio[Large model]");
    await app.press("role:button[Model]");

    expect(app.accessibility("role:menuitemradio[Large model]")?.checked).toBe("true");
    expect(app.accessibility("role:menuitemradio[Small model]")?.checked).toBe("false");
  });

  test("Back closes the menu without choosing", async () => {
    const app = await openGallery();

    await app.press("role:button[Session actions]");
    await app.back();

    await app.waitUntil(() => app.count("role:menuitem[Rename]") === 0);
    expect(app.texts()).not.toContain("Chosen: Rename");
  });

  test("works with the keyboard: arrows move, Return chooses, Escape closes", async () => {
    const app = await openGallery();

    await app.press("role:button[Session actions]");
    await app.keyboard.press("down");
    await app.keyboard.press("enter");
    expect(app.texts()).toContain("Chosen: Rename");
    await app.waitUntil(() => app.count("role:menuitem[Rename]") === 0);

    await app.press("role:button[Session actions]");
    await app.keyboard.press("escape");
    await app.waitUntil(() => app.count("role:menuitem[Rename]") === 0);
  });

  test("an icon button that is a menu's trigger opens the menu", async () => {
    const app = await openEdges();

    await app.press("role:button[More]");
    await app.press("role:menuitem[Show in Finder]");

    expect(app.texts()).toContain("Shown in Finder");
  });
});
