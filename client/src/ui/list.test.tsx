import { describe, expect, test } from "nsh/test";
import { openGallery } from "../gallery/open-gallery";

const DARK_MODE = "role:treeitem[Add dark mode, Needs an answer]";

describe("lists", () => {
  test("pressing a row selects it, and the arrows move the selection", async () => {
    const app = await openGallery();

    await app.press(DARK_MODE);
    expect(app.accessibility(DARK_MODE)?.selected).toBe(true);
    await app.keyboard.press("down");

    expect(app.accessibility(DARK_MODE)?.selected).toBe(false);
    expect(app.accessibility("role:treeitem[Update the README, Finished, 2 h]")?.selected).toBe(
      true,
    );
  });

  test("a row shows its title, detail and trailing text", async () => {
    const app = await openGallery();

    const texts = app.texts("id:gallery-list >> text:/./");
    for (const text of ["Update the README", "Finished", "2 h"]) {
      expect(texts).toContain(text);
    }
  });

  test("a disabled row takes no press", async () => {
    const app = await openGallery();

    await expect(app.press("role:treeitem[Old experiment, Archived]")).rejects.toMatchObject({
      code: "ERR_NSH_TEST_DISABLED",
    });
  });

  test("the gallery has rows for the info tone and for no tone", async () => {
    const app = await openGallery();

    for (const row of ["Review the plan, Plan ready", "Write the docs, Not started"]) {
      expect(app.count(`role:treeitem[${row}]`)).toBe(1);
    }
  });

  test("an empty list says so", async () => {
    const app = await openGallery();

    expect(app.texts()).toContain("No sessions yet");
  });

  test("Tab does not stop at an empty list", async () => {
    const app = await openGallery();

    await app.type("label:Message", "x");
    for (let stop = 0; stop < 3; stop++) await app.keyboard.press("shift+tab");
    await app.keyboard.press("down");

    expect(app.accessibility(DARK_MODE)?.selected).toBe(true);
  });
});
