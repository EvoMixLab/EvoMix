import { describe, expect, test } from "nsh/test";
import { openGallery } from "../gallery/open-gallery";
import { openEdges } from "./open-edges";

describe("tabs", () => {
  test("the selected tab shows its content and says it is selected", async () => {
    const app = await openGallery();

    expect(app.accessibility("role:tab[Conversation]")?.selected).toBe(true);
    await app.press("role:tab[Changes]");

    expect(app.accessibility("role:tab[Changes]")?.selected).toBe(true);
    expect(app.accessibility("role:tab[Conversation]")?.selected).toBe(false);
    expect(app.texts()).toContain("Content of Changes");
  });

  test("the arrows move between tabs and pass over a disabled one", async () => {
    const app = await openGallery();

    // Tab goes from the notes past the two menus and the dialog button to the selected tab.
    await app.type("label:Notes", "x");
    for (let stop = 0; stop < 4; stop++) await app.keyboard.press("tab");
    await app.keyboard.press("right");
    expect(app.accessibility("role:tab[Changes]")?.selected).toBe(true);
    await app.keyboard.press("right");

    expect(app.accessibility("role:tab[Conversation]")?.selected).toBe(true);
  });

  test("keep the focus when their labels change", async () => {
    const app = await openEdges();

    await app.type("label:Before tabs", "x");
    await app.keyboard.press("tab");
    await app.keyboard.press("right");
    await app.keyboard.press("right");

    expect(app.texts()).toContain("Picked one");
  });

  test("a disabled tab takes no press", async () => {
    const app = await openGallery();

    await expect(app.press("role:tab[Terminal]")).rejects.toMatchObject({
      code: "ERR_NSH_TEST_DISABLED",
    });
  });
});
