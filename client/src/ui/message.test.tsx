import { describe, expect, test } from "nsh/test";
import { openGallery } from "../gallery/open-gallery";

const DONE = "role:button[Run tests, Done]";

describe("messages", () => {
  test("say who wrote them, and show the code of the agent", async () => {
    const app = await openGallery();

    expect(app.texts()).toContain("You");
    expect(app.texts()).toContain("Agent");
    expect(app.texts().join("\n")).toContain("cargo test --workspace");
  });

  test("a tool call opens and closes its output", async () => {
    const app = await openGallery();

    expect(app.texts()).not.toContain("test result: ok. 12 passed");
    await app.press(DONE);

    expect(app.texts()).toContain("test result: ok. 12 passed");
    expect(app.accessibility(DONE)?.expanded).toBe(true);
    await app.press(DONE);
    expect(app.accessibility(DONE)?.expanded).toBe(false);
  });

  test("a tool call says its state in words", async () => {
    const app = await openGallery();

    const texts = app.texts();
    for (const state of ["Running", "Done", "Failed"]) {
      expect(texts).toContain(state);
    }
  });
});
