import { describe, expect, test } from "nsh/test";
import { openGallery } from "../gallery/open-gallery";

describe("tabs", () => {
  test("the selected tab shows its content and says it is selected", async () => {
    const app = await openGallery();

    expect(app.accessibility("role:tab[Conversation]")?.selected).toBe(true);
    await app.press("role:tab[Changes]");

    expect(app.accessibility("role:tab[Changes]")?.selected).toBe(true);
    expect(app.accessibility("role:tab[Conversation]")?.selected).toBe(false);
    expect(app.texts()).toContain("Content of Changes");
  });

  test("a disabled tab takes no press", async () => {
    const app = await openGallery();

    await expect(app.press("role:tab[Terminal]")).rejects.toMatchObject({
      code: "ERR_NSH_TEST_DISABLED",
    });
  });
});
