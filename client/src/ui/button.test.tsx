import { describe, expect, test } from "nsh/test";
import { openGallery } from "../gallery/open-gallery";

describe("buttons", () => {
  test("every kind reports its press", async () => {
    const app = await openGallery();

    const names = ["Primary", "Outline", "Secondary", "Ghost", "Destructive", "Small", "With icon"];
    for (const name of names) {
      await app.press(`role:button[${name}]`);
      expect(app.texts()).toContain(`Chosen: ${name}`);
    }
  });

  test("a disabled or loading button takes no press", async () => {
    const app = await openGallery();

    for (const name of ["Disabled", "Saving…"]) {
      await expect(app.press(`role:button[${name}]`)).rejects.toMatchObject({
        code: "ERR_NSH_TEST_DISABLED",
      });
    }
  });

  test("a button that shows only an icon is still named", async () => {
    const app = await openGallery();

    await app.press("role:button[Remove]");

    expect(app.texts()).toContain("Chosen: Remove");
    expect(app.texts()).not.toContain("Remove");
  });
});
