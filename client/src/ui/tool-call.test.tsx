import { describe, expect, test } from "nsh/test";
import { openGallery } from "../gallery/open-gallery";
import { openEdges } from "./open-edges";

const TESTS = "role:button[Run tests, cargo test, Done]";
const READ = "role:button[Read files, src/main.rs, Running]";
const DEPLOY = "role:button[Deploy, Stopped]";

describe("tool calls", () => {
  test("a tool call is open when the screen says so", async () => {
    const app = await openGallery();

    for (const shown of [1, 0]) {
      await app.press(TESTS);
      expect(app.count("text:test result: ok. 12 passed")).toBe(shown);
    }
  });

  test("a tool call that is given open is open, and a press alone does not change it", async () => {
    const app = await openEdges();

    expect(app.texts()).toContain("Held open text");
    expect(app.texts()).not.toContain("Held closed text");

    await app.press("role:button[Held open, Done]");
    await app.press("role:button[Held closed, Done]");

    expect(app.texts()).toContain("Held open text");
    expect(app.texts()).not.toContain("Held closed text");
  });

  test("a tool call that still runs can be opened, and says it has no output yet", async () => {
    const app = await openGallery();

    await app.press(READ);

    expect(app.accessibility(READ)?.expanded).toBe(true);
    expect(app.texts()).toContain("Nothing yet.");
  });

  test("a tool call that was cut off is stopped", async () => {
    const app = await openGallery();

    expect(app.count(DEPLOY)).toBe(1);
    expect(app.texts()).toContain("Stopped");
  });
});
