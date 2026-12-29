import { describe, expect, test } from "nsh/test";
import { openGallery } from "../gallery/open-gallery";
import { openEdges } from "./open-edges";

const DONE = "role:button[Run tests, Done]";

describe("messages", () => {
  test("say who wrote them, and show the code of the agent", async () => {
    const app = await openGallery();

    expect(app.texts()).toContain("You");
    expect(app.texts()).toContain("Agent");
    expect(app.texts().join("\n")).toContain("cargo test --workspace");
  });

  test("set your own to the right, and show the agent's as Markdown", async () => {
    const app = await openGallery();

    const yours = app.layout("text:Run the tests and tell me what fails.");
    const agents = app.layout("text:Agent");

    expect(yours!.x).toBeGreaterThan(agents!.x + agents!.width);
    expect(app.texts().join("\n")).not.toContain("**");
  });

  test("a web link opens, and any other link says that it was not opened", async () => {
    const app = await openEdges();

    await app.press("text:guide");
    await app.press("text:chat");

    expect(app.openedUrls()).toEqual(["https://example.com/guide"]);
    expect(app.dialogs()).toMatchObject([
      { title: "This link was not opened", message: "slack://open" },
    ]);
  });

  test("an agent's message loads no image and shows its dollar signs and tags", async () => {
    const app = await openEdges();

    const shown = app.texts().join("\n");

    expect(shown).toContain("a chart");
    expect(shown).toContain("Add PATH=$PATH:$HOME/bin to your shell.");
    expect(shown).toContain("Wrap it in <div> and run it again.");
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
