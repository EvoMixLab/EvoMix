import { describe, expect, test } from "nsh/test";
import { openGallery } from "../gallery/open-gallery";

describe("notices", () => {
  test("a notice says what is wrong, and its button works", async () => {
    const app = await openGallery();

    expect(app.texts()).toContain("The folder does not exist.");
    await app.press("role:button[Choose Another]");

    expect(app.texts()).toContain("Chosen: Choose Another");
  });

  test("a notice with only a title leaves nothing empty in its box", async () => {
    const app = await openGallery();

    const box = app.layout("id:notice-neutral >> id:notice-box");
    const title = app.layout("id:notice-neutral >> text:Codex is still starting.");

    // Two paddings of 12 points and two borders of 1 point, around the title and nothing else.
    expect(box?.height).toBe((title?.height ?? 0) + 26);
  });

  test("a notice does not announce itself, because the screen does", async () => {
    const app = await openGallery();

    expect(app.count("id:notices >> text:The folder does not exist.")).toBe(1);
    expect(app.count("id:notices >> role:alert")).toBe(0);
  });

  test("each tone has its own border and background", async () => {
    const app = await openGallery();

    const looks = ["destructive", "warning", "neutral"].map((tone) => {
      const style = app.viewStyle(`id:notice-${tone} >> id:notice-box`);
      expect(style?.borderColors).toBeTruthy();
      return JSON.stringify([style?.backgroundColor, style?.borderColors]);
    });

    expect(new Set(looks).size).toBe(3);
  });
});
