import { describe, expect, test } from "nsh/test";
import { openGallery } from "../gallery/open-gallery";
import { openEdges, openNarrow } from "./open-edges";

const DONE = "role:button[Run tests, cargo test, Done]";
const COMMAND =
  "cargo clippy --all-targets --manifest-path client/ext/native/Cargo.toml -- -D warnings";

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

  test("a web link that cannot be opened says so", async () => {
    const app = await openEdges();

    await app.failOpenUrls("https://example.com/guide");
    await app.press("text:guide");

    expect(app.dialogs()).toMatchObject([{ message: "https://example.com/guide" }]);
  });

  test("long lines stay in their column", async () => {
    const app = await openNarrow();

    const column = app.layout("id:column")!;
    const answer = app.layout("text:One line.")!;
    const own = app.layout(`text:${"x".repeat(160)}`)!;

    const next = app.layout("text:Failed")!;

    expect(answer.x + answer.width).toBeLessThanOrEqual(column.x + column.width);
    expect(own.x).toBeGreaterThanOrEqual(column.x);
    // What follows starts below the text, which took more than one line.
    expect(next.y).toBeGreaterThanOrEqual(own.y + own.height);
  });

  test("the agent's text has the sizes of the theme", async () => {
    const app = await openNarrow();

    const wrapped = [
      "One line.",
      "One item",
      "One task",
      "One quote",
      "One warning",
      "Small heading",
    ];
    for (const text of wrapped) {
      expect(app.layout(`text:${text}`)!.height).toBeLessThanOrEqual(20);
    }
    expect(app.layout("text:Heading")!.height).toBeLessThanOrEqual(28);
    // Code is 13 pt on 20 pt lines, and a table 13 pt on 20 pt lines.
    const one = app.layout("id:code-one")!;
    const two = app.layout("id:code-two")!;
    expect(two.height - one.height).toBeLessThanOrEqual(20);
    expect(app.layout("text:src/main.rs")!.height).toBeLessThanOrEqual(20);
    expect(app.layout("text:Ready")!.height).toBeLessThanOrEqual(20);
  });

  test("a long tool name leaves room for its state", async () => {
    const app = await openNarrow();

    const column = app.layout("id:column")!;
    const state = app.layout("text:Failed")!;

    expect(state.x + state.width).toBeLessThanOrEqual(column.x + column.width);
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

  test("text that is still arriving shows no loose Markdown", async () => {
    const app = await openGallery();

    expect(app.texts()).toContain("Only the build");
    expect(app.texts().join("\n")).not.toContain("**");
  });

  test("a reply that is finished shows the Markdown it left open", async () => {
    const app = await openGallery();

    expect(app.texts()).toContain("Only the build");
    await app.press("role:button[Finish the reply]");

    expect(app.texts()).toContain("Only the **build");
  });
});
